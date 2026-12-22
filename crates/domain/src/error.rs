use thiserror::Error;

use crate::ids::{CharacterId, FactId, ItemId, RequestId, WorldRevision};

/// Why a command was refused. A refused command never changes state.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DomainError {
    #[error("the way is blocked")]
    Blocked,
    #[error("{0} is occupied by someone; talk to them instead")]
    Occupied(CharacterId),
    #[error("nobody to talk to there")]
    NoTarget,
    #[error("character {0} does not exist")]
    UnknownCharacter(CharacterId),
    #[error("fact {0} does not exist")]
    UnknownFact(FactId),
    #[error("character {0} is not alive")]
    NotAlive(CharacterId),
    #[error("character {0} is not adjacent")]
    NotAdjacent(CharacterId),
    #[error("character {0} is hostile")]
    Hostile(CharacterId),
    #[error("{0} has nothing to say")]
    NothingToSay(CharacterId),
    #[error("finish the conversation first")]
    InConversation,
    #[error("you are not in a conversation")]
    NotInConversation,
    #[error("there is no option {0}")]
    NoSuchOption(u8),
    #[error("the player has been defeated")]
    PlayerDefeated,
    #[error("only a defeated player can start the floor again")]
    NotDefeated,
    #[error("this save has no record of how the floor was entered")]
    NoCheckpoint,
    #[error("this floor is complete")]
    FloorCompleted,
    #[error("there is no floor to enter now")]
    NotBetweenFloors,
    #[error("the next floor is {expected}, not {found}")]
    WrongFloor { expected: String, found: String },
    #[error("the campaign is complete")]
    CampaignCompleted,
    #[error("there is nothing here to pick up")]
    NothingHere,
    #[error("your pockets are full")]
    InventoryFull,
    #[error("you are not carrying {0}")]
    NotCarried(ItemId),
    #[error("not without a word: talk to them about it")]
    NeedsTalk,
    #[error("that cannot be used")]
    NotUsable,
    #[error("that is not something you can wear")]
    NotEquippable,
    #[error("you are not wearing that")]
    NotEquipped,
    #[error("you have no skill (pick a class first)")]
    NoSkill,
    #[error("your skill is ready in {0} turn(s)")]
    SkillCoolingDown(u64),
    #[error("that skill needs an adjacent target")]
    NeedsTarget,
    #[error("that skill is used on yourself")]
    NoTargetNeeded,
    #[error("{0} is not hostile")]
    NotHostile(CharacterId),
    #[error("you are stunned: wait it out")]
    Stunned,
    #[error("the class is chosen once, before the first move")]
    ClassLocked,
    #[error("there is no class called {0}")]
    UnknownClass(String),
    #[error("the sponsors have packed up: the floor has begun")]
    IntermissionOver,
    #[error("there is no offer {0}")]
    NoSuchOffer(u8),
    #[error("that is sold out")]
    SoldOut,
    #[error("that costs {price} credits; you have {credits}")]
    NotEnoughCredits { price: u32, credits: u32 },
    #[error("there is no loot box left to open")]
    NoLootBox,
    #[error("you are not standing on the exit")]
    NotOnExit,
    #[error("the checkpoint scanner refuses you: {0}")]
    ExitLocked(String),
    #[error("stale narrative batch: based on {base}, world is at {current}")]
    StaleRevision {
        base: WorldRevision,
        current: WorldRevision,
    },
    #[error("narrative request {0} was already committed")]
    DuplicateRequest(RequestId),
    #[error("invalid request id {0:?}")]
    InvalidRequestId(String),
    #[error("invalid narrative command: {0}")]
    InvalidNarrative(String),
    #[error("invalid knob set: {0}")]
    InvalidKnobs(String),
    #[error("arithmetic overflow in {0}")]
    Overflow(&'static str),
    #[error("corrupt state: {0}")]
    Corrupt(String),
}
