//! Character identity contract (minimal typed subset of docs/CHARACTERS.md).

use serde::{Deserialize, Serialize};

use crate::command::LocationRef;
use crate::geometry::Pos;
use crate::ids::{ArchetypeId, CharacterId, FactionId};

/// Narrative importance, not combat power.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    Central,
    Major,
    Minor,
    Generic,
}

/// Death is canonical; missing is not dead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleStatus {
    Alive,
    Dead,
    Missing,
}

/// Deterministic behaviour used by the engine on mechanical turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionPolicy {
    /// Does not act on mechanical turns.
    Passive,
    /// Approaches and attacks the player.
    HostileMelee,
}

/// Stable identity. Committed once; corrections need explicit canonical events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Identity {
    pub name: String,
    pub species: String,
    pub appearance: String,
    pub voice: String,
}

/// Stable psychology. Generic enemies have none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Psychology {
    /// 2–4 stable traits.
    pub traits: Vec<String>,
    pub public_motive: String,
    pub private_motive: String,
    /// Required for major characters (docs/CHARACTERS.md).
    #[serde(default)]
    pub short_goal: Option<String>,
    #[serde(default)]
    pub long_goal: Option<String>,
}

/// Engine-derived mechanics; never assigned by the narrative layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mechanics {
    pub hp: u16,
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
    pub policy: ActionPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub id: CharacterId,
    pub archetype: ArchetypeId,
    pub tier: Tier,
    pub status: LifecycleStatus,
    /// Incremented by explicit profile-extension events (promotion, M2).
    pub profile_revision: u32,
    pub identity: Identity,
    pub psychology: Option<Psychology>,
    pub mechanics: Mechanics,
    pub faction: Option<FactionId>,
    pub position: Pos,
    /// Meaningful interaction counter; one of the promotion triggers.
    pub interactions: u32,
}

impl Character {
    pub fn is_alive(&self) -> bool {
        self.status == LifecycleStatus::Alive
    }

    pub fn is_hostile(&self) -> bool {
        self.mechanics.policy == ActionPolicy::HostileMelee
    }
}

/// Narrative-proposed description of a new character. The engine chooses the
/// ID, position and mechanics from the archetype.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterSpec {
    pub archetype: ArchetypeId,
    pub tier: Tier,
    pub identity: Identity,
    pub psychology: Psychology,
    pub faction: Option<FactionId>,
    pub location: LocationRef,
}
