//! Lume local persistence: SQLite runtime, schema migrations and repositories.
//!
//! The database is `lume.db` in the data folder. `migrations` holds the schema, one SQL file per version.

mod clock;
mod codec;
pub mod diagnostics;
pub mod file_log;
pub mod health_store;
pub mod index_store;
pub mod migrations;
pub mod observer;
pub mod persistence;
pub mod recovery;
pub mod repositories;
pub mod runtime;
pub mod schema;
mod statistics;
pub mod store;
pub mod transaction;
pub mod validation_store;

pub use runtime::{Database, OpenOptions};
pub use statistics::StatisticsOutcome;

/// Persistence error. `Message` carries the user-facing text the application shows.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Message(String),
}

impl From<lume_core::validation::ContractError> for Error {
    fn from(error: lume_core::validation::ContractError) -> Self {
        Self::Message(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
