//! Canonical domain events. Persisted in the journal with their schema version.

use serde::{Deserialize, Serialize};

use crate::character::Character;
use crate::command::TempRef;
use crate::geometry::Pos;
use crate::ids::{CharacterId, FactId, ItemId, LocationId, QuestId, RequestId, Turn};
use crate::item::Item;
use crate::knowledge::{Belief, Fact, Party, Thread};
use crate::map::Affordance;
use crate::quest::Quest;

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
    ItemPickedUp {
        item: ItemId,
        at: Pos,
    },
    ItemDropped {
        item: ItemId,
        at: Pos,
    },
    ItemUsed {
        item: ItemId,
        healed: u16,
    },
    ItemGiven {
        item: ItemId,
        to: CharacterId,
    },
    XpGained {
        amount: u32,
        total: u32,
    },
    QuestOffered {
        quest: Quest,
        item: Item,
    },
    QuestCompleted {
        quest: QuestId,
    },
    FloorCompleted,
    /// A floor package was accepted; the floor may now be entered.
    FloorPrepared {
        theme: String,
    },
    LocationRepurposed {
        location: LocationId,
        affordance: Affordance,
    },
    CluePlaced {
        item: Item,
    },
    ClueRead {
        item: ItemId,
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
            Self::ItemPickedUp { .. } => "item_picked_up",
            Self::ItemDropped { .. } => "item_dropped",
            Self::ItemUsed { .. } => "item_used",
            Self::ItemGiven { .. } => "item_given",
            Self::XpGained { .. } => "xp_gained",
            Self::QuestOffered { .. } => "quest_offered",
            Self::QuestCompleted { .. } => "quest_completed",
            Self::FloorCompleted => "floor_completed",
            Self::FloorPrepared { .. } => "floor_prepared",
            Self::LocationRepurposed { .. } => "location_repurposed",
            Self::CluePlaced { .. } => "clue_placed",
            Self::ClueRead { .. } => "clue_read",
        }
    }
}
