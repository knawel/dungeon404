//! Provisional v2.0 generation contracts (docs/CHARACTERS.md,
//! docs/GENERATION.md, docs/WORLD_SIMULATION.md).
//!
//! These DTOs fix the *shape* of the planned requests so that M1/M2 work can
//! build on stable names. They are not yet parsed from model output,
//! validated or committed: [`NarrativePurpose::is_supported`] returns false
//! for their purposes and the validator rejects them.
//!
//! [`NarrativePurpose::is_supported`]: crate::NarrativePurpose::is_supported

use dungeon404_domain::Tier;
use dungeon404_domain::simulation::IntentAction;
use serde::{Deserialize, Serialize};

/// Campaign initialization: hidden campaign facts and gaps in authored anchors.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CampaignPreparation {
    pub hidden_facts: Vec<String>,
    pub central_characters: Vec<CharacterProposal>,
}

/// Engine-side limits sent with a floor preparation request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorPreparationRequest {
    pub floor_key: String,
    pub max_major_characters: u8,
    pub max_threads: u8,
    pub require_boss: bool,
}

/// A floor package. Committed atomically before the floor is revealed, or not at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorPackageProposal {
    pub theme: String,
    pub cast: Vec<CharacterProposal>,
    pub boss: Option<CharacterProposal>,
    pub secrets: Vec<String>,
    /// Each clue must reference a committed secret before the encounter.
    pub clues: Vec<ClueProposal>,
    /// Affordances the engine is asked to place on its seeded map.
    pub requested_affordances: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterProposal {
    #[serde(rename = "ref")]
    pub reference: String,
    pub archetype: String,
    pub tier: Tier,
    pub name: String,
    pub species: String,
    pub appearance: String,
    pub voice: String,
    pub traits: Vec<String>,
    pub public_motive: String,
    pub private_motive: String,
    pub faction: Option<String>,
    pub short_goal: String,
    pub long_goal: String,
    pub relationships: Vec<RelationshipEdge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationshipEdge {
    pub to: String,
    pub value: i8,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClueProposal {
    pub secret_ref: String,
    pub location: String,
    pub description: String,
}

/// Additive profile extension. Never rewrites committed identity or grants stats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PromotionProposal {
    pub character: String,
    pub new_tier: Tier,
    pub added_background: Vec<String>,
    pub short_goal: String,
    pub long_goal: String,
}

/// Bounded batch of NPC intentions; the engine schedules and resolves them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcIntentBatch {
    pub intents: Vec<ProposedIntention>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposedIntention {
    pub actor: String,
    pub action: IntentAction,
    pub priority: u8,
    pub rationale: String,
}
