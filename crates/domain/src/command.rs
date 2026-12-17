//! Typed commands: the only way to change world state.

use serde::{Deserialize, Serialize};

use crate::character::CharacterSpec;
use crate::geometry::Direction;
use crate::ids::{CharacterId, FactId, ItemId, LocationId, RequestId, WorldRevision};
use crate::knowledge::Visibility;
use crate::map::Affordance;
use crate::quest::RewardTier;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum PlayerCommand {
    /// Move, open a door or attack a hostile occupant (bump).
    Move {
        dir: Direction,
    },
    Wait,
    /// Start a conversation with an adjacent, non-hostile character.
    Talk {
        target: CharacterId,
    },
    /// Pick up the first item lying on the player's cell.
    PickUp,
    Drop {
        item: ItemId,
    },
    /// Use a consumable from the inventory.
    Use {
        item: ItemId,
    },
    /// Hand an item to an adjacent, non-hostile character.
    Give {
        item: ItemId,
        to: CharacterId,
    },
    /// Leave the floor through the exit (requires the exit condition).
    Descend,
}

/// Temporary reference scoped to one narrative batch (e.g. `@clerk`).
/// The engine resolves it to a real ID when the batch commits.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TempRef(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharRef {
    Id(CharacterId),
    Temp(TempRef),
}

/// A location by ID or by key. Keys are resolved when the command executes,
/// so a room repurposed earlier in the same batch can be named.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocationRef {
    Id(LocationId),
    Key(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactRef {
    Id(FactId),
    Temp(TempRef),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartyRef {
    Player,
    Character(CharRef),
}

/// Finite narrative intent variants, already translated from a validated
/// proposal. No variant can set stats, rewards, positions or arbitrary state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum NarrativeCommand {
    /// Starts a floor package. Must be the first command of its batch; the
    /// whole batch is then checked against the floor package rules.
    PrepareFloor {
        theme: String,
    },
    /// Package only: turn a spare office into a requestable affordance.
    RequestAffordance {
        affordance: Affordance,
    },
    /// Package only: place a note whose text points to a hidden fact.
    PlaceClue {
        fact: FactRef,
        location: LocationRef,
        text: String,
    },
    IntroduceCharacter {
        temp: TempRef,
        spec: Box<CharacterSpec>,
    },
    CommitFact {
        temp: Option<TempRef>,
        subject: Option<CharRef>,
        statement: String,
        visibility: Visibility,
        known_by: Vec<CharRef>,
    },
    RevealFactToPlayer {
        fact: FactRef,
    },
    RecordBelief {
        holder: CharRef,
        statement: String,
    },
    AdjustRelationship {
        from: PartyRef,
        to: PartyRef,
        delta: i8,
    },
    OpenThread {
        temp: Option<TempRef>,
        stakes: String,
    },
    Dialogue {
        speaker: CharRef,
        line: String,
    },
    /// Offer a retrieve quest. The engine places a new instance of
    /// `item_template` in `location`, checks solvability and owns the reward.
    OfferQuest {
        temp: Option<TempRef>,
        giver: CharRef,
        item_template: String,
        location: LocationRef,
        reward: RewardTier,
    },
}

/// All effects of one accepted narrative proposal. Commits atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeBatch {
    pub request_id: RequestId,
    pub base_revision: WorldRevision,
    /// Exact accepted presentation text, stored for replay.
    pub presentation: String,
    pub commands: Vec<NarrativeCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "origin", content = "command")]
pub enum Command {
    Player(PlayerCommand),
    Narrative(NarrativeBatch),
}
