use dungeon404_domain::CharacterId;
use serde::{Deserialize, Serialize};

/// Why a narrative request is made. Determines the logical role, the context
/// filter and which intents a proposal may contain.
///
/// Since ADR 0005 the floor, its cast and its quests are authored; the
/// remaining purpose is model dialogue, which M2 slice 3 replaces with
/// authored dialogue trees. M3 adds the floor-transition adjustment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NarrativePurpose {
    /// A conversation with one character, answered in that character's voice.
    Dialogue { speaker: CharacterId },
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
        }
    }

    /// Short stable label for persistence and request IDs.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Dialogue { .. } => "dialogue",
        }
    }

    /// Whether validation and commit are implemented in this milestone.
    pub fn is_supported(&self) -> bool {
        match self {
            Self::Dialogue { .. } => true,
        }
    }
}
