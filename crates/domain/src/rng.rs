//! Explicit, versioned RNG streams.
//!
//! Each stream is ChaCha8 seeded from the campaign seed with its own stream
//! number. The state persisted in snapshots is `(algorithm, version, seed,
//! stream, word_pos)`, which is enough to resume the exact sequence. Range
//! sampling is implemented here (rejection sampling) instead of relying on a
//! general-purpose crate whose algorithms could change between releases.

use rand_chacha::ChaCha8Rng;
use rand_chacha::rand_core::{Rng, SeedableRng};
use serde::{Deserialize, Serialize};

use crate::error::DomainError;

pub const RNG_ALGORITHM: &str = "chacha8";
pub const RNG_VERSION: u32 = 1;

/// Named RNG stream. Adding a stream never perturbs existing ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamKind {
    /// Campaign genesis and floor construction.
    MapGen,
    /// Attack and damage rolls, enemy behaviour.
    Combat,
    /// Negotiation checks in dialogue.
    Talk,
    /// Loot boxes.
    Loot,
}

impl StreamKind {
    const fn number(self) -> u64 {
        match self {
            Self::MapGen => 1,
            Self::Combat => 2,
            Self::Talk => 3,
            Self::Loot => 4,
        }
    }
}

/// Serializable RNG state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RngState {
    pub algorithm: String,
    pub version: u32,
    pub seed: u64,
    pub stream: StreamKind,
    /// Position in 32-bit words. Stored as a string because the underlying
    /// counter is 68 bits wide.
    pub word_pos: String,
}

/// A deterministic random stream.
#[derive(Debug, Clone)]
pub struct RngStream {
    seed: u64,
    kind: StreamKind,
    rng: ChaCha8Rng,
}

impl RngStream {
    pub fn new(seed: u64, kind: StreamKind) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed);
        rng.set_stream(kind.number());
        Self { seed, kind, rng }
    }

    pub fn state(&self) -> RngState {
        RngState {
            algorithm: RNG_ALGORITHM.to_owned(),
            version: RNG_VERSION,
            seed: self.seed,
            stream: self.kind,
            word_pos: self.rng.get_word_pos().to_string(),
        }
    }

    pub fn from_state(state: &RngState) -> Result<Self, DomainError> {
        if state.algorithm != RNG_ALGORITHM || state.version != RNG_VERSION {
            return Err(DomainError::Corrupt(format!(
                "unsupported rng {} v{}",
                state.algorithm, state.version
            )));
        }
        let pos: u128 = state
            .word_pos
            .parse()
            .map_err(|_| DomainError::Corrupt("rng word position".into()))?;
        let mut stream = Self::new(state.seed, state.stream);
        stream.rng.set_word_pos(pos);
        Ok(stream)
    }

    /// Uniform integer in `0..bound`. `bound` must be non-zero.
    pub fn below(&mut self, bound: u32) -> u32 {
        debug_assert!(bound > 0);
        let bound = bound.max(1);
        // Rejection sampling: discard the biased tail.
        let zone = u32::MAX - (u32::MAX % bound);
        loop {
            let v = self.rng.next_u32();
            if v < zone {
                return v % bound;
            }
        }
    }

    /// Roll one die with `sides` faces: `1..=sides`.
    pub fn die(&mut self, sides: u8) -> u8 {
        let sides = sides.max(1);
        // below(sides) < sides <= 255, so the result fits.
        u8::try_from(self.below(u32::from(sides))).unwrap_or(0) + 1
    }
}

impl PartialEq for RngStream {
    fn eq(&self, other: &Self) -> bool {
        self.state() == other.state()
    }
}

impl Serialize for RngStream {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.state().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RngStream {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let state = RngState::deserialize(deserializer)?;
        Self::from_state(&state).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trip_resumes_sequence() {
        let mut a = RngStream::new(7, StreamKind::Combat);
        for _ in 0..13 {
            a.below(20);
        }
        let mut b = RngStream::from_state(&a.state()).expect("valid state");
        let xs: Vec<u32> = (0..50).map(|_| a.below(1000)).collect();
        let ys: Vec<u32> = (0..50).map(|_| b.below(1000)).collect();
        assert_eq!(xs, ys);
    }

    #[test]
    fn streams_are_independent() {
        let mut a = RngStream::new(7, StreamKind::Combat);
        let mut b = RngStream::new(7, StreamKind::MapGen);
        let xs: Vec<u32> = (0..8).map(|_| a.below(u32::MAX)).collect();
        let ys: Vec<u32> = (0..8).map(|_| b.below(u32::MAX)).collect();
        assert_ne!(xs, ys);
    }

    #[test]
    fn known_sequence_is_stable() {
        // Guards against silent algorithm changes that would break replays.
        let mut a = RngStream::new(404, StreamKind::Combat);
        let rolls: Vec<u8> = (0..10).map(|_| a.die(20)).collect();
        assert_eq!(rolls, [4, 16, 17, 14, 14, 7, 8, 2, 6, 2]);
    }

    #[test]
    fn rejects_unknown_algorithm() {
        let mut state = RngStream::new(1, StreamKind::MapGen).state();
        state.algorithm = "xorshift".into();
        assert!(RngStream::from_state(&state).is_err());
    }
}
