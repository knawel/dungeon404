//! Items: authored templates, engine-owned instances.

use serde::{Deserialize, Serialize};

use crate::geometry::Pos;
use crate::ids::{CharacterId, FactId, ItemId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    /// Opens something; the floor pass satisfies the exit condition.
    Key,
    /// Paperwork worth retrieving.
    Document,
    /// Restores hit points when used; consumed.
    Consumable { heal: u16 },
    /// Flavour only.
    Curio,
    /// Carries a written clue; using it reads the clue.
    Note,
    /// Worn in the weapon slot: replaces the base damage die and adds to
    /// the attack bonus.
    Weapon {
        die: u8,
        #[serde(default)]
        attack: u8,
    },
    /// Worn in the armor slot: adds to armor.
    Armor { armor: u8 },
    /// Worn in the trinket slot: a small bonus.
    Trinket {
        #[serde(default)]
        attack: u8,
        #[serde(default)]
        armor: u8,
    },
}

/// Where a piece of gear is worn. One item per slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    Weapon,
    Armor,
    Trinket,
}

impl ItemKind {
    /// The slot this kind is worn in, if it is gear.
    pub fn slot(self) -> Option<Slot> {
        match self {
            Self::Weapon { .. } => Some(Slot::Weapon),
            Self::Armor { .. } => Some(Slot::Armor),
            Self::Trinket { .. } => Some(Slot::Trinket),
            _ => None,
        }
    }
}

/// Authored item template, loaded from `content/mechanics/items.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemTemplate {
    pub key: String,
    pub name: String,
    pub kind: ItemKind,
    /// May be the target of a retrieve quest.
    pub quest_target: bool,
    /// Worth in reward-budget points; 0 for things never sold or won.
    pub value: u32,
    pub glyph: char,
}

/// Where an item instance is. Exactly one place at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum ItemLocation {
    Floor { at: Pos },
    Player,
    Character { id: CharacterId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    /// Key of an authored [`ItemTemplate`].
    pub template: String,
    pub location: ItemLocation,
    /// Committed clue text on a note, linked to the secret it reveals.
    pub inscription: Option<Inscription>,
    /// Worn by the player (only while carried).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub equipped: bool,
}

/// Clue text. Reading it reveals `fact` to the player.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Inscription {
    pub fact: FactId,
    pub text: String,
}
