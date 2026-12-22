use dungeon404_domain::DomainError;
use thiserror::Error;

use crate::ports::StoreError;
use crate::replay::ReplayError;
use crate::upgrade::UpgradeError;

#[derive(Debug, Error)]
pub enum AppError {
    /// The domain refused a command; nothing was persisted.
    #[error(transparent)]
    Rejected(#[from] DomainError),
    #[error("storage: {0}")]
    Store(#[from] StoreError),
    #[error("replay: {0}")]
    Replay(#[from] ReplayError),
    /// The save belongs to another version and was left as it is.
    #[error(
        "this save was made by another version of the game and cannot be upgraded: {0}. \
         It was not changed. Start a new campaign with --new"
    )]
    Upgrade(#[from] UpgradeError),
    #[error("serialization: {0}")]
    Serialization(String),
}
