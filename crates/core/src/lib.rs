//! Núcleo de Zettel Note.
//!
//! No sabe nada de HTTP, SQLite ni pantallas: define el modelo, las reglas del
//! fichero y los puertos ([`ports`]) que implementan los adaptadores.

pub mod address;
pub mod graph;
pub mod layout;
pub mod markup;
pub mod model;
pub mod ports;
pub mod semantic;
pub mod service;
pub mod similar;
pub mod snapshot;
pub mod sync;

pub use model::*;
pub use ports::{Error, Repository, Result};
pub use service::Zettel;
