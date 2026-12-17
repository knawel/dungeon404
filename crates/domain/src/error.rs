use thiserror::Error;

use crate::ids::{CharacterId, FactId, RequestId, WorldRevision};

/// Why a command was refused. A refused command never changes state.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("the way is blocked")]
    Blocked,
    #[error("{0} is occupied by someone; talk to them instead")]
    Occupied(CharacterId),
    #[error("nobody to talk to there")]
    NoTarget,
    #[error("character {0} does not exist")]
    UnknownCharacter(CharacterId),
    #[error("fact {0} does not exist")]
    UnknownFact(FactId),
    #[error("character {0} is not alive")]
    NotAlive(CharacterId),
    #[error("character {0} is not adjacent")]
    NotAdjacent(CharacterId),
    #[error("character {0} is hostile")]
    Hostile(CharacterId),
    #[error("the player has been defeated")]
    PlayerDefeated,
    #[error("stale narrative batch: based on {base}, world is at {current}")]
    StaleRevision {
        base: WorldRevision,
        current: WorldRevision,
    },
    #[error("narrative request {0} was already committed")]
    DuplicateRequest(RequestId),
    #[error("invalid request id {0:?}")]
    InvalidRequestId(String),
    #[error("invalid narrative command: {0}")]
    InvalidNarrative(String),
    #[error("unresolved temporary reference {0}")]
    UnresolvedRef(String),
    #[error("arithmetic overflow in {0}")]
    Overflow(&'static str),
    #[error("corrupt state: {0}")]
    Corrupt(String),
}
