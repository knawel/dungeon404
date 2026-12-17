//! Infrastructure adapters implementing application ports: the SQLite
//! journal, the OpenAI Responses adapter with its budget ledger, development
//! narrative providers, the asynchronous provider worker, configuration and
//! log redaction.

pub mod budget;
pub mod config;
pub mod logging;
pub mod mock;
pub mod openai;
pub mod sqlite;
pub mod worker;

pub use budget::{BudgetLedger, Caps, Pricing, Spend};
pub use config::{Config, ConfigError, ProviderKind};
pub use mock::{MockProvider, ScriptedProvider};
pub use openai::{ApiKey, OpenAiProvider, OpenAiSettings};
pub use sqlite::SqliteJournal;
pub use worker::{
    AsyncNarrativeProvider, BlockingProvider, Delivery, NarrativeWorker, WorkerConfig,
};
