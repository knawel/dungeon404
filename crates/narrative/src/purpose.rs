use dungeon404_domain::CharacterId;
use serde::{Deserialize, Serialize};

/// Why a narrative request is made. Determines the logical role, the context
/// filter and which intents a proposal may contain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NarrativePurpose {
    /// Scene setup on arrival; may introduce an on-demand minor NPC.
    Opening,
    /// A conversation with one character, answered in that character's voice.
    Dialogue { speaker: CharacterId },
    /// Reserved (M1): campaign secrets and central anchors.
    CampaignPreparation,
    /// Atomic floor package (theme, cast, secrets, clue, quest) before entry.
    FloorPreparation,
    /// Reserved (M2): additive profile extension of a recurring character.
    CharacterPromotion { character: CharacterId },
    /// Reserved (M2): bounded NPC intention batch.
    NpcIntentBatch,
}

/// Logical prompt role (not an autonomous agent). Used for model routing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NarrativeRole {
    /// Director and game master, combined for MVP.
    Director,
    /// Character voice and administrator announcements, combined for MVP.
    Actor,
    /// Summaries and continuity flags; never writes canon.
    Editor,
}

impl NarrativePurpose {
    pub fn role(&self) -> NarrativeRole {
        match self {
            Self::Dialogue { .. } => NarrativeRole::Actor,
            Self::Opening
            | Self::CampaignPreparation
            | Self::FloorPreparation
            | Self::CharacterPromotion { .. }
            | Self::NpcIntentBatch => NarrativeRole::Director,
        }
    }

    /// Short stable label for persistence and request IDs.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Opening => "opening",
            Self::Dialogue { .. } => "dialogue",
            Self::CampaignPreparation => "campaign_prep",
            Self::FloorPreparation => "floor_prep",
            Self::CharacterPromotion { .. } => "promotion",
            Self::NpcIntentBatch => "npc_intents",
        }
    }

    /// Whether validation and commit are implemented in this milestone.
    pub fn is_supported(&self) -> bool {
        matches!(
            self,
            Self::Opening | Self::Dialogue { .. } | Self::FloorPreparation
        )
    }
}
