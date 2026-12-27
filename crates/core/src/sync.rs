//! Sincronización entre dispositivos.
//!
//! Cada dispositivo trabaja con su copia y sube lo que cambió. `rev` dice sobre qué
//! versión se editó: si el servidor ya tiene otra más nueva, hay conflicto. Entonces
//! queda la última escrita y el texto de la otra se conserva en una ficha aparte.
//! Entre borrar y editar, gana editar. Nunca se pierde texto.

use crate::{service::Zettel, Id, Note, Repository, Result, Source, SourceKind};
use std::collections::HashMap;

/// Una ficha tal como viaja: con `uid` en lugar de ids locales. Al subir, `rev` es
/// la versión de partida; al bajar, la actual.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteChange {
    pub uid: String,
    pub rev: i64,
    pub deleted: bool,
    pub address: String,
    pub title: String,
    pub body: String,
    pub quote: String,
    pub source: Option<String>,
    pub locator: Option<u32>,
    pub parent: Option<String>,
    pub created: i64,
    pub updated: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceChange {
    pub uid: String,
    pub rev: i64,
    pub deleted: bool,
    pub kind: SourceKind,
    pub title: String,
    pub author: String,
    pub extent: u32,
    pub cover: String,
    pub updated: i64,
}

/// En qué punto está un borrador. El número viaja y se guarda: solo se pueden añadir.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum DraftState {
    /// Por procesar.
    #[default]
    Open = 0,
    /// Ya es una ficha: la de `note`.
    Card = 1,
    /// Se queda como nota de lectura de su fuente.
    Kept = 2,
}

/// Apunte tomado mientras se lee. No es una ficha: no tiene título, ni número, ni sale en el mapa.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DraftChange {
    pub uid: String,
    pub rev: i64,
    pub deleted: bool,
    pub source: Option<String>,
    pub locator: Option<u32>,
    pub text: String,
    pub quote: String,
    /// Foto pendiente de leer (id de un blob); vacío si no tiene.
    pub image: String,
    pub state: DraftState,
    /// Ficha que salió de este borrador.
    pub note: Option<String>,
    pub created: i64,
    pub updated: i64,
}

#[derive(Default, Debug)]
pub struct Changes {
    pub drafts: Vec<DraftChange>,
    pub sources: Vec<SourceChange>,
    pub notes: Vec<NoteChange>,
    /// Desde dónde pedir la próxima vez.
    pub cursor: i64,
    pub more: bool,
}

impl<R: Repository> Zettel<R> {
    pub fn pull(&self, since: i64, limit: usize) -> Result<Changes> { self.repo().changes(since, limit) }

    pub fn push(&mut self, sources: Vec<SourceChange>, notes: Vec<NoteChange>) -> Result<()> {
        let mut known: HashMap<String, Source> = self.sources()?.into_iter().map(|s| (s.uid.clone(), s)).collect();
        for s in sources {
            let current = known.get(&s.uid);
            if s.deleted {
                if let Some(c) = current.filter(|c| s.rev >= c.rev) {
                    let id = c.id;
                    self.remove_source(id)?;
                    known.remove(&s.uid);
                }
                continue;
            }
            if current.is_some_and(|c| s.rev < c.rev && s.updated < c.updated) { continue; }
            let mut want = Source {
                id: current.map_or(0, |c| c.id), uid: s.uid, kind: s.kind, title: s.title, author: s.author, extent: s.extent,
                cover: s.cover, updated: s.updated, rev: 0, note_count: 0,
            };
            if current.is_some_and(|c| Source { rev: 0, note_count: 0, ..c.clone() } == want) { continue; }
            want.id = self.save_source(&want)?;
            known.insert(want.uid.clone(), want);
        }

        // La ficha madre puede venir detrás de la hija: esas se atan al final.
        let mut orphans = Vec::new();
        for n in notes {
            let waits = n.parent.as_ref().filter(|p| !n.deleted && self.by_uid(p).is_none()).cloned();
            let uid = n.uid.clone();
            self.merge(n, &known)?;
            if let Some(p) = waits { orphans.push((uid, p)); }
        }
        for (uid, parent) in orphans {
            let (Some(id), Some(parent)) = (self.by_uid(&uid), self.by_uid(&parent)) else { continue };
            let note = self.repo().note(id)?;
            if note.parent.is_none() && id != parent { self.write(Note { parent: Some(parent), ..note })?; }
        }
        Ok(())
    }

    /// Mismas reglas que las fichas: gana lo último y, si los dos cambiaron el texto, se guardan los dos.
    pub fn push_drafts(&mut self, drafts: Vec<DraftChange>) -> Result<()> {
        for d in drafts {
            let current = self.repo().draft(&d.uid)?;
            match current {
                None if d.deleted => {}
                None => self.repo_mut().save_draft(&d)?,
                Some(c) if d.deleted => if d.rev >= c.rev { self.repo_mut().remove_draft(&c.uid)? },
                Some(c) => {
                    if (DraftChange { rev: c.rev, ..d.clone() }) == c { continue; }
                    let (stale, newer) = (d.rev < c.rev, d.updated >= c.updated);
                    if stale && (&c.text, &c.quote) != (&d.text, &d.quote) {
                        let loser = if newer { &c } else { &d };
                        self.repo_mut().save_draft(&DraftChange { uid: String::new(), ..loser.clone() })?;
                    }
                    if !stale || newer { self.repo_mut().save_draft(&d)?; }
                }
            }
        }
        Ok(())
    }

    fn merge(&mut self, n: NoteChange, sources: &HashMap<String, Source>) -> Result<()> {
        let current = self.by_uid(&n.uid).map(|id| self.repo().note(id)).transpose()?;
        if n.deleted {
            return match current { Some(c) if n.rev >= c.rev => self.remove(c.id), _ => Ok(()) };
        }
        let id: Id = current.as_ref().map_or(0, |c| c.id);
        let want = Note {
            id, uid: n.uid, address: current.as_ref().map_or(n.address, |c| c.address.clone()), title: n.title, body: n.body, quote: n.quote,
            source: n.source.and_then(|s| sources.get(&s)).map(|s| s.id), locator: n.locator,
            parent: n.parent.and_then(|p| self.by_uid(&p)).filter(|&p| p != id), created: n.created, updated: n.updated, rev: 0,
        };
        let Some(current) = current else { return self.write(want).map(|_| ()) };
        let text = |n: &Note| (n.title.clone(), n.body.clone(), n.quote.clone());
        let same_text = text(&current) == text(&want);
        if same_text && (current.source, current.locator, current.parent) == (want.source, want.locator, want.parent) { return Ok(()); }
        if n.rev < current.rev && !same_text {
            let incoming_wins = want.updated >= current.updated;
            let loser = if incoming_wins { &current } else { &want };
            let copy = Note { id: 0, uid: String::new(), address: String::new(), title: format!("{} (otra versión)", loser.title), parent: None, ..loser.clone() };
            if incoming_wins { self.write(want)?; }
            self.write(copy)?;
            return Ok(());
        }
        if n.rev < current.rev && want.updated < current.updated { return Ok(()); }
        self.write(want).map(|_| ())
    }
}
