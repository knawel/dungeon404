//! Items: authored templates, engine-owned instances.

use serde::{Deserialize, Serialize};

use crate::geometry::Pos;
use crate::ids::{CharacterId, ItemId};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemTemplate {
    pub key: &'static str,
    pub name: &'static str,
    pub kind: ItemKind,
    /// May be the target of a retrieve quest.
    pub quest_target: bool,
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
}
