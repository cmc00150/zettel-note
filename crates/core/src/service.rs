//! Casos de uso. Mantiene en memoria solo lo que hace falta para responder al
//! instante (grafo, títulos plegados, índice de palabras); el texto queda en el repositorio.

use crate::{
    address, graph::Graph, layout, markup, similar::TermIndex, snapshot::{Snapshot, NO_KIND},
    Error, Id, Note, NoteDraft, NoteRef, Page, Repository, Result, Source, SourceDraft, Suggestion,
};
use std::collections::{HashMap, HashSet};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Zettel<R> {
    repo: R,
    graph: Graph,
    terms: TermIndex,
    ids: Vec<Id>, // 0 = hueco de una ficha borrada
    addresses: Vec<String>,
    source: Vec<Option<Id>>,
    index: HashMap<Id, u32>,
    uids: HashMap<String, Id>,
    titles: HashMap<String, Id>,
    /// Enlaces a fichas que aún no existen: título plegado → quién las espera.
    pending: HashMap<String, Vec<Id>>,
    map: Option<Vec<u8>>,
}

pub struct NoteView {
    pub note: Note,
    pub links: Vec<NoteRef>,
    pub backlinks: Vec<NoteRef>,
    pub related: Vec<(NoteRef, Suggestion)>,
}

impl<R: Repository> Zettel<R> {
    pub fn open(repo: R) -> Result<Self> {
        let mut z = Zettel {
            repo, graph: Graph::default(), terms: TermIndex::default(), ids: vec![],
            addresses: vec![], source: vec![], index: HashMap::new(), uids: HashMap::new(), titles: HashMap::new(), pending: HashMap::new(), map: None,
        };
        let (repo, mut notes) = (&z.repo, Vec::new());
        repo.each_note(&mut |n| notes.push(n))?;
        for n in &notes { z.index_note(n); }
        for n in &notes { z.await_missing(n.id, &n.body); }
        for (a, b) in z.repo.links()? {
            if let (Some(&a), Some(&b)) = (z.index.get(&a), z.index.get(&b)) { z.graph.link(a, b); }
        }
        Ok(z)
    }

    pub fn repo(&self) -> &R { &self.repo }
    pub fn repo_mut(&mut self) -> &mut R { &mut self.repo }
    pub fn by_uid(&self, uid: &str) -> Option<Id> { self.uids.get(uid).copied() }
    pub fn has(&self, id: Id) -> bool { self.index.contains_key(&id) }

    pub fn len(&self) -> usize { self.index.len() }
    pub fn is_empty(&self) -> bool { self.index.is_empty() }
    pub fn link_count(&self) -> usize { self.graph.edge_count() }

    pub fn sources(&self) -> Result<Vec<Source>> { self.repo.sources() }

    pub fn add_source(&mut self, mut s: SourceDraft) -> Result<Id> {
        s.title = one_line(&s.title);
        s.author = one_line(&s.author);
        if s.title.is_empty() { return Err(Error::Invalid("La fuente necesita un título".into())); }
        self.save_source(&Source {
            id: 0, uid: String::new(), kind: s.kind, title: s.title, author: s.author, extent: s.extent, cover: String::new(),
            updated: now(), rev: 0, note_count: 0,
        })
    }

    pub fn save_source(&mut self, s: &Source) -> Result<Id> {
        self.map = None;
        self.repo.save_source(s)
    }

    /// Las fichas de la fuente se quedan, como ideas propias.
    pub fn remove_source(&mut self, id: Id) -> Result<()> {
        self.repo.remove_source(id)?;
        for s in &mut self.source { if *s == Some(id) { *s = None; } }
        self.map = None;
        Ok(())
    }

    pub fn recent(&self, page: Page) -> Result<Vec<Note>> { self.repo.recent(page) }
    pub fn search(&self, q: &str, limit: usize) -> Result<Vec<Note>> {
        if q.trim().is_empty() { return Ok(vec![]); }
        self.repo.search(q, limit)
    }

