//! Rutas de la API. Traduce HTTP ↔ casos de uso; aquí no hay lógica de fichero.

use crate::{devices::{self, Devices}, repo::SqliteRepo, semantic::Semantic};
use std::sync::{Arc, Mutex, MutexGuard};
use zettel_common::{engine::Engine, gate::{body, error, ok, settle, Gate, Reply}, http::{Request, Response}, json::Json, models, obj, ocr};
use zettel_core::{service::NoteView, sync::{DraftChange, DraftState, NoteChange, SourceChange}, Error, Id, Note, NoteDraft, NoteRef, Page, Repository, Source, SourceDraft, SourceKind, Suggestion, Zettel};

pub struct Api {
    pub gate: Gate,
    pub zettel: Arc<Mutex<Zettel<SqliteRepo>>>,
    /// Los modelos del servidor; `None` si se han desactivado.
    pub engine: Option<Arc<Engine>>,
    pub semantic: Option<Arc<Semantic>>,
    /// Los dispositivos vinculados; `None` si no se admite esa conexión.
    pub devices: Option<Arc<Devices>>,
}

impl Api {
    pub fn handle(&self, r: &Request) -> Response {
        self.gate.handle(r, |path| self.route(r, path, None), || error(404, "Esto es el servidor de Zettel Note. La interfaz va aparte"))
    }

    /// Petición de un dispositivo vinculado. No pasa por `Gate`: quién es ya está probado.
    pub fn linked(&self, device: &str, r: &Request) -> Response {
        settle(r.path.strip_prefix("/api/").ok_or(Error::NotFound).and_then(|path| self.route(r, path, Some(device))))
    }

