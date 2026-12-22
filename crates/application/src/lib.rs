//! Application coordinator: drives the transaction protocol of
//! docs/ARCHITECTURE.md between the deterministic domain, the narrative
//! validator, the journal store and the narrative provider.
//!
//! Infrastructure implements the [`ports`]; the CLI wires them together.

pub mod autopilot;
pub mod error;
pub mod journal;
pub mod ports;
pub mod presentation;
pub mod replay;
pub mod session;
pub mod upgrade;

pub use error::AppError;
pub use journal::{
    AcceptedProposal, CampaignId, CampaignRecord, Commit, JournalEntry, RequestRecord,
    RequestStatus, Snapshot, Upgrade, Version,
};
pub use ports::{JournalStore, NarrativeProvider, StoreError};
pub use replay::{ReplayError, ReplayReport};
pub use session::{
    Adjuster, Beat, BeatPolicy, FloorTransition, GameSession, NarrativeOutcome, PlayerOutcome,
    SNAPSHOT_INTERVAL,
};
