//! Typed commands: the only way to change world state.

use serde::{Deserialize, Serialize};

use crate::content::KnobSet;
use crate::geometry::Direction;
use crate::ids::{CharacterId, ItemId, RequestId, WorldRevision};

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
    /// Pick the contestant's class (`classes.toml`). Only before the first
    /// move of the campaign; takes no game time.
    ChooseClass {
        class: String,
    },
    /// Use the class skill: on an adjacent hostile `target`, or on oneself
    /// (`None`), as the skill says.
    UseSkill {
        target: Option<CharacterId>,
    },
    /// Wear a carried piece of gear, taking off whatever is in its slot.
    Equip {
        item: ItemId,
    },
    /// Take off a worn piece of gear; it stays in the inventory.
    Unequip {
        item: ItemId,
    },
    /// Hand an item to an adjacent, non-hostile character.
    Give {
        item: ItemId,
        to: CharacterId,
    },
    /// Leave the floor through the exit (requires the exit condition).
    Descend,
    /// Take the `option`-th available choice of the current conversation
    /// (see `World::dialogue_options`). Takes no game time.
    Choose {
        option: u8,
    },
    /// End the current conversation. Takes no game time.
    Leave,
    /// Buy the `offer`-th item of the sponsor shop. Only in the
    /// intermission, before the floor's first turn; takes no game time.
    Buy {
        offer: u8,
    },
    /// Open the intermission's loot box. Takes no game time.
    OpenLootBox,
}

/// Typed effects of an accepted narrative proposal.
///
/// Empty since M2 retired the v2.0 per-dialogue intents (ADR 0005): play no
/// longer calls a model. M3 adds the floor adjustment here, the only model
/// output that may change state. An empty batch still commits its
/// presentation text and request ID, so the stale, duplicate and
/// sanitisation rules below stay in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NarrativeCommand {}

/// All effects of one accepted narrative proposal. Commits atomically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NarrativeBatch {
    pub request_id: RequestId,
    pub base_revision: WorldRevision,
    /// Exact accepted presentation text, stored for replay.
    pub presentation: String,
    pub commands: Vec<NarrativeCommand>,
}

/// Who decided the knob values of a floor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum AdjustmentSource {
    /// No adjuster ran: every knob at its authored default.
    Defaults,
    /// The deterministic fallback adjuster (no model involved).
    Fallback,
    /// An accepted model proposal.
    Model { request: RequestId },
}

/// Enter the next floor, built with these knob values. Valid only between
/// floors (after `Descend`). The values are recorded, so replay rebuilds
/// the floor without asking anyone again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorEntry {
    /// Content key of the floor being entered (must be the next one).
    pub floor: String,
    pub knobs: KnobSet,
    pub source: AdjustmentSource,
    /// A short recap of the floor just finished, written by the model
    /// with its adjustment (never by the fallback).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recap: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "origin", content = "command")]
pub enum Command {
    Player(PlayerCommand),
    Narrative(NarrativeBatch),
    EnterFloor(FloorEntry),
    /// After a defeat: start the current floor again, as it was entered.
    RestartFloor,
}
