//! Typed identifiers. The engine allocates numeric IDs; content uses stable keys.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;

macro_rules! numeric_id {
    ($(#[$doc:meta])* $name:ident, $prefix:literal) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(u32);

        impl $name {
            /// Textual prefix used in references such as `c3`.
            pub const PREFIX: &'static str = $prefix;

            pub const fn new(raw: u32) -> Self {
                Self(raw)
            }

            pub const fn get(self) -> u32 {
                self.0
            }

            /// Parse the `<prefix><number>` form produced by `Display`.
            pub fn parse_ref(text: &str) -> Option<Self> {
                let digits = text.strip_prefix($prefix)?;
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                digits.parse().ok().map(Self)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}{}", $prefix, self.0)
            }
        }
    };
}

numeric_id!(
    /// Any persistent character, from central figure to generic enemy.
    CharacterId,
    "c"
);
numeric_id!(
    /// Faction allocated at campaign genesis from authored content.
    FactionId,
    "f"
);
numeric_id!(
    /// Canonical world fact (may be hidden).
    FactId,
    "k"
);
numeric_id!(
    /// A belief held by a character; may be false.
    BeliefId,
    "b"
);
numeric_id!(
    /// Open narrative thread.
    ThreadId,
    "t"
);
numeric_id!(
    /// Named map region.
    LocationId,
    "l"
);
numeric_id!(
    /// Scheduled NPC intention (contract only in M0).
    IntentId,
    "i"
);
numeric_id!(
    /// A physical item instance.
    ItemId,
    "o"
);
numeric_id!(
    /// A quest instance.
    QuestId,
    "q"
);

/// Stable key of an authored archetype (e.g. `clerk`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ArchetypeId(String);

impl ArchetypeId {
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ArchetypeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Idempotency key of a narrative request.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RequestId(String);

impl RequestId {
    pub const MAX_LEN: usize = 64;

    pub fn parse(text: &str) -> Result<Self, DomainError> {
        let valid = !text.is_empty()
            && text.len() <= Self::MAX_LEN
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(text.to_owned()))
        } else {
            Err(DomainError::InvalidRequestId(
                text.chars().take(80).collect(),
            ))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RequestId {
    type Error = DomainError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<RequestId> for String {
    fn from(value: RequestId) -> Self {
        value.0
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Monotonic revision of committed world state. Each accepted command
/// (player command or whole narrative batch) advances it by exactly one.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct WorldRevision(u64);

impl WorldRevision {
    pub const GENESIS: Self = Self(0);

    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Result<Self, DomainError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(DomainError::Overflow("revision"))
    }
}

impl fmt::Display for WorldRevision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "r{}", self.0)
    }
}

/// Mechanical clock. Advances only on accepted player commands that take time.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Turn(u64);

impl Turn {
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn get(self) -> u64 {
        self.0
    }

    pub fn next(self) -> Result<Self, DomainError> {
        self.0
            .checked_add(1)
            .map(Self)
            .ok_or(DomainError::Overflow("turn"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn id_refs_round_trip() {
        let id = CharacterId::new(42);
        assert_eq!(id.to_string(), "c42");
        assert_eq!(CharacterId::parse_ref("c42"), Some(id));
        assert_eq!(CharacterId::parse_ref("c"), None);
        assert_eq!(CharacterId::parse_ref("k42"), None);
        assert_eq!(CharacterId::parse_ref("c4x"), None);
        assert_eq!(CharacterId::parse_ref("c99999999999"), None);
    }

    #[test]
    fn request_ids_are_restricted() {
        assert!(RequestId::parse("r1-opening_2").is_ok());
        assert!(RequestId::parse("").is_err());
        assert!(RequestId::parse("bad id").is_err());
        assert!(RequestId::parse("\u{1b}[2J").is_err());
        assert!(RequestId::parse(&"x".repeat(65)).is_err());
    }
}
