//! Timed status effects on the player and on characters (M4 slice 3).
//! Magnitudes are authored in `rules.toml` (`[statuses]`); durations come
//! from the skill that applies them.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusKind {
    /// Loses its turns.
    Stunned,
    /// Takes damage at the end of each turn.
    Bleeding,
    /// Armor up.
    Shielded,
    /// Attack up.
    Hyped,
    /// Armor down.
    Exposed,
}

impl StatusKind {
    pub const ALL: [Self; 5] = [
        Self::Stunned,
        Self::Bleeding,
        Self::Shielded,
        Self::Hyped,
        Self::Exposed,
    ];

    /// Something suffered rather than enjoyed.
    pub fn is_harmful(self) -> bool {
        matches!(self, Self::Stunned | Self::Bleeding | Self::Exposed)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stunned => "stunned",
            Self::Bleeding => "bleeding",
            Self::Shielded => "shielded",
            Self::Hyped => "hyped",
            Self::Exposed => "exposed",
        }
    }
}

/// Active statuses and the turns each has left (at least 1 while present).
pub type Statuses = BTreeMap<StatusKind, u8>;