    fn paired(&self, r: &Request, path: &str, me: Option<&str>) -> Reply {
        let d = self.devices.as_ref().ok_or(Error::NotFound)?;
        match (r.method.as_str(), path) {
            ("GET", "") => ok(d.list()?.into_iter().map(|v| obj! { me: me == Some(v.id.as_str()), id: v.id, name: v.name, created: v.created, seen: v.seen }).collect::<Vec<_>>()),
            ("POST", "code") => {
                let code = d.code()?.to_string();
                ok(obj! { minutes: devices::MINUTES, qr: devices::qr(&code), code: code })
            }
            ("DELETE", id) => { d.remove(if id == "me" { me.ok_or(Error::NotFound)? } else { id })?; Ok(Response::new(204, "", "")) }
            _ => Err(Error::NotFound),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Zettel<SqliteRepo>> { self.zettel.lock().unwrap_or_else(|p| p.into_inner()) }

    /// Lo que puede tardar: se atiende sin bloquear el fichero.
    fn heavy(&self, r: &Request, path: &str) -> Option<Reply> {
        let own = models::route(self.engine.as_ref(), r, path, || if let Some(s) = &self.semantic { s.wake(); });
        if own.is_some() { return own; }
        Some(match (r.method.as_str(), path) {
            ("GET", "health") => ok(obj! { ok: true }),
            ("GET", "status") => {
                let semantic = self.semantic.as_ref().and_then(|s| s.status()).map(|s| obj! { model: s.model, ready: s.ready, indexed: s.indexed, error: s.error });
                let notes = self.lock().len();
                ok(obj! { notes: notes, ocr: !ocr::languages().is_empty(), semantic: semantic, models: self.engine.as_ref().map(|e| e.brief()) })
            }
            ("POST", "semantic/search") => self.nearest(r),
            ("GET", "semantic/links") => self.similar(),
            _ => return None,
        })
    }

    fn model(&self) -> Result<&Semantic, Error> {
        self.semantic.as_deref().ok_or_else(|| Error::Invalid("Los modelos están desactivados en el servidor".into()))
    }

    fn nearest(&self, r: &Request) -> Reply {
        let b = body(r)?;
        let text: String = b.get("text").str().chars().take(4000).collect();
        if text.trim().is_empty() { return ok(Vec::<Json>::new()); }
        let hits = self.model()?.search(&text, 12).map_err(|e| Error::Invalid(e.to_string()))?;
        let z = self.lock();
        ok(hits.into_iter().filter(|h| z.has(h.0)).filter_map(|(id, s)| Some(obj! { id: z.repo().note(id).ok()?.uid, score: Json::Num((s as f64 * 1000.0).round() / 1000.0) })).collect::<Vec<_>>())
    }

    fn similar(&self) -> Reply {
        let pairs = self.model()?.pairs();
        let z = self.lock();
        let (mut names, mut at) = (Vec::new(), std::collections::HashMap::new());
        let mut out = Vec::new();
        for &(a, b, s) in pairs.iter().filter(|p| z.has(p.0) && z.has(p.1)) {
            for id in [a, b] {
                if let std::collections::hash_map::Entry::Vacant(e) = at.entry(id) { e.insert(names.len()); names.push(Json::Str(z.repo().note(id)?.uid)); }
            }
            out.extend([Json::from(at[&a]), Json::from(at[&b]), Json::Num((s as f64 * 100.0).round())]);
        }
        ok(obj! { ids: Json::Arr(names), pairs: Json::Arr(out) })
    }

    fn sync(&self, r: &Request) -> Reply {
        let b = body(r)?;
        let since = int(b.get("since"));
        let sources = b.get("sources").items().iter().map(source_change).collect::<Result<Vec<_>, _>>()?;
        let notes = b.get("notes").items().iter().map(note_change).collect::<Result<Vec<_>, _>>()?;
        let drafts = b.get("drafts").items().iter().map(draft_change).collect::<Result<Vec<_>, _>>()?;
        let wrote = !sources.is_empty() || !notes.is_empty();
        let mut z = self.lock();
        let server = z.repo().server_id()?;
        // Si el dispositivo venía de otro servidor, sus versiones aquí no significan nada: que empiece de cero.
        let from = b.get("server").str();
        if !from.is_empty() && from != server { return ok(obj! { server: server, reset: true }); }
        z.push(sources, notes)?;
        z.push_drafts(drafts)?;
        let c = z.pull(since, 500)?;
        let missing = z.repo().missing_blobs()?;
        drop(z);
        if let (true, Some(s)) = (wrote, &self.semantic) { s.wake(); }
        ok(obj! {
            server: server, cursor: c.cursor, more: c.more, missing: missing,
            sources: c.sources.into_iter().map(|s| obj! {
                id: s.uid, rev: s.rev, deleted: s.deleted, kind: s.kind.as_str(), title: s.title, author: s.author, extent: s.extent, cover: s.cover, updated: s.updated
            }).collect::<Vec<_>>(),
            drafts: c.drafts.into_iter().map(|d| obj! {
                id: d.uid, rev: d.rev, deleted: d.deleted, source: d.source, locator: d.locator, text: d.text, quote: d.quote,
                image: d.image, state: d.state as u8 as u32, note: d.note, created: d.created, updated: d.updated
            }).collect::<Vec<_>>(),
            notes: c.notes.into_iter().map(|n| obj! {
                id: n.uid, rev: n.rev, deleted: n.deleted, address: n.address, title: n.title, body: n.body, quote: n.quote,
                source: n.source, locator: n.locator, parent: n.parent, created: n.created, updated: n.updated
            }).collect::<Vec<_>>()
        })
    }

    fn route(&self, r: &Request, path: &str, me: Option<&str>) -> Reply {
        if let Some(rest) = path.strip_prefix("devices") { return self.paired(r, rest.trim_start_matches('/'), me); }
        if let Some(reply) = self.heavy(r, path) { return reply; }
        if (r.method.as_str(), path) == ("POST", "sync") { return self.sync(r); }
        let mut z = self.lock();
        let parts: Vec<&str> = path.split('/').collect();
        let num = |k: &str| r.param(k).and_then(|v| v.parse::<u32>().ok());
        let limit = num("limit").unwrap_or(50).clamp(1, 200) as usize;
        match (r.method.as_str(), parts.as_slice()) {
            ("GET", ["stats"]) => ok(obj! { notes: z.len(), links: z.link_count() }),
            ("GET", ["blobs", id]) => {
                let mut res = Response::new(200, "image/jpeg", z.repo().blob(id)?);
                res.headers.push(("Cache-Control", "private, max-age=31536000, immutable".into()));
                Ok(res)
            }
            ("PUT", ["blobs", id]) => {
                uid(id)?;
                if !r.body.starts_with(b"\xff\xd8\xff") || r.body.len() > 4 * 1024 * 1024 { return Err(Error::Invalid("La imagen tiene que ser un JPEG de menos de 4 MB".into())); }
                z.repo_mut().save_blob(id, &r.body)?;
                Ok(Response::new(204, "", ""))
            }
            ("GET", ["sources"]) => ok(z.sources()?.into_iter().map(source).collect::<Vec<_>>()),
            ("POST", ["sources"]) => {
                let b = body(r)?;
                let kind = SourceKind::parse(b.get("kind").str()).ok_or_else(|| Error::Invalid("Tipo de fuente desconocido".into()))?;
                let id = z.add_source(SourceDraft { kind, title: b.get("title").str().into(), author: b.get("author").str().into(), extent: b.get("extent").uint().unwrap_or(0) })?;
                created(id)
            }
            ("GET", ["notes"]) => ok(z.recent(Page {
                source: num("source"), kind: r.param("kind").and_then(SourceKind::parse), offset: num("offset").unwrap_or(0) as usize, limit,
            })?.into_iter().map(note).collect::<Vec<_>>()),
            ("POST", ["notes"]) => created(z.create(draft(&body(r)?)?)?),
            ("GET", ["notes", id]) => ok(view(z.view(parse(id)?)?)),
            ("PUT", ["notes", id]) => { z.update(parse(id)?, draft(&body(r)?)?)?; Ok(Response::new(204, "", "")) }
            ("DELETE", ["notes", id]) => { z.remove(parse(id)?)?; Ok(Response::new(204, "", "")) }
            ("GET", ["search"]) => ok(z.search(r.param("q").unwrap_or(""), limit)?.into_iter().map(note).collect::<Vec<_>>()),
            ("POST", ["suggest"]) => {
                let b = body(r)?;
                let s = z.suggest(b.get("text").str(), b.get("id").uint(), limit.min(20))?;
                let refs = z.refs(&s.iter().map(|s| s.id).collect::<Vec<_>>())?;
                ok(refs.into_iter().zip(s).map(suggestion).collect::<Vec<_>>())
            }
            ("GET", ["refs"]) => {
                let ids: Vec<Id> = r.param("ids").unwrap_or("").split(',').filter_map(|v| v.parse().ok()).take(200).collect();
                ok(z.refs(&ids)?.into_iter().map(note_ref).collect::<Vec<_>>())
            }
            ("GET", ["path"]) => {
                let (Some(a), Some(b)) = (num("from"), num("to")) else { return Err(Error::Invalid("Faltan from y to".into())) };
                ok(z.path(a, b)?.map(|p| p.into_iter().map(note_ref).collect::<Vec<_>>()))
            }
            ("GET", ["graph"]) => {
                let map = z.map()?.to_vec();
                drop(z);
                let tag = format!("\"{:016x}\"", fnv(&map));
                let mut res = if r.header("if-none-match") == Some(&tag) { Response::new(304, "", "") } else { Response::new(200, "application/octet-stream", map) };
                res.headers.push(("ETag", tag));
                res.headers.push(("Cache-Control", "no-cache".into()));
                Ok(res)
            }
            _ => Err(Error::NotFound),
        }
    }
}

fn fnv(b: &[u8]) -> u64 { b.iter().fold(0xcbf29ce484222325, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3)) }

fn created(id: Id) -> Reply { Ok(Response::new(201, "application/json", obj! { id: id }.to_string())) }
fn int(j: &Json) -> i64 { if let Json::Num(n) = j { *n as i64 } else { 0 } }
fn uid(s: &str) -> Result<String, Error> {
    let good = (8..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric());
    good.then(|| s.into()).ok_or_else(|| Error::Invalid("Identificador no válido".into()))
}
fn opt_uid(j: &Json) -> Result<Option<String>, Error> { if j.str().is_empty() { Ok(None) } else { uid(j.str()).map(Some) } }
fn source_change(j: &Json) -> Result<SourceChange, Error> {
    Ok(SourceChange {
        uid: uid(j.get("id").str())?, rev: int(j.get("rev")), deleted: *j.get("deleted") == Json::Bool(true),
        kind: SourceKind::parse(j.get("kind").str()).unwrap_or(SourceKind::Document), title: j.get("title").str().into(), author: j.get("author").str().into(),
        extent: j.get("extent").uint().unwrap_or(0), cover: opt_uid(j.get("cover"))?.unwrap_or_default(), updated: int(j.get("updated")),
    })
}
fn note_change(j: &Json) -> Result<NoteChange, Error> {
    Ok(NoteChange {
        uid: uid(j.get("id").str())?, rev: int(j.get("rev")), deleted: *j.get("deleted") == Json::Bool(true), address: j.get("address").str().into(),
        title: j.get("title").str().into(), body: j.get("body").str().into(), quote: j.get("quote").str().into(), source: opt_uid(j.get("source"))?,
        locator: j.get("locator").uint(), parent: opt_uid(j.get("parent"))?, created: int(j.get("created")), updated: int(j.get("updated")),
    })
}
fn draft_change(j: &Json) -> Result<DraftChange, Error> {
    Ok(DraftChange {
        uid: uid(j.get("id").str())?, rev: int(j.get("rev")), deleted: *j.get("deleted") == Json::Bool(true), source: opt_uid(j.get("source"))?,
        locator: j.get("locator").uint(), text: j.get("text").str().into(), quote: j.get("quote").str().into(), image: opt_uid(j.get("image"))?.unwrap_or_default(),
        state: match int(j.get("state")) { 1 => DraftState::Card, 2 => DraftState::Kept, _ => DraftState::Open }, note: opt_uid(j.get("note"))?,
        created: int(j.get("created")), updated: int(j.get("updated")),
    })
}
fn parse(id: &str) -> Result<Id, Error> { id.parse().map_err(|_| Error::NotFound) }
pub fn draft(b: &Json) -> Result<NoteDraft, Error> {
    Ok(NoteDraft {
        title: b.get("title").str().into(), body: b.get("body").str().into(), quote: b.get("quote").str().into(),
        source: b.get("source").uint(), locator: b.get("locator").uint(), parent: b.get("parent").uint(),
    })
}

fn source(s: Source) -> Json {
    obj! { id: s.id, kind: s.kind.as_str(), title: s.title, author: s.author, extent: s.extent, cover: s.cover, notes: s.note_count }
}
fn note(n: Note) -> Json {
    obj! { id: n.id, address: n.address, title: n.title, body: n.body, quote: n.quote, source: n.source, locator: n.locator, created: n.created, updated: n.updated }
}
fn note_ref(r: NoteRef) -> Json { obj! { id: r.id, address: r.address, title: r.title, kind: r.kind.map(SourceKind::as_str) } }
fn suggestion((r, s): (NoteRef, Suggestion)) -> Json {
    obj! { id: r.id, address: r.address, title: r.title, kind: r.kind.map(SourceKind::as_str), terms: s.shared_terms, common: s.shared_neighbours }
}
fn view(v: NoteView) -> Json {
    let refs = |v: Vec<NoteRef>| v.into_iter().map(note_ref).collect::<Vec<_>>();
    obj! { note: note(v.note), links: refs(v.links), backlinks: refs(v.backlinks), related: v.related.into_iter().map(suggestion).collect::<Vec<_>>() }
}
