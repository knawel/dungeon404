//! Infrastructure adapters implementing application ports: the SQLite
//! journal, development narrative providers, the asynchronous provider
//! worker, configuration and log redaction. The OpenAI adapter is slice 5.

pub mod config;
pub mod logging;
pub mod mock;
pub mod sqlite;
pub mod worker;

pub use config::{Config, ConfigError, ProviderKind};
pub use mock::{MockProvider, ScriptedProvider};
pub use sqlite::SqliteJournal;
pub use worker::{
    AsyncNarrativeProvider, BlockingProvider, Delivery, NarrativeWorker, WorkerConfig,
};
