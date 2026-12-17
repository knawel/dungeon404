use dungeon404_domain::DomainError;
use thiserror::Error;

use crate::ports::StoreError;
use crate::replay::ReplayError;

#[derive(Debug, Error)]
pub enum AppError {
    /// The domain refused a command; nothing was persisted.
    #[error(transparent)]
    Rejected(#[from] DomainError),
    #[error("storage: {0}")]
    Store(#[from] StoreError),
    #[error("replay: {0}")]
    Replay(#[from] ReplayError),
    #[error("serialization: {0}")]
    Serialization(String),
}
