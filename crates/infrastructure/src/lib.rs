//! Infrastructure adapters implementing application ports: the SQLite
//! journal and development narrative providers. The OpenAI adapter is M1.

pub mod mock;
pub mod sqlite;

pub use mock::{MockProvider, ScriptedProvider};
pub use sqlite::SqliteJournal;
