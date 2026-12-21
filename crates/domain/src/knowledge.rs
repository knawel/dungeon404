//! World truth, character beliefs and player knowledge are stored separately.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::ids::{CharacterId, FactId, RequestId, WorldRevision};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "id")]
pub enum Party {
    Player,
    Character(CharacterId),
}

/// Where a canonical record came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    /// Revision at which the record was committed.
    pub revision: WorldRevision,
    pub request: Option<RequestId>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Canonical but not known to the player.
    Hidden,
    Public,
}

/// A canonical world fact. True from commit, even before revelation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fact {
    pub id: FactId,
    /// Content key of an authored secret.
    #[serde(default)]
    pub key: Option<String>,
    pub subject: Option<CharacterId>,
    pub statement: String,
    pub visibility: Visibility,
    pub known_by: BTreeSet<CharacterId>,
    pub provenance: Provenance,
}

/// Directional, possibly asymmetric relationship.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relationship {
    pub from: Party,
    pub to: Party,
    pub value: i8,
}

impl Relationship {
    pub const MIN: i8 = -10;
    pub const MAX: i8 = 10;
}
