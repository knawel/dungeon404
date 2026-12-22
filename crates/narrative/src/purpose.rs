use serde::{Deserialize, Serialize};

/// Why a narrative request is made. Determines the logical role, the context
/// and which intents a proposal may contain.
///
/// Since ADR 0005 floors, cast, quests and dialogue are authored, so play
/// never calls a model. The one model call is the floor adjustment at a
/// floor transition: knob values and text slots for the next floor, chosen
/// from the report on the floor just finished.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NarrativePurpose {
    /// Knob values, text slots and a recap for `floor`, the next floor.
    FloorAdjustment { floor: String },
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
            Self::FloorAdjustment { .. } => NarrativeRole::Director,
        }
    }

    /// Short stable label for persistence and request IDs.
    pub fn label(&self) -> &'static str {
        match self {
            Self::FloorAdjustment { .. } => "floor_adjustment",
        }
    }

    /// Whether validation and commit are implemented in this milestone.
    pub fn is_supported(&self) -> bool {
        match self {
            Self::FloorAdjustment { .. } => true,
        }
    }
}
