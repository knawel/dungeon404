//! Canonical domain events. Persisted in the journal with their schema version.

use serde::{Deserialize, Serialize};

use crate::character::Character;
use crate::command::AdjustmentSource;
use crate::content::KnobSet;
use crate::dialogue::CheckOutcome;
use crate::geometry::Pos;
use crate::ids::{CharacterId, FactId, ItemId, QuestId, RequestId, Turn};
use crate::item::Item;
use crate::knowledge::{Fact, Party};
use crate::quest::Quest;
use crate::status::StatusKind;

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
        character: Box<Character>,
    },
    FactCommitted {
        fact: Fact,
    },
    FactRevealedToPlayer {
        fact: FactId,
    },
    RelationshipChanged {
        from: Party,
        to: Party,
        delta: i8,
        value: i8,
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
    ItemEquipped {
        item: ItemId,
    },
    ItemUnequipped {
        item: ItemId,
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
    CreditsGained {
        amount: u32,
        total: u32,
    },
    /// Earned on leaving a floor; its credits follow.
    AchievementEarned {
        achievement: String,
    },
    /// Bought from the sponsor shop, for `price` credits.
    ItemBought {
        offer: u8,
        item: Item,
        price: u32,
    },
    /// The loot box gave `item` (at the player's feet if their pockets were
    /// full), or credits, which follow. `roll` is a d100.
    LootBoxOpened {
        roll: u8,
        item: Option<Item>,
    },
    /// An authored quest placed on the floor, with its item for a retrieve
    /// quest.
    QuestOffered {
        quest: Quest,
        item: Option<Item>,
    },
    /// A negotiation check in dialogue: `roll` (d20) + `bonus` against
    /// `difficulty`.
    CheckRolled {
        with: CharacterId,
        roll: u8,
        bonus: i16,
        difficulty: u8,
        outcome: CheckOutcome,
    },
    /// A hostile character talked down: it stops fighting.
    CharacterStoodDown {
        id: CharacterId,
    },
    /// A skill was used; it is ready again at `ready_at`.
    SkillUsed {
        by: Party,
        skill: String,
        target: Option<Party>,
        ready_at: Turn,
    },
    /// Damage from a skill (never misses).
    SkillDamage {
        by: Party,
        target: Party,
        damage: u16,
    },
    Healed {
        party: Party,
        amount: u16,
    },
    StatusApplied {
        party: Party,
        status: StatusKind,
        turns: u8,
    },
    /// End of turn: one turn off the status, and its damage (bleeding).
    StatusTicked {
        party: Party,
        status: StatusKind,
        damage: u16,
    },
    StatusExpired {
        party: Party,
        status: StatusKind,
    },
    /// The contestant's class, with its starting kit (already carried).
    ClassChosen {
        class: String,
        kit: Vec<Item>,
    },
    QuestCompleted {
        quest: QuestId,
    },
    FloorCompleted,
    /// Genesis only (not journaled): an authored clue note was placed.
    CluePlaced {
        item: Item,
    },
    ClueRead {
        item: ItemId,
    },
    /// The conversation moved to an authored node; its line follows as
    /// `DialogueSpoken`.
    DialogueNodeEntered {
        with: CharacterId,
        node: String,
    },
    /// The player took authored choice `choice` of `node` and said `text`.
    DialogueChoiceMade {
        with: CharacterId,
        node: String,
        choice: u32,
        text: String,
    },
    ConversationEnded {
        with: CharacterId,
    },
    FlagSet {
        flag: String,
    },
    MemoryRecorded {
        character: CharacterId,
        memory: String,
    },
    QuestStarted {
        quest: QuestId,
    },
    QuestFailed {
        quest: QuestId,
    },
    /// A character handed the player a new item (put on the floor if the
    /// player's pockets are full).
    ItemReceived {
        item: Item,
        from: CharacterId,
    },
    CharacterTurnedHostile {
        id: CharacterId,
    },
    /// The floor ended unfinished for this quest.
    QuestExpired {
        quest: QuestId,
    },
    /// The player left `floor`: items not carried (and floor-bound items
    /// carried) stay behind; every character on it departs with their
    /// memories and relationships.
    FloorLeft {
        floor: String,
        items: Vec<ItemId>,
        characters: Vec<CharacterId>,
    },
    /// A new floor was built (layout, generic enemy and genesis items from
    /// the map stream) and entered with these knob values.
    FloorEntered {
        floor: String,
        index: u8,
        knobs: KnobSet,
        source: AdjustmentSource,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recap: Option<String>,
    },
    /// A character of an earlier floor appears on this one.
    CharacterReturned {
        id: CharacterId,
        at: Pos,
    },
    /// After a defeat, the floor was put back as the player entered it.
    FloorRestarted {
        index: u8,
        /// Restarts in this campaign so far, this one included.
        restarts: u32,
    },
    /// The last floor is complete.
    CampaignCompleted,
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
            Self::RelationshipChanged { .. } => "relationship_changed",
            Self::DialogueSpoken { .. } => "dialogue_spoken",
            Self::NarrativePresented { .. } => "narrative_presented",
            Self::ItemPickedUp { .. } => "item_picked_up",
            Self::ItemDropped { .. } => "item_dropped",
            Self::ItemEquipped { .. } => "item_equipped",
            Self::ItemUnequipped { .. } => "item_unequipped",
            Self::ItemUsed { .. } => "item_used",
            Self::ItemGiven { .. } => "item_given",
            Self::XpGained { .. } => "xp_gained",
            Self::CreditsGained { .. } => "credits_gained",
            Self::AchievementEarned { .. } => "achievement_earned",
            Self::ItemBought { .. } => "item_bought",
            Self::LootBoxOpened { .. } => "loot_box_opened",
            Self::QuestOffered { .. } => "quest_offered",
            Self::CheckRolled { .. } => "check_rolled",
            Self::CharacterStoodDown { .. } => "character_stood_down",
            Self::ClassChosen { .. } => "class_chosen",
            Self::SkillUsed { .. } => "skill_used",
            Self::SkillDamage { .. } => "skill_damage",
            Self::Healed { .. } => "healed",
            Self::StatusApplied { .. } => "status_applied",
            Self::StatusTicked { .. } => "status_ticked",
            Self::StatusExpired { .. } => "status_expired",
            Self::QuestCompleted { .. } => "quest_completed",
            Self::FloorCompleted => "floor_completed",
            Self::CluePlaced { .. } => "clue_placed",
            Self::ClueRead { .. } => "clue_read",
            Self::DialogueNodeEntered { .. } => "dialogue_node_entered",
            Self::DialogueChoiceMade { .. } => "dialogue_choice_made",
            Self::ConversationEnded { .. } => "conversation_ended",
            Self::FlagSet { .. } => "flag_set",
            Self::MemoryRecorded { .. } => "memory_recorded",
            Self::QuestStarted { .. } => "quest_started",
            Self::QuestFailed { .. } => "quest_failed",
            Self::ItemReceived { .. } => "item_received",
            Self::CharacterTurnedHostile { .. } => "character_turned_hostile",
            Self::QuestExpired { .. } => "quest_expired",
            Self::FloorLeft { .. } => "floor_left",
            Self::FloorEntered { .. } => "floor_entered",
            Self::CharacterReturned { .. } => "character_returned",
            Self::FloorRestarted { .. } => "floor_restarted",
            Self::CampaignCompleted => "campaign_completed",
        }
    }
}