    pub fn view(&self, id: Id) -> Result<NoteView> {
        let i = self.slot(id)?;
        let note = self.repo.note(id)?;
        let sugg = self.suggest(&format!("{} {}", note.title, note.body), Some(id), 4)?;
        let refs = self.repo.note_refs(&sugg.iter().map(|s| s.id).collect::<Vec<_>>())?;
        Ok(NoteView {
            links: self.repo.note_refs(&self.to_ids(self.graph.links(i)))?,
            backlinks: self.repo.note_refs(&self.to_ids(self.graph.backlinks(i)))?,
            related: refs.into_iter().zip(sugg).collect(),
            note,
        })
    }

    pub fn create(&mut self, d: NoteDraft) -> Result<Id> {
        let title = self.check_title(&d.title, None)?;
        if let Some(p) = d.parent { self.slot(p)?; }
        let now = now();
        self.write(Note {
            id: 0, uid: String::new(), address: String::new(), title, body: d.body.trim().into(), quote: d.quote.trim().into(),
            source: d.source, locator: d.locator, parent: d.parent, created: now, updated: now, rev: 0,
        })
    }

    pub fn update(&mut self, id: Id, d: NoteDraft) -> Result<()> {
        self.slot(id)?;
        let old = self.repo.note(id)?;
        let title = self.check_title(&d.title, Some(id))?;
        self.write(Note {
            title, body: d.body.trim().into(), quote: d.quote.trim().into(), source: d.source, locator: d.locator, updated: now(), ..old
        })?;
        Ok(())
    }

    /// Guarda una ficha nueva (id 0) o existente. No falla por choques: si el título o
    /// el número ya están cogidos, busca otros libres. Si cambia el título, corrige los
    /// enlaces que apuntaban al anterior.
    pub(crate) fn write(&mut self, mut note: Note) -> Result<Id> {
        let old = if note.id == 0 { None } else { Some(self.repo.note(note.id)?) };
        note.title = self.free_title(&note.title, note.id);
        if old.is_none() && (!address::valid(&note.address) || self.addresses.contains(&note.address)) {
            note.address = self.next_address(note.parent)?;
        }
        let mut touched = Vec::new();
        if let Some(old) = old.as_ref().filter(|o| o.title != note.title) {
            for b in self.to_ids(self.graph.backlinks(self.slot(note.id)?)) {
                let mut n = self.repo.note(b)?;
                let body = markup::retarget(&n.body, &old.title, &note.title);
                if body != n.body { n.body = body; n.updated = note.updated; touched.push(n); }
            }
        }
        // La continuación queda enlazada con la ficha de la que nace.
        let mut links = self.resolve(&note.body, note.id);
        if let Some(p) = note.parent { if !links.contains(&p) { links.push(p); } }
        note.id = self.repo.save(&note, &links, &touched)?;
        if note.uid.is_empty() { note.uid = self.repo.note(note.id)?.uid; }
        if let Some(old) = old { self.titles.remove(&markup::fold(&old.title)); }
        self.index_note(&note);
        for t in &touched { self.index_note(t); }
        self.relink(note.id, &links);
        self.await_missing(note.id, &note.body);
        self.adopt(note.id, &note.title)?;
        Ok(note.id)
    }

    fn next_address(&self, parent: Option<Id>) -> Result<String> {
        Ok(match parent {
            Some(p) => address::child(&self.addresses[self.slot(p)? as usize], self.addresses.iter().map(String::as_str)),
            None => (self.addresses.iter().filter_map(|a| leading_number(a)).max().unwrap_or(0) + 1).to_string(),
        })
    }

    fn free_title(&self, title: &str, me: Id) -> String {
        let base = one_line(&title.replace("[[", "").replace("]]", ""));
        let base = if base.is_empty() { "Sin título".into() } else { base };
        let free = |t: &str| self.titles.get(&markup::fold(t)).is_none_or(|&id| id == me);
        if free(&base) { return base; }
        (2..).map(|k| format!("{base} ({k})")).find(|t| free(t)).unwrap()
    }

