use std::fmt;

use serde::{Deserialize, Serialize};

/// Canonical state hash: 64-bit FNV-1a over the canonical JSON serialization.
///
/// Used to detect replay divergence, not as a security measure. All state
/// collections are ordered (`BTreeMap`/`Vec`), so serialization is canonical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct StateHash(u64);

impl StateHash {
    pub fn of_bytes(bytes: &[u8]) -> Self {
        const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
        const PRIME: u64 = 0x0000_0100_0000_01b3;
        let mut h = OFFSET;
        for b in bytes {
            h ^= u64::from(*b);
            h = h.wrapping_mul(PRIME);
        }
        Self(h)
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for StateHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

impl TryFrom<String> for StateHash {
    type Error = String;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        if value.len() != 16 {
            return Err(format!("invalid state hash {value:?}"));
        }
        u64::from_str_radix(&value, 16)
            .map(Self)
            .map_err(|e| e.to_string())
    }
}

impl From<StateHash> for String {
    fn from(value: StateHash) -> Self {
        value.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnv_reference_vectors() {
        assert_eq!(StateHash::of_bytes(b"").get(), 0xcbf2_9ce4_8422_2325);
        assert_eq!(StateHash::of_bytes(b"a").get(), 0xaf63_dc4c_8601_ec8c);
        let h = StateHash::of_bytes(b"dungeon");
        assert_eq!(StateHash::try_from(h.to_string()), Ok(h));
    }
}
