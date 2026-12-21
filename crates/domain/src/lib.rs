//! Dungeon404 deterministic domain.
//!
//! This crate is the sole authority over mechanical state, rules, RNG and
//! committed canonical events. It is synchronous and has no database, UI or
//! network dependencies.
//!
//! State changes happen only through [`World::execute`], which validates a
//! typed [`Command`] and either commits all resulting [`DomainEvent`]s and a
//! new [`WorldRevision`] or leaves the world untouched.

pub mod character;
pub mod command;
pub mod content;
pub mod dialogue;
pub mod error;
pub mod event;
pub mod geometry;
pub mod hash;
pub mod ids;
pub mod item;
pub mod knowledge;
pub mod map;
pub mod mapgen;
pub mod quest;
pub mod rng;
pub mod simulation;
pub mod world;

pub use character::{
    ActionPolicy, Character, Identity, LifecycleStatus, Mechanics, Psychology, Tier,
};
pub use command::{
    CharRef, Command, FactRef, LocationRef, NarrativeBatch, NarrativeCommand, PartyRef,
    PlayerCommand, TempRef,
};
pub use dialogue::{Conversation, DialogueOption};
pub use error::DomainError;
pub use event::{DomainEvent, EVENT_SCHEMA_VERSION};
pub use geometry::{Direction, Pos};
pub use hash::StateHash;
pub use ids::{
    ArchetypeId, CharacterId, FactId, FactionId, ItemId, LocationId, QuestId, RequestId, ThreadId,
    Turn, WorldRevision,
};
pub use item::{Inscription, Item, ItemKind, ItemLocation};
pub use knowledge::{Belief, Fact, Party, Provenance, Relationship, Thread, Visibility};
pub use quest::{Quest, QuestPrimitive, QuestStatus, RewardTier};
pub use world::{Committed, Faction, Player, World};

/// Version of the rules implemented by this crate. Recorded in every campaign;
/// a replay with a different ruleset version must be treated as a migration.
pub const RULESET_VERSION: u32 = 1;