    pub fn remove(&mut self, id: Id) -> Result<()> {
        let i = self.slot(id)?;
        let Note { title, uid, .. } = self.repo.note(id)?;
        self.repo.remove(id)?;
        self.uids.remove(&uid);
        self.titles.remove(&markup::fold(&title));
        // Quien la enlazaba vuelve a quedar a la espera de una ficha con ese título.
        let waiting = self.to_ids(self.graph.backlinks(i));
        self.pending.entry(markup::fold(&title)).or_default().extend(waiting);
        self.graph.isolate(i);
        self.terms.remove(i);
        self.index.remove(&id);
        self.ids[i as usize] = 0;
        self.addresses[i as usize].clear();
        self.map = None;
        Ok(())
    }

    /// Fichas que podrían conectar con un texto. Suma palabras compartidas
    /// y vecinos en común.
    pub fn suggest(&self, text: &str, of: Option<Id>, k: usize) -> Result<Vec<Suggestion>> {
        let me = of.and_then(|id| self.index.get(&id).copied());
        let mut linked: HashSet<u32> = me.map(|i| self.graph.neighbours(i).collect()).unwrap_or_default();
        linked.extend(markup::links(text).iter().filter_map(|t| self.index.get(self.titles.get(&markup::fold(t))?).copied()));

        let mut out: HashMap<u32, Suggestion> = HashMap::new();
        let mut add = |i: u32, score: f32, terms: Vec<String>, common: u32| {
            if Some(i) == me || linked.contains(&i) { return; }
            let e = out.entry(i).or_insert(Suggestion { id: self.ids[i as usize], score: 0.0, shared_terms: vec![], shared_neighbours: 0 });
            e.score += score;
            e.shared_neighbours += common;
            if !terms.is_empty() { e.shared_terms = terms; }
        };
        for (i, score, terms) in self.terms.similar(text, 24) { add(i, score, terms, 0); }
        if let Some(i) = me {
            for m in self.graph.neighbours(i) {
                let d = self.graph.degree(m);
                if d > 200 { continue; } // un índice enorme no relaciona a sus miembros
                for w in self.graph.neighbours(m) { add(w, 0.5 / (1.0 + d as f32).ln(), vec![], 1); }
            }
        }
        let mut v: Vec<_> = out.into_values().collect();
        v.sort_unstable_by(|a, b| b.score.total_cmp(&a.score).then(a.id.cmp(&b.id)));
        v.truncate(k);
        Ok(v)
    }

    pub fn refs(&self, ids: &[Id]) -> Result<Vec<NoteRef>> { self.repo.note_refs(ids) }

    pub fn path(&self, from: Id, to: Id) -> Result<Option<Vec<NoteRef>>> {
        let p = self.graph.path(self.slot(from)?, self.slot(to)?);
        p.map(|p| self.repo.note_refs(&self.to_ids(&p))).transpose()
    }

    /// Mapa en formato [`ZGR1`](crate::snapshot). Se recalcula solo si algo cambió,
    /// partiendo de las posiciones guardadas.
    pub fn map(&mut self) -> Result<&[u8]> {
        if self.map.is_none() { self.map = Some(self.draw_map()?); }
        Ok(self.map.as_deref().unwrap())
    }

