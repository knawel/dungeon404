//! Contracts for bounded NPC intentions (docs/WORLD_SIMULATION.md).
//!
//! M0 defines the typed shapes only. Scheduling, prerequisite checks and
//! resolution are implemented in M2; no command in M0 creates these records.

use serde::{Deserialize, Serialize};

use crate::ids::{CharacterId, FactionId, IntentId, LocationId, Turn, WorldRevision};
use crate::knowledge::Party;

/// Finite set of actions an NPC may intend. Unsupported actions are
/// unrepresentable rather than rejected at runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action")]
pub enum IntentAction {
    Idle,
    Travel { to: LocationId },
    Investigate { location: LocationId },
    Communicate { with: Party },
    Negotiate { with: Party },
    ChangeStance { faction: FactionId, delta: i8 },
}

/// An accepted intention awaiting execution. Execution rechecks every
/// prerequisite and may fail; a failure is recorded, never forced to succeed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledIntent {
    pub id: IntentId,
    pub actor: CharacterId,
    pub action: IntentAction,
    pub earliest_turn: Turn,
    pub expiry_turn: Turn,
    pub priority: u8,
    pub source_revision: WorldRevision,
}
