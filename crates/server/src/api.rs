//! Rutas de la API. Traduce HTTP ↔ casos de uso; aquí no hay lógica de fichero.

use crate::{engine::{Engine, Role}, files::Files, http::{Request, Response}, json::Json, obj, ocr, repo::SqliteRepo, semantic::Semantic};
use std::sync::{Arc, Mutex, MutexGuard};
use zettel_core::{service::NoteView, semantic::Vectors, sync::{DraftChange, DraftState, NoteChange, SourceChange}, Error, Id, Note, NoteDraft, NoteRef, Page, Repository, Source, SourceDraft, SourceKind, Suggestion, Zettel};

pub struct Api {
    /// El fichero común. La app de escritorio no lleva: sus fichas están en la ventana.
    pub zettel: Option<Arc<Mutex<Zettel<SqliteRepo>>>>,
    /// Los modelos de este equipo; `None` si se han desactivado.
    pub engine: Option<Arc<Engine>>,
    pub semantic: Option<Arc<Semantic>>,
    /// Obligatorio si el servidor escucha fuera de este equipo.
    pub token: Option<String>,
    /// Orígenes web admitidos además del propio y de la app móvil.
    pub origins: Vec<String>,
    pub files: Files,
}

type Reply = Result<Response, Error>;

/// Desde dónde cargan su interfaz la app de escritorio y la de Tauri en cada sistema.
const APP_ORIGINS: &[&str] = &["http://127.0.0.1:47615", "tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

impl Api {
    pub fn handle(&self, r: &Request) -> Response {
        let origin = r.header("origin").map(str::to_owned);
        let host = r.header("host").unwrap_or("");
        let own = |o: &str| o.split_once("://").is_some_and(|(_, h)| h == host);
        // Una página del propio equipo de quien pregunta: el token decide si puede pasar.
        let allowed = origin.as_deref().is_none_or(|o| own(o) || APP_ORIGINS.contains(&o) || (self.token.is_some() && o.strip_prefix("http://").is_some_and(is_loopback)) || self.origins.iter().any(|x| x == o));

        let mut res = if !allowed {
            error(403, "Origen no permitido")
        } else if self.token.is_none() && !is_loopback(host) {
            // Sin token solo se atiende a este equipo; mirar Host frena el DNS rebinding.
            error(403, "Host no permitido")
        } else if r.method == "OPTIONS" {
            Response::new(204, "", "")
        } else if let Some(path) = r.path.strip_prefix("/api/") {
            if path != "health" && !self.authorised(r) {
                error(401, "Falta el token o no es válido")
            } else {
                self.route(r, path).unwrap_or_else(|e| match e {
                    Error::NotFound => error(404, "No existe"),
                    Error::Invalid(m) => error(400, &m),
                    Error::Storage(m) => { eprintln!("error: {m}"); error(500, "Error al guardar o leer los datos") }
                })
            }
        } else { self.files.serve(r) };

        if let (true, Some(o)) = (allowed, origin) {
            res.headers.push(("Access-Control-Allow-Origin", o));
            res.headers.push(("Vary", "Origin".into()));
            res.headers.push(("Access-Control-Allow-Headers", "authorization, content-type".into()));
            res.headers.push(("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE".into()));
            res.headers.push(("Access-Control-Max-Age", "600".into()));
        }
        res
    }

    fn authorised(&self, r: &Request) -> bool {
        let Some(token) = &self.token else { return true };
        let given = r.header("authorization").and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
        // Compara siempre todo el token: el tiempo no delata cuántas letras acierta.
        given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
    }

    fn lock(&self) -> Result<MutexGuard<'_, Zettel<SqliteRepo>>, Error> { Ok(self.zettel.as_ref().ok_or(Error::NotFound)?.lock().unwrap_or_else(|p| p.into_inner())) }

    /// Modelos: lo mismo para la app de escritorio y para el servidor. De lo que llega aquí no se guarda nada.
    fn models(&self, r: &Request, path: &str) -> Reply {
        let e = self.engine.as_ref().ok_or_else(|| Error::Invalid("Los modelos están desactivados en este equipo".into()))?;
        let done = || Ok(Response::new(204, "", ""));
        let changed = || if let Some(s) = &self.semantic { s.wake(); };
        match (r.method.as_str(), path) {
            ("GET", "") => ok(e.state()),
            ("PUT", "choice") => { let b = body(r)?; e.choose(Role::parse(b.get("role").str())?, Some(b.get("tag").str()).filter(|t| !t.is_empty()))?; changed(); done() }
            ("POST", "pull") => { e.pull(body(r)?.get("tag").str())?; done() }
            ("DELETE", "pull") => { e.cancel(); done() }
            ("POST", "remove") => { e.remove(body(r)?.get("tag").str())?; changed(); done() }
            ("POST", "embed") => {
                let (b, model) = (body(r)?, e.embedder()?);
                let v = if b.get("query").str().trim().is_empty() {
                    let texts: Vec<_> = b.get("texts").items().iter().take(64).map(|t| (t.get("title").str().into(), t.get("text").str().chars().take(8000).collect())).collect();
                    if texts.is_empty() { vec![] } else { e.documents(&model, &texts)? }
                } else { vec![e.query(&model, &b.get("query").str().chars().take(4000).collect::<String>())?] };
                ok(obj! { model: model, vectors: v.into_iter().map(|v| Json::Arr(v.into_iter().map(|x| Json::Num(x.into())).collect())).collect::<Vec<_>>() })
            }
            ("POST", "pairs") => {
                // Dos bytes con las dimensiones y, detrás, los vectores seguidos.
                let bad = || Error::Invalid("Vectores mal formados".into());
                let (head, rest) = r.body.split_at_checked(2).ok_or_else(bad)?;
                let dims = u16::from_le_bytes([head[0], head[1]]) as usize;
                if dims == 0 || rest.len() % dims != 0 { return Err(bad()); }
                let mut v = Vectors::default();
                for (i, row) in rest.chunks(dims).enumerate() { v.set(i as Id, &row.iter().map(|&b| b as i8).collect::<Vec<_>>()); }
                ok(v.pairs(4).into_iter().flat_map(|(a, b, s)| [Json::from(a), Json::from(b), Json::Num((s as f64 * 100.0).round())]).collect::<Vec<_>>())
            }
            ("POST", "ask") => { let b = body(r)?; Ok(Response::streaming("application/x-ndjson", e.ask(b.get("task").str(), b.get("question").str(), b.get("cards").items())?)) }
            _ => Err(Error::NotFound),
        }
    }

    /// Lo que puede tardar: se atiende sin bloquear el fichero.
    fn heavy(&self, r: &Request, path: &str) -> Option<Reply> {
        if let Some(p) = path.strip_prefix("models") { return Some(self.models(r, p.trim_start_matches('/'))); }
        Some(match (r.method.as_str(), path) {
            ("GET", "health") => ok(obj! { ok: true, desktop: self.zettel.is_none() }),
            ("GET", "status") => {
                let semantic = self.semantic.as_ref().and_then(|s| s.status()).map(|s| obj! { model: s.model, ready: s.ready, indexed: s.indexed, error: s.error });
                let notes = self.lock().map_or(0, |z| z.len());
                ok(obj! { notes: notes, ocr: !ocr::languages().is_empty(), semantic: semantic, models: self.engine.as_ref().map(|e| e.brief()) })
            }
            ("POST", "ocr") => ocr::read(r.body.clone()).and_then(|tsv| ok(obj! { tsv: tsv })),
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
        let z = self.lock()?;
        ok(hits.into_iter().filter(|h| z.has(h.0)).filter_map(|(id, s)| Some(obj! { id: z.repo().note(id).ok()?.uid, score: Json::Num((s as f64 * 1000.0).round() / 1000.0) })).collect::<Vec<_>>())
    }

    fn similar(&self) -> Reply {
        let pairs = self.model()?.pairs();
        let z = self.lock()?;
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
        let mut z = self.lock()?;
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

    fn route(&self, r: &Request, path: &str) -> Reply {
        if let Some(reply) = self.heavy(r, path) { return reply; }
        if (r.method.as_str(), path) == ("POST", "sync") { return self.sync(r); }
        let mut z = self.lock()?;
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

fn is_loopback(host: &str) -> bool {
    let name = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host, |h| h.0);
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}
fn fnv(b: &[u8]) -> u64 { b.iter().fold(0xcbf29ce484222325, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3)) }

fn ok(v: impl Into<Json>) -> Reply { Ok(Response::new(200, "application/json", v.into().to_string())) }
fn created(id: Id) -> Reply { Ok(Response::new(201, "application/json", obj! { id: id }.to_string())) }
fn error(status: u16, m: &str) -> Response { Response::new(status, "application/json", obj! { error: m }.to_string()) }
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
fn body(r: &Request) -> Result<Json, Error> {
    std::str::from_utf8(&r.body).ok().and_then(Json::parse).ok_or_else(|| Error::Invalid("El cuerpo no es JSON válido".into()))
}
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
