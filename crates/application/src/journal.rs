//! Records persisted by a [`JournalStore`](crate::JournalStore).

use std::fmt;

use dungeon404_domain::{
    Command, DomainError, DomainEvent, RequestId, StateHash, World, WorldRevision,
};
use dungeon404_narrative::Usage;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CampaignId(pub i64);

impl fmt::Display for CampaignId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CampaignRecord {
    pub id: CampaignId,
    pub seed: u64,
    pub ruleset_version: u32,
    pub content_version: String,
    pub genesis_hash: StateHash,
}

/// One accepted command and everything it caused. Replay re-executes
/// `command` and requires identical `events` and `state_hash`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub revision: WorldRevision,
    pub command: Command,
    pub events: Vec<DomainEvent>,
    pub state_hash: StateHash,
}

/// Exact accepted model output and its provenance, kept for audit and replay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptedProposal {
    pub request_id: RequestId,
    pub purpose: String,
    pub model: String,
    pub prompt_version: String,
    pub schema_version: u32,
    pub raw_output: String,
    pub usage: Usage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision: WorldRevision,
    pub state_json: String,
    pub state_hash: StateHash,
}

impl Snapshot {
    /// The state of `world`, hashed over exactly the stored bytes.
    pub fn of(world: &World) -> Result<Self, DomainError> {
        let state_json =
            serde_json::to_string(world).map_err(|e| DomainError::Corrupt(e.to_string()))?;
        Ok(Self {
            revision: world.revision(),
            state_hash: StateHash::of_bytes(state_json.as_bytes()),
            state_json,
        })
    }
}

/// The rules and content a state was written by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub ruleset: u32,
    pub content: String,
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ruleset {}/content {}", self.ruleset, self.content)
    }
}

/// A save carried over to another version. Its state replaces genesis as
/// the point replay starts from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upgrade {
    pub from: Version,
    pub to: Version,
    pub state: Snapshot,
}

/// Everything written by one atomic commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub entry: JournalEntry,
    pub accepted: Option<AcceptedProposal>,
    pub snapshot: Option<Snapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestStatus {
    Pending,
    Accepted,
    Rejected,
    Stale,
    Failed,
}

impl RequestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Rejected => "rejected",
            Self::Stale => "stale",
            Self::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => Self::Pending,
            "accepted" => Self::Accepted,
            "rejected" => Self::Rejected,
            "stale" => Self::Stale,
            "failed" => Self::Failed,
            _ => return None,
        })
    }
}

/// Audit row for every narrative request. Content is not stored here; raw
/// rejected output is off by default (docs/ARCHITECTURE.md, Persistence).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestRecord {
    pub request_id: RequestId,
    pub base_revision: WorldRevision,
    pub purpose: String,
    pub status: RequestStatus,
    pub model: Option<String>,
    pub prompt_version: String,
    pub schema_version: u32,
    pub usage: Option<Usage>,
    /// Short, sanitized error class or rejection summary.
    pub detail: Option<String>,
}
