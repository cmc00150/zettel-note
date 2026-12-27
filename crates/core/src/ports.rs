//! Lo que el núcleo necesita del mundo exterior.

use crate::{layout::Point, sync::{Changes, DraftChange}, Id, Note, NoteRef, Page, Source};

#[derive(Debug)]
pub enum Error {
    NotFound,
    /// Dato de entrada no válido; el texto se puede enseñar a la persona.
    Invalid(String),
    Storage(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound => f.write_str("no existe"),
            Self::Invalid(m) | Self::Storage(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

/// Persistencia. Las escrituras de una ficha y sus enlaces son atómicas.
pub trait Repository {
    fn sources(&self) -> Result<Vec<Source>>;
    /// Id 0 = nueva; `uid` vacío = que lo ponga el repositorio. Igual en `save`.
    fn save_source(&mut self, s: &Source) -> Result<Id>;
    fn remove_source(&mut self, id: Id) -> Result<()>;

    fn note(&self, id: Id) -> Result<Note>;
    /// En el orden pedido; omite las que no existen.
    fn note_refs(&self, ids: &[Id]) -> Result<Vec<NoteRef>>;
    /// Más recientes primero.
    fn recent(&self, page: Page) -> Result<Vec<Note>>;
    fn search(&self, query: &str, limit: usize) -> Result<Vec<Note>>;
    fn each_note(&self, f: &mut dyn FnMut(Note)) -> Result<()>;

    /// Guarda la ficha (id 0 = nueva), su destino de enlaces, y las fichas
    /// `touched` cuyo texto cambió por un renombrado. Devuelve el id.
    fn save(&mut self, note: &Note, links: &[Id], touched: &[Note]) -> Result<Id>;
    fn remove(&mut self, id: Id) -> Result<()>;
    fn links(&self) -> Result<Vec<(Id, Id)>>;
    fn add_link(&mut self, from: Id, to: Id) -> Result<()>;

    fn draft(&self, uid: &str) -> Result<Option<DraftChange>>;
    /// Crea o sustituye; `uid` vacío = uno nuevo.
    fn save_draft(&mut self, d: &DraftChange) -> Result<()>;
    fn remove_draft(&mut self, uid: &str) -> Result<()>;

    /// Lo escrito y borrado después de `since`, por orden de cambio.
    fn changes(&self, since: i64, limit: usize) -> Result<Changes>;

    fn positions(&self) -> Result<Vec<(Id, Point)>>;
    fn save_positions(&mut self, p: &[(Id, Point)]) -> Result<()>;
}
