//! Canonical domain events. Persisted in the journal with their schema version.

use serde::{Deserialize, Serialize};

use crate::character::Character;
use crate::command::TempRef;
use crate::geometry::Pos;
use crate::ids::{CharacterId, FactId, RequestId, Turn};
use crate::knowledge::{Belief, Fact, Party, Thread};

/// Bump when an event's serialized shape changes; old journals then need a migration.
pub const EVENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum DomainEvent {
    PlayerMoved {
        from: Pos,
        to: Pos,
    },
    PlayerWaited,
    DoorOpened {
        at: Pos,
    },
    HazardTriggered {
        at: Pos,
        damage: u16,
    },
    CharacterMoved {
        id: CharacterId,
        from: Pos,
        to: Pos,
    },
    AttackResolved {
        attacker: Party,
        target: Party,
        roll: u8,
        hit: bool,
        damage: u16,
    },
    CharacterDied {
        id: CharacterId,
    },
    PlayerDefeated,
    ConversationStarted {
        with: CharacterId,
    },
    TurnAdvanced {
        turn: Turn,
    },
    CharacterIntroduced {
        temp: TempRef,
        character: Box<Character>,
    },
    FactCommitted {
        fact: Fact,
    },
    FactRevealedToPlayer {
        fact: FactId,
    },
    BeliefRecorded {
        belief: Belief,
    },
    RelationshipChanged {
        from: Party,
        to: Party,
        delta: i8,
        value: i8,
    },
    ThreadOpened {
        thread: Thread,
    },
    DialogueSpoken {
        speaker: CharacterId,
        line: String,
    },
    NarrativePresented {
        request: RequestId,
        text: String,
    },
}

impl DomainEvent {
    /// Stable type name for the journal's `type` column.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::PlayerMoved { .. } => "player_moved",
            Self::PlayerWaited => "player_waited",
            Self::DoorOpened { .. } => "door_opened",
            Self::HazardTriggered { .. } => "hazard_triggered",
            Self::CharacterMoved { .. } => "character_moved",
            Self::AttackResolved { .. } => "attack_resolved",
            Self::CharacterDied { .. } => "character_died",
            Self::PlayerDefeated => "player_defeated",
            Self::ConversationStarted { .. } => "conversation_started",
            Self::TurnAdvanced { .. } => "turn_advanced",
            Self::CharacterIntroduced { .. } => "character_introduced",
            Self::FactCommitted { .. } => "fact_committed",
            Self::FactRevealedToPlayer { .. } => "fact_revealed_to_player",
            Self::BeliefRecorded { .. } => "belief_recorded",
            Self::RelationshipChanged { .. } => "relationship_changed",
            Self::ThreadOpened { .. } => "thread_opened",
            Self::DialogueSpoken { .. } => "dialogue_spoken",
            Self::NarrativePresented { .. } => "narrative_presented",
        }
    }
}
