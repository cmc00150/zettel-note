/// Identificador de una ficha o de una fuente (rowid en la base de datos).
pub type Id = u32;

macro_rules! kinds {
    ($($variant:ident = $n:literal, $name:literal;)*) => {
        /// Tipo de fuente. El número es estable: se guarda en disco y viaja en
        /// los mapas binarios, así que solo se pueden añadir valores nuevos.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum SourceKind { $($variant = $n),* }

        impl SourceKind {
            pub const ALL: &'static [SourceKind] = &[$(SourceKind::$variant),*];
            pub fn as_str(self) -> &'static str { match self { $(Self::$variant => $name),* } }
            pub fn parse(s: &str) -> Option<Self> { match s { $($name => Some(Self::$variant),)* _ => None } }
        }
    };
}

kinds! {
    Book = 0, "book";
    Article = 1, "article";
    Podcast = 2, "podcast";
    Video = 3, "video";
    Document = 4, "document";
}

impl SourceKind {
    /// Los medios con duración se localizan en segundos; el resto, en páginas.
    pub fn is_timed(self) -> bool {
        matches!(self, Self::Podcast | Self::Video)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: Id,
    /// Identidad entre dispositivos; `id` solo vale en esta base.
    pub uid: String,
    pub kind: SourceKind,
    pub title: String,
    pub author: String,
    /// Páginas o segundos totales; 0 si no se conoce.
    pub extent: u32,
    /// Imagen de portada (id de un blob); vacío si no tiene.
    pub cover: String,
    pub updated: i64,
    pub rev: i64,
    pub note_count: u32,
}

#[derive(Clone, Debug)]
pub struct SourceDraft {
    pub kind: SourceKind,
    pub title: String,
    pub author: String,
    pub extent: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub id: Id,
    pub uid: String,
    /// Dirección estilo Luhmann: `21`, `21a`, `21a3`…
    pub address: String,
    pub title: String,
    /// La idea, con enlaces `[[Título]]`.
    pub body: String,
    /// Cita textual de la fuente; vacía si no hay.
    pub quote: String,
    pub source: Option<Id>,
    /// Página o segundo dentro de la fuente.
    pub locator: Option<u32>,
    /// Ficha de la que esta es continuación.
    pub parent: Option<Id>,
    /// Milisegundos desde 1970.
    pub created: i64,
    pub updated: i64,
    /// Número de cambio en esta base: crece con cada escritura y ordena la sincronización.
    pub rev: i64,
}

#[derive(Clone, Debug, Default)]
pub struct NoteDraft {
    pub title: String,
    pub body: String,
    pub quote: String,
    pub source: Option<Id>,
    pub locator: Option<u32>,
    /// Ficha de la que esta es continuación; decide la dirección.
    pub parent: Option<Id>,
}

/// Qué tramo del fichero se quiere ver, de lo más reciente a lo más antiguo.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    pub source: Option<Id>,
    pub kind: Option<SourceKind>,
    pub offset: usize,
    pub limit: usize,
}

/// Lo mínimo para listar una ficha sin cargar su texto completo.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRef {
    pub id: Id,
    pub address: String,
    pub title: String,
    pub kind: Option<SourceKind>,
}

/// Una sugerencia siempre explica por qué aparece.
#[derive(Clone, Debug)]
pub struct Suggestion {
    pub id: Id,
    pub score: f32,
    pub shared_terms: Vec<String>,
    pub shared_neighbours: u32,
}
