//! Quest primitives. The narrative layer chooses giver, target and stakes;
//! the engine places items, checks solvability and decides rewards.

use serde::{Deserialize, Serialize};

use crate::ids::{CharacterId, FactId, ItemId, LocationId, QuestId};
use crate::knowledge::Provenance;

/// What a quest asks of the player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "primitive")]
pub enum QuestPrimitive {
    /// Bring `item` (placed by the engine in `location`) to the giver.
    Retrieve { item: ItemId, location: LocationId },
    /// Talk `with` round: a successful check in their dialogue completes
    /// the quest.
    Negotiate { with: CharacterId },
    /// Learn `fact` (from a clue or in conversation), then tell the giver.
    Investigate { fact: FactId },
}

/// Reward size requested by the narrative layer; the engine maps it to XP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewardTier {
    Minor,
    Standard,
    Major,
}

impl RewardTier {
    pub const fn xp(self) -> u32 {
        match self {
            Self::Minor => 10,
            Self::Standard => 25,
            Self::Major => 50,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestStatus {
    /// Placed and waiting for its giver to hand it out in conversation.
    Available,
    Active,
    Completed,
    Failed,
    /// Its floor ended before it was finished.
    Expired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quest {
    pub id: QuestId,
    /// Content key of an authored quest.
    #[serde(default)]
    pub key: Option<String>,
    pub giver: CharacterId,
    pub primitive: QuestPrimitive,
    pub reward: RewardTier,
    pub status: QuestStatus,
    pub provenance: Provenance,
}