    fn draw_map(&mut self) -> Result<Vec<u8>> {
        // Compacta los huecos de fichas borradas.
        let live: Vec<u32> = (0..self.ids.len() as u32).filter(|&i| self.ids[i as usize] != 0).collect();
        let mut dense = vec![u32::MAX; self.ids.len()];
        for (k, &i) in live.iter().enumerate() { dense[i as usize] = k as u32; }
        let mut g = Graph::with_nodes(live.len());
        for (a, b) in self.graph.edges() { g.link(dense[a as usize], dense[b as usize]); }

        let saved: HashMap<Id, layout::Point> = self.repo.positions()?.into_iter().collect();
        let ids: Vec<Id> = live.iter().map(|&i| self.ids[i as usize]).collect();
        let warm: Vec<_> = ids.iter().map(|id| saved.get(id).copied()).collect();
        let known = warm.iter().flatten().count();
        // Con casi todo colocado bastan unas pocas pasadas para hacer sitio a lo nuevo.
        let rounds = if known * 10 >= ids.len() * 9 && known > 0 { 12 } else { 300 };
        let weight = g.rank();
        let ideas = layout::force(&g, &weight, if rounds == 12 { &warm } else { &[] }, rounds);
        self.repo.save_positions(&ids.iter().copied().zip(ideas.iter().copied()).collect::<Vec<_>>())?;

        let kinds: HashMap<Id, u8> = self.repo.sources()?.iter().map(|s| (s.id, s.kind as u8)).collect();
        let group: Vec<u32> = live.iter().map(|&i| self.source[i as usize].unwrap_or(0)).collect();
        let kind: Vec<u8> = group.iter().map(|s| kinds.get(s).copied().unwrap_or(NO_KIND)).collect();
        Ok(Snapshot {
            ids: &ids, ideas: &ideas, sources: &layout::grouped(&group, &weight), weight: &weight, kind: &kind,
            edges: &g.edges().collect::<Vec<_>>(),
        }.encode())
    }

    fn slot(&self, id: Id) -> Result<u32> { self.index.get(&id).copied().ok_or(Error::NotFound) }
    fn to_ids(&self, v: &[u32]) -> Vec<Id> { v.iter().map(|&i| self.ids[i as usize]).collect() }

    fn resolve(&self, body: &str, me: Id) -> Vec<Id> {
        let mut v: Vec<Id> = markup::links(body).iter().filter_map(|t| self.titles.get(&markup::fold(t)).copied()).filter(|&t| t != me).collect();
        let mut seen = HashSet::new();
        v.retain(|x| seen.insert(*x));
        v
    }

    fn await_missing(&mut self, id: Id, body: &str) {
        for t in markup::links(body) {
            let key = markup::fold(t);
            if !self.titles.contains_key(&key) { self.pending.entry(key).or_default().push(id); }
        }
    }

    /// Una ficha nueva recoge los enlaces que ya la nombraban antes de existir.
    fn adopt(&mut self, id: Id, title: &str) -> Result<()> {
        let key = markup::fold(title);
        for from in self.pending.remove(&key).unwrap_or_default() {
            let Some(&i) = self.index.get(&from) else { continue };
            let still = markup::links(&self.repo.note(from)?.body).iter().any(|t| markup::fold(t) == key);
            if from != id && still && self.graph.link(i, self.index[&id]) { self.repo.add_link(from, id)?; }
        }
        Ok(())
    }

    /// Los enlaces van por título, así que no puede haber dos iguales.
    fn check_title(&self, title: &str, me: Option<Id>) -> Result<String> {
        let title = one_line(title);
        if title.is_empty() { return Err(Error::Invalid("La ficha necesita un título".into())); }
        if title.contains("[[") || title.contains("]]") { return Err(Error::Invalid("El título no puede llevar corchetes dobles".into())); }
        match self.titles.get(&markup::fold(&title)) {
            Some(&id) if Some(id) != me => Err(Error::Invalid(format!("Ya hay una ficha titulada «{title}»"))),
            _ => Ok(title),
        }
    }

    fn index_note(&mut self, n: &Note) {
        let i = *self.index.entry(n.id).or_insert_with(|| {
            self.ids.push(n.id);
            self.addresses.push(n.address.clone());
            self.source.push(None);
            self.graph.add_node()
        });
        self.source[i as usize] = n.source;
        self.uids.insert(n.uid.clone(), n.id);
        self.titles.insert(markup::fold(&n.title), n.id);
        let text = format!("{} {} {}", n.title, n.body, n.quote);
        self.terms.set(i, &text);
        self.map = None;
    }

    fn relink(&mut self, id: Id, links: &[Id]) {
        let i = self.index[&id];
        self.graph.clear_links(i);
        for l in links { self.graph.link(i, self.index[l]); }
    }
}

fn leading_number(a: &str) -> Option<u64> { a.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok() }
fn one_line(s: &str) -> String { s.split_whitespace().collect::<Vec<_>>().join(" ") }
pub(crate) fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
