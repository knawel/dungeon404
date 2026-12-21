//! The world aggregate. All mutation is private and happens inside
//! [`World::execute`], which works on a copy and swaps it in only on success.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::character::{Character, Identity, LifecycleStatus, Mechanics, Tier};
use crate::command::{
    CharRef, Command, FactRef, LocationRef, NarrativeBatch, NarrativeCommand, PartyRef,
    PlayerCommand, TempRef,
};
use crate::content::{self, Archetype, Disposition, Effect, KnobSet, Presence};
use crate::dialogue::{Conversation, choice_key};
use crate::error::DomainError;
use crate::event::DomainEvent;
use crate::geometry::{Direction, Pos};
use crate::hash::StateHash;
use crate::ids::{
    ArchetypeId, BeliefId, CharacterId, FactId, FactionId, ItemId, LocationId, QuestId, RequestId,
    ThreadId, Turn, WorldRevision,
};
use crate::item::{Inscription, Item, ItemKind, ItemLocation};
use crate::knowledge::{
    Belief, Fact, Party, Provenance, Relationship, Thread, ThreadStatus, Visibility,
};
use crate::map::{Affordance, Map, Tile};
use crate::quest::{Quest, QuestPrimitive, QuestStatus};
use crate::rng::{RngStream, StreamKind};

/// Narrative limits enforced by the engine regardless of what the
/// narrative layer already checked.
pub mod limits {
    pub const MAX_BATCH_COMMANDS: usize = 12;
    pub const MAX_OPEN_THREADS: usize = 2;
    pub const MAX_NAME: usize = 40;
    pub const MAX_SHORT_TEXT: usize = 80;
    pub const MAX_MOTIVE: usize = 200;
    pub const MAX_STATEMENT: usize = 280;
    pub const MAX_LINE: usize = 400;
    pub const MAX_PRESENTATION: usize = 800;
    pub const MAX_RELATIONSHIP_DELTA: i8 = 3;
    /// Hostile enemies notice the player within this Manhattan distance.
    pub const ENEMY_SIGHT: u32 = 8;
    /// Layouts tried before genesis gives up on fitting the authored floor.
    pub const GENESIS_ATTEMPTS: u32 = 16;
    /// Fixed damage for stepping on a hazard (no roll).
    pub const HAZARD_DAMAGE: u16 = 1;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Player {
    pub position: Pos,
    pub hp: u16,
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
    pub xp: u32,
}

impl Player {
    pub fn is_defeated(&self) -> bool {
        self.hp == 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Faction {
    pub id: FactionId,
    pub key: String,
    pub name: String,
    pub public_goal: String,
    pub influence: i16,
}

/// Result of an accepted command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed {
    pub revision: WorldRevision,
    pub events: Vec<DomainEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct World {
    seed: u64,
    ruleset_version: u32,
    content_version: String,
    revision: WorldRevision,
    turn: Turn,
    map: Map,
    player: Player,
    characters: BTreeMap<CharacterId, Character>,
    factions: BTreeMap<FactionId, Faction>,
    facts: BTreeMap<FactId, Fact>,
    beliefs: BTreeMap<BeliefId, Belief>,
    threads: BTreeMap<ThreadId, Thread>,
    /// Sorted by `(from, to)`; at most one entry per ordered pair.
    relationships: Vec<Relationship>,
    player_known_facts: BTreeSet<FactId>,
    committed_requests: BTreeSet<RequestId>,
    rng_map: RngStream,
    items: BTreeMap<ItemId, Item>,
    quests: BTreeMap<QuestId, Quest>,
    /// Item template the player must carry to leave the floor.
    exit_pass: String,
    floor_completed: bool,
    rng_combat: RngStream,
    /// Floor-wide story flags set by dialogue effects.
    #[serde(default)]
    flags: BTreeSet<String>,
    /// Authored choices taken so far (`node#index`), for `once` choices.
    #[serde(default)]
    taken_choices: BTreeSet<String>,
    #[serde(default)]
    conversation: Option<Conversation>,
    /// The knob values this floor was built with (defaults until M3).
    #[serde(default)]
    knobs: KnobSet,
}

impl World {
    /// Deterministic campaign genesis: the first floor's layout is generated
    /// from the seed's map stream, then its authored cast, boss, secrets,
    /// clues and quests are placed. Genesis is not journaled; replay rebuilds
    /// it from the seed and the content version.
    pub fn new_campaign(seed: u64) -> Result<Self, DomainError> {
        Self::new_campaign_with(seed, &KnobSet::defaults())
    }

    /// Genesis with explicit knob values for the first floor. The set is
    /// checked against the floor's declarations first. Until M3 journals
    /// floor adjustments, replay rebuilds genesis with the defaults, so
    /// other sets are for tests and tooling only.
    pub fn new_campaign_with(seed: u64, knobs: &KnobSet) -> Result<Self, DomainError> {
        knobs
            .check(content::catalog())
            .map_err(|issues| DomainError::InvalidKnobs(issues.join("; ")))?;
        Self::author_genesis(seed, knobs).map(|(world, _)| world)
    }

    /// How many layouts genesis discarded for `seed` before the authored
    /// floor fit (diagnostics for content authors and tests).
    #[doc(hidden)]
    pub fn discarded_layouts(seed: u64) -> Result<u32, DomainError> {
        Self::author_genesis(seed, &KnobSet::defaults()).map(|(_, discarded)| discarded)
    }

    /// A layout whose rooms cannot hold the authored floor solvably is
    /// discarded; the next attempt continues the same map stream, so the
    /// result stays a pure function of the seed.
    fn author_genesis(seed: u64, knobs: &KnobSet) -> Result<(Self, u32), DomainError> {
        let mut rng_map = RngStream::new(seed, StreamKind::MapGen);
        let spec = crate::mapgen::FloorSpec::from_layout(&content::floor().layout);
        let mut last = None;
        for attempt in 0..limits::GENESIS_ATTEMPTS {
            let floor = crate::mapgen::generate(&mut rng_map, &spec)?;
            let mut world = Self::genesis(seed, floor.map, floor.start, rng_map);
            world.knobs = knobs.clone();
            let mut tx = Tx {
                world: &mut world,
                events: Vec::new(),
                temps: BTreeMap::new(),
            };
            match tx.author_floor(content::floor()) {
                Ok(()) => return Ok((world, attempt)),
                Err(e) => {
                    rng_map = world.rng_map;
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| DomainError::Corrupt("no genesis attempt".into())))
    }

    /// Genesis on the small authored layout, without the authored cast. For
    /// rule tests that need fixed positions; never used for campaigns.
    #[doc(hidden)]
    pub fn new_test_campaign(seed: u64) -> Self {
        let rng_map = RngStream::new(seed, StreamKind::MapGen);
        Self::genesis(
            seed,
            content::test_floor(),
            content::TEST_PLAYER_START,
            rng_map,
        )
    }

    fn genesis(seed: u64, map: Map, start: Pos, mut rng_map: RngStream) -> Self {
        let factions = content::catalog()
            .factions
            .iter()
            .zip(1u32..)
            .map(|(def, n)| {
                let id = FactionId::new(n);
                (
                    id,
                    Faction {
                        id,
                        key: def.key.to_owned(),
                        name: def.name.to_owned(),
                        public_goal: def.public_goal.to_owned(),
                        influence: 0,
                    },
                )
            })
            .collect();

        let mut characters = BTreeMap::new();
        let spawn_cells = map
            .location_by_affordance(content::floor().enemy_spawn)
            .map(|l| map.floor_cells(l.id))
            .unwrap_or_default();
        let drone = content::archetype(&content::floor().enemy);
        if let (Some(drone), Ok(len)) = (drone, u32::try_from(spawn_cells.len())) {
            let pick = usize::try_from(rng_map.below(len.max(1))).unwrap_or(0);
            if let Some(&position) = spawn_cells.get(pick) {
                let id = CharacterId::new(1);
                characters.insert(
                    id,
                    Character {
                        id,
                        key: None,
                        archetype: ArchetypeId::new(drone.key.as_str()),
                        tier: Tier::Generic,
                        status: LifecycleStatus::Alive,
                        profile_revision: 1,
                        identity: Identity {
                            name: drone.label.to_owned(),
                            species: "drone".to_owned(),
                            appearance: "A dented floor-cleaning unit with a stun prod where the mop used to be.".to_owned(),
                            voice: String::new(),
                        },
                        psychology: None,
                        mechanics: mechanics_from(drone),
                        faction: None,
                        position,
                        interactions: 0,
                        memories: BTreeSet::new(),
                    },
                );
            }
        }

        let items = place_genesis_items(&map, start, &characters, &mut rng_map);
        Self {
            seed,
            ruleset_version: crate::RULESET_VERSION,
            content_version: content::CONTENT_VERSION.to_owned(),
            revision: WorldRevision::GENESIS,
            turn: Turn::default(),
            map,
            player: Player {
                position: start,
                hp: content::rules().player.max_hp,
                max_hp: content::rules().player.max_hp,
                attack_bonus: content::rules().player.attack_bonus,
                armor: content::rules().player.armor,
                damage_die: content::rules().player.damage_die,
                xp: 0,
            },
            characters,
            factions,
            facts: BTreeMap::new(),
            beliefs: BTreeMap::new(),
            threads: BTreeMap::new(),
            relationships: Vec::new(),
            player_known_facts: BTreeSet::new(),
            committed_requests: BTreeSet::new(),
            rng_map,
            items,
            quests: BTreeMap::new(),
            exit_pass: content::floor().exit_pass.clone(),
            floor_completed: false,
            rng_combat: RngStream::new(seed, StreamKind::Combat),
            flags: BTreeSet::new(),
            taken_choices: BTreeSet::new(),
            conversation: None,
            knobs: KnobSet::defaults(),
        }
    }

    /// Validate and apply a command atomically. On error the world is unchanged.
    pub fn execute(&mut self, command: &Command) -> Result<Committed, DomainError> {
        let mut next = self.clone();
        let mut tx = Tx {
            world: &mut next,
            events: Vec::new(),
            temps: BTreeMap::new(),
        };
        match command {
            Command::Player(c) => tx.player(c)?,
            Command::Narrative(b) => tx.narrative(b)?,
        }
        let events = tx.events;
        next.revision = next.revision.next()?;
        let revision = next.revision;
        *self = next;
        Ok(Committed { revision, events })
    }

    // ----- read-only accessors -------------------------------------------

    pub fn seed(&self) -> u64 {
        self.seed
    }
    pub fn ruleset_version(&self) -> u32 {
        self.ruleset_version
    }
    pub fn content_version(&self) -> &str {
        &self.content_version
    }
    pub fn revision(&self) -> WorldRevision {
        self.revision
    }
    pub fn turn(&self) -> Turn {
        self.turn
    }
    pub fn map(&self) -> &Map {
        &self.map
    }
    pub fn player(&self) -> &Player {
        &self.player
    }
    pub fn characters(&self) -> impl DoubleEndedIterator<Item = &Character> {
        self.characters.values()
    }
    pub fn character(&self, id: CharacterId) -> Option<&Character> {
        self.characters.get(&id)
    }
    pub fn factions(&self) -> impl Iterator<Item = &Faction> {
        self.factions.values()
    }
    pub fn faction(&self, id: FactionId) -> Option<&Faction> {
        self.factions.get(&id)
    }
    pub fn faction_by_key(&self, key: &str) -> Option<&Faction> {
        self.factions.values().find(|f| f.key == key)
    }
    pub fn facts(&self) -> impl DoubleEndedIterator<Item = &Fact> {
        self.facts.values()
    }
    pub fn fact(&self, id: FactId) -> Option<&Fact> {
        self.facts.get(&id)
    }
    pub fn beliefs(&self) -> impl DoubleEndedIterator<Item = &Belief> {
        self.beliefs.values()
    }
    pub fn threads(&self) -> impl DoubleEndedIterator<Item = &Thread> {
        self.threads.values()
    }
    pub fn open_thread_count(&self) -> usize {
        self.threads
            .values()
            .filter(|t| t.status == ThreadStatus::Open)
            .count()
    }
    pub fn relationships(&self) -> &[Relationship] {
        &self.relationships
    }
    pub fn relationship(&self, from: Party, to: Party) -> i8 {
        self.relationships
            .iter()
            .find(|r| r.from == from && r.to == to)
            .map_or(0, |r| r.value)
    }
    pub fn player_knows(&self, fact: FactId) -> bool {
        self.player_known_facts.contains(&fact)
            || self
                .facts
                .get(&fact)
                .is_some_and(|f| f.visibility == Visibility::Public)
    }
    pub fn is_request_committed(&self, id: &RequestId) -> bool {
        self.committed_requests.contains(id)
    }
    pub fn items(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.items.values()
    }
    pub fn item(&self, id: ItemId) -> Option<&Item> {
        self.items.get(&id)
    }
    pub fn inventory(&self) -> impl Iterator<Item = &Item> {
        self.items
            .values()
            .filter(|i| i.location == ItemLocation::Player)
    }
    pub fn items_at(&self, p: Pos) -> impl Iterator<Item = &Item> {
        self.items
            .values()
            .filter(move |i| i.location == ItemLocation::Floor { at: p })
    }
    pub fn quests(&self) -> impl DoubleEndedIterator<Item = &Quest> {
        self.quests.values()
    }
    pub fn quest(&self, id: QuestId) -> Option<&Quest> {
        self.quests.get(&id)
    }
    pub fn exit_pass(&self) -> &str {
        &self.exit_pass
    }
    pub fn is_floor_completed(&self) -> bool {
        self.floor_completed
    }
    /// The living character with this content key.
    pub fn character_by_key(&self, key: &str) -> Option<&Character> {
        self.characters
            .values()
            .find(|c| c.key.as_deref() == Some(key))
    }

    pub fn quest_by_key(&self, key: &str) -> Option<&Quest> {
        self.quests.values().find(|q| q.key.as_deref() == Some(key))
    }

    pub fn exit_unlocked(&self) -> bool {
        self.inventory().any(|i| i.template == self.exit_pass)
    }
    pub fn flags(&self) -> impl Iterator<Item = &str> {
        self.flags.iter().map(String::as_str)
    }

    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    pub(crate) fn choice_taken(&self, key: &str) -> bool {
        self.taken_choices.contains(key)
    }

    pub fn knobs(&self) -> &KnobSet {
        &self.knobs
    }

    pub(crate) fn conversation_state(&self) -> Option<&Conversation> {
        self.conversation.as_ref()
    }

    pub fn committed_request_count(&self) -> usize {
        self.committed_requests.len()
    }
    pub fn living_character_at(&self, p: Pos) -> Option<&Character> {
        self.characters
            .values()
            .find(|c| c.is_alive() && c.position == p)
    }

    /// Direction of the first step of a shortest safe path from the player to
    /// a cell adjacent to `target` (doors count as passable, hazards and
    /// occupied cells do not). `None` if already adjacent or unreachable.
    pub fn step_toward_adjacent(&self, target: Pos) -> Option<Direction> {
        let from = self.player.position;
        if from.is_adjacent(target) {
            return None;
        }
        self.map.first_step(
            from,
            // A goal cell must be empty: characters elsewhere only block
            // the next step, but standing on one is impossible.
            |p| {
                p.is_adjacent(target)
                    && self.is_free_for_walking(from, p)
                    && self.living_character_at(p).is_none()
            },
            |p| self.is_free_for_walking(from, p),
        )
    }

    /// Distances from the player over safe tiles, treating living non-hostile
    /// characters (they never move or yield) and `extra` as walls.
    fn reachability(&self, extra: Option<Pos>) -> Vec<Option<u32>> {
        self.map.distances(self.player.position, |p| {
            let t = self.map.tile(p);
            t.is_traversable()
                && t != Tile::Hazard
                && Some(p) != extra
                && self.living_character_at(p).is_none_or(|c| c.is_hostile())
        })
    }

    /// Whether, with an extra blocker at `extra`, the player can still reach
    /// the exit, every item on the floor and a cell next to every friendly
    /// character.
    fn floor_solvable_with(&self, extra: Option<Pos>) -> bool {
        let reach = self.reachability(extra);
        let ok = |p: Pos| self.map.distance_at(&reach, p).is_some();
        let exit = (0..self.map.height())
            .flat_map(|y| (0..self.map.width()).map(move |x| Pos::new(x, y)))
            .filter(|p| self.map.tile(*p) == Tile::Exit)
            .all(ok);
        let items = self.items.values().all(|i| match i.location {
            ItemLocation::Floor { at } => ok(at),
            _ => true,
        });
        let people = self
            .characters
            .values()
            .filter(|c| c.is_alive() && !c.is_hostile())
            .map(|c| c.position)
            .chain(extra)
            .all(|c| Direction::ALL.into_iter().filter_map(|d| c.step(d)).any(ok));
        exit && items && people
    }

    /// First step of a shortest safe path from the player onto `target`.
    /// `None` if already there or unreachable.
    pub fn step_toward(&self, target: Pos) -> Option<Direction> {
        let from = self.player.position;
        if from == target {
            return None;
        }
        self.map.first_step(
            from,
            |p| p == target && self.is_free_for_walking(from, p),
            |p| self.is_free_for_walking(from, p),
        )
    }

    /// Characters only block the very next step: planning around distant
    /// moving characters makes two walkers mirror each other forever.
    fn is_free_for_walking(&self, from: Pos, p: Pos) -> bool {
        let t = self.map.tile(p);
        t.is_traversable()
            && t != Tile::Hazard
            && !(p.is_adjacent(from) && self.living_character_at(p).is_some())
    }

    /// Hash of the canonical serialization of the whole state.
    pub fn state_hash(&self) -> Result<StateHash, DomainError> {
        let bytes = serde_json::to_vec(self).map_err(|e| DomainError::Corrupt(e.to_string()))?;
        Ok(StateHash::of_bytes(&bytes))
    }

    // ----- event application (private) -------------------------------------

    fn apply(&mut self, event: &DomainEvent) -> Result<(), DomainError> {
        match event {
            DomainEvent::PlayerMoved { to, .. } => self.player.position = *to,
            DomainEvent::ConversationStarted { with } => {
                let c = self.character_mut(*with)?;
                c.interactions = c
                    .interactions
                    .checked_add(1)
                    .ok_or(DomainError::Overflow("interactions"))?;
            }
            DomainEvent::PlayerWaited
            | DomainEvent::DialogueSpoken { .. }
            | DomainEvent::PlayerDefeated => {}
            DomainEvent::DoorOpened { at } => self.map.set_tile(*at, Tile::DoorOpen)?,
            DomainEvent::HazardTriggered { damage, .. } => {
                self.player.hp = self.player.hp.saturating_sub(*damage);
            }
            DomainEvent::CharacterMoved { id, to, .. } => self.character_mut(*id)?.position = *to,
            DomainEvent::AttackResolved { target, damage, .. } => match target {
                Party::Player => self.player.hp = self.player.hp.saturating_sub(*damage),
                Party::Character(id) => {
                    let m = &mut self.character_mut(*id)?.mechanics;
                    m.hp = m.hp.saturating_sub(*damage);
                }
            },
            DomainEvent::CharacterDied { id } => {
                self.character_mut(*id)?.status = LifecycleStatus::Dead;
            }
            DomainEvent::TurnAdvanced { turn } => self.turn = *turn,
            DomainEvent::CharacterIntroduced { character, .. } => {
                if self.characters.contains_key(&character.id) {
                    return Err(DomainError::Corrupt(format!("duplicate {}", character.id)));
                }
                self.characters.insert(character.id, (**character).clone());
            }
            DomainEvent::FactCommitted { fact } => {
                self.facts.insert(fact.id, fact.clone());
            }
            DomainEvent::FactRevealedToPlayer { fact } => {
                self.player_known_facts.insert(*fact);
            }
            DomainEvent::BeliefRecorded { belief } => {
                self.beliefs.insert(belief.id, belief.clone());
            }
            DomainEvent::RelationshipChanged {
                from, to, value, ..
            } => {
                match self
                    .relationships
                    .binary_search_by(|r| (r.from, r.to).cmp(&(*from, *to)))
                {
                    Ok(i) => {
                        if let Some(r) = self.relationships.get_mut(i) {
                            r.value = *value;
                        }
                    }
                    Err(i) => self.relationships.insert(
                        i,
                        Relationship {
                            from: *from,
                            to: *to,
                            value: *value,
                        },
                    ),
                }
            }
            DomainEvent::ThreadOpened { thread } => {
                self.threads.insert(thread.id, thread.clone());
            }
            DomainEvent::ItemPickedUp { item, .. } => {
                self.item_mut(*item)?.location = ItemLocation::Player;
            }
            DomainEvent::ItemDropped { item, at } => {
                self.item_mut(*item)?.location = ItemLocation::Floor { at: *at };
            }
            DomainEvent::ItemUsed { item, healed } => {
                self.items.remove(item);
                self.player.hp = self
                    .player
                    .hp
                    .saturating_add(*healed)
                    .min(self.player.max_hp);
            }
            DomainEvent::ItemGiven { item, to } => {
                self.item_mut(*item)?.location = ItemLocation::Character { id: *to };
            }
            DomainEvent::XpGained { total, .. } => self.player.xp = *total,
            DomainEvent::QuestOffered { quest, item } => {
                if self.items.contains_key(&item.id) || self.quests.contains_key(&quest.id) {
                    return Err(DomainError::Corrupt("duplicate quest or item".into()));
                }
                self.items.insert(item.id, item.clone());
                self.quests.insert(quest.id, quest.clone());
            }
            DomainEvent::QuestCompleted { quest } => {
                self.set_quest_status(*quest, QuestStatus::Completed)?;
            }
            DomainEvent::FloorCompleted => self.floor_completed = true,
            DomainEvent::CluePlaced { item } => {
                if self.items.contains_key(&item.id) {
                    return Err(DomainError::Corrupt("duplicate item".into()));
                }
                self.items.insert(item.id, item.clone());
            }
            DomainEvent::ClueRead { .. } => {}
            DomainEvent::DialogueNodeEntered { with, node } => {
                self.conversation = Some(Conversation {
                    with: *with,
                    node: node.clone(),
                });
            }
            DomainEvent::DialogueChoiceMade { node, choice, .. } => {
                self.taken_choices.insert(choice_key(node, *choice));
            }
            DomainEvent::ConversationEnded { .. } => self.conversation = None,
            DomainEvent::FlagSet { flag } => {
                self.flags.insert(flag.clone());
            }
            DomainEvent::MemoryRecorded { character, memory } => {
                self.character_mut(*character)?
                    .memories
                    .insert(memory.clone());
            }
            DomainEvent::QuestStarted { quest } => {
                self.set_quest_status(*quest, QuestStatus::Active)?
            }
            DomainEvent::QuestFailed { quest } => {
                self.set_quest_status(*quest, QuestStatus::Failed)?
            }
            DomainEvent::ItemReceived { item, .. } => {
                if self.items.contains_key(&item.id) {
                    return Err(DomainError::Corrupt("duplicate item".into()));
                }
                self.items.insert(item.id, item.clone());
            }
            DomainEvent::CharacterTurnedHostile { id } => {
                self.character_mut(*id)?.mechanics.policy =
                    crate::character::ActionPolicy::HostileMelee;
            }
            DomainEvent::NarrativePresented { request, .. } => {
                self.committed_requests.insert(request.clone());
            }
        }
        Ok(())
    }

    fn set_quest_status(&mut self, id: QuestId, status: QuestStatus) -> Result<(), DomainError> {
        self.quests
            .get_mut(&id)
            .ok_or_else(|| DomainError::Corrupt(format!("unknown quest {id}")))?
            .status = status;
        Ok(())
    }

    fn item_mut(&mut self, id: ItemId) -> Result<&mut Item, DomainError> {
        self.items
            .get_mut(&id)
            .ok_or_else(|| DomainError::Corrupt(format!("unknown item {id}")))
    }

    fn character_mut(&mut self, id: CharacterId) -> Result<&mut Character, DomainError> {
        self.characters
            .get_mut(&id)
            .ok_or(DomainError::UnknownCharacter(id))
    }
}

/// Free floor cells of rooms other than the lobby and checkpoint.
fn spare_cells(map: &Map, start: Pos, occupied: impl Fn(Pos) -> bool) -> Vec<Pos> {
    map.locations()
        .iter()
        .filter(|l| !matches!(l.affordance, Affordance::Lobby | Affordance::Checkpoint))
        .flat_map(|l| map.floor_cells(l.id))
        .filter(|p| *p != start && !occupied(*p))
        .collect()
}

/// Place the exit pass and the genesis items on distinct random cells.
fn place_genesis_items(
    map: &Map,
    start: Pos,
    characters: &BTreeMap<CharacterId, Character>,
    rng: &mut RngStream,
) -> BTreeMap<ItemId, Item> {
    let mut cells = spare_cells(map, start, |p| characters.values().any(|c| c.position == p));
    let mut items = BTreeMap::new();
    let templates =
        std::iter::once(&content::floor().exit_pass).chain(&content::floor().genesis_items);
    for (n, template) in (1u32..).zip(templates) {
        let Ok(len) = u32::try_from(cells.len()) else {
            break;
        };
        if len == 0 {
            break;
        }
        let at = cells.swap_remove(usize::try_from(rng.below(len)).unwrap_or(0));
        let id = ItemId::new(n);
        items.insert(
            id,
            Item {
                id,
                template: template.to_owned(),
                location: ItemLocation::Floor { at },
                inscription: None,
            },
        );
    }
    items
}

fn authored_archetype(key: &str) -> Result<&'static Archetype, DomainError> {
    content::archetype(key).ok_or_else(|| DomainError::Corrupt(format!("unknown archetype {key}")))
}

fn mechanics_from(a: &Archetype) -> Mechanics {
    Mechanics {
        hp: a.max_hp,
        max_hp: a.max_hp,
        attack_bonus: a.attack_bonus,
        armor: a.armor,
        damage_die: a.damage_die,
        policy: a.policy,
    }
}

fn next_key<K: Copy + Ord>(map: &BTreeMap<K, impl Sized>, get: impl Fn(K) -> u32) -> Option<u32> {
    map.last_key_value()
        .map_or(Some(1), |(k, _)| get(*k).checked_add(1))
}

#[derive(Debug, Clone, Copy)]
enum Resolved {
    Fact(FactId),
    /// Quests are not referenced by later M1 commands; reserved like threads.
    Quest,
    /// Threads are not referenced by any M0 command; the temp is reserved so
    /// later intents (resolve thread, M2) can target it.
    Thread,
}

/// An in-progress transaction over a scratch copy of the world.
struct Tx<'w> {
    world: &'w mut World,
    events: Vec<DomainEvent>,
    temps: BTreeMap<TempRef, Resolved>,
}

struct CombatStats {
    attack_bonus: u8,
    armor: u8,
    damage_die: u8,
}

impl Tx<'_> {
    fn emit(&mut self, event: DomainEvent) -> Result<(), DomainError> {
        self.world.apply(&event)?;
        self.events.push(event);
        Ok(())
    }

    // ----- player commands -------------------------------------------------

    fn player(&mut self, command: &PlayerCommand) -> Result<(), DomainError> {
        if self.world.player.is_defeated() {
            return Err(DomainError::PlayerDefeated);
        }
        if self.world.floor_completed {
            return Err(DomainError::FloorCompleted);
        }
        // Conversations take no game time and hold the player until left.
        match command {
            PlayerCommand::Choose { option } => return self.choose(*option),
            PlayerCommand::Leave => return self.leave(),
            _ if self.world.conversation.is_some() => return Err(DomainError::InConversation),
            _ => {}
        }
        match command {
            PlayerCommand::Choose { .. } | PlayerCommand::Leave => {}
            PlayerCommand::Move { dir } => self.player_move(*dir)?,
            PlayerCommand::Wait => self.emit(DomainEvent::PlayerWaited)?,
            PlayerCommand::Talk { target } => self.talk(*target)?,
            PlayerCommand::PickUp => self.pick_up()?,
            PlayerCommand::Drop { item } => {
                self.carried(*item)?;
                let at = self.world.player.position;
                self.emit(DomainEvent::ItemDropped { item: *item, at })?;
            }
            PlayerCommand::Use { item } => self.use_item(*item)?,
            PlayerCommand::Give { item, to } => self.give(*item, *to)?,
            PlayerCommand::Descend => {
                // Leaving ends the floor: no enemy phase afterwards.
                self.descend()?;
                let turn = self.world.turn.next()?;
                return self.emit(DomainEvent::TurnAdvanced { turn });
            }
        }
        self.enemy_phase()?;
        let turn = self.world.turn.next()?;
        self.emit(DomainEvent::TurnAdvanced { turn })
    }

    fn player_move(&mut self, dir: Direction) -> Result<(), DomainError> {
        let from = self.world.player.position;
        let to = from.step(dir).ok_or(DomainError::Blocked)?;
        if let Some(c) = self.world.living_character_at(to) {
            let id = c.id;
            return if c.is_hostile() {
                self.attack(Party::Player, Party::Character(id))
            } else {
                Err(DomainError::Occupied(id))
            };
        }
        match self.world.map.tile(to) {
            Tile::DoorClosed => self.emit(DomainEvent::DoorOpened { at: to }),
            Tile::Hazard => {
                self.emit(DomainEvent::PlayerMoved { from, to })?;
                self.emit(DomainEvent::HazardTriggered {
                    at: to,
                    damage: limits::HAZARD_DAMAGE,
                })?;
                if self.world.player.is_defeated() {
                    self.emit(DomainEvent::PlayerDefeated)?;
                }
                Ok(())
            }
            t if t.is_walkable() => self.emit(DomainEvent::PlayerMoved { from, to }),
            _ => Err(DomainError::Blocked),
        }
    }

    fn carried(&self, item: ItemId) -> Result<&Item, DomainError> {
        self.world
            .item(item)
            .filter(|i| i.location == ItemLocation::Player)
            .ok_or(DomainError::NotCarried(item))
    }

    fn pick_up(&mut self) -> Result<(), DomainError> {
        let at = self.world.player.position;
        let item = self
            .world
            .items_at(at)
            .next()
            .map(|i| i.id)
            .ok_or(DomainError::NothingHere)?;
        if self.world.inventory().count() >= content::rules().limits.inventory_capacity {
            return Err(DomainError::InventoryFull);
        }
        self.emit(DomainEvent::ItemPickedUp { item, at })
    }

    fn use_item(&mut self, item: ItemId) -> Result<(), DomainError> {
        if let Some(fact) = self.carried(item)?.inscription.as_ref().map(|i| i.fact) {
            self.emit(DomainEvent::ClueRead { item })?;
            if !self.world.player_knows(fact) {
                self.emit(DomainEvent::FactRevealedToPlayer { fact })?;
            }
            return Ok(());
        }
        let template = &self.carried(item)?.template;
        let heal = match content::item_template(template).map(|t| t.kind) {
            Some(ItemKind::Consumable { heal }) => heal,
            _ => return Err(DomainError::NotUsable),
        };
        let p = &self.world.player;
        let healed = heal.min(p.max_hp.saturating_sub(p.hp));
        self.emit(DomainEvent::ItemUsed { item, healed })
    }

    fn give(&mut self, item: ItemId, to: CharacterId) -> Result<(), DomainError> {
        self.carried(item)?;
        let c = self
            .world
            .character(to)
            .ok_or(DomainError::UnknownCharacter(to))?;
        if !c.is_alive() {
            return Err(DomainError::NotAlive(to));
        }
        if c.is_hostile() {
            return Err(DomainError::Hostile(to));
        }
        if !c.position.is_adjacent(self.world.player.position) {
            return Err(DomainError::NotAdjacent(to));
        }
        let template = self.carried(item)?.template.clone();
        self.emit(DomainEvent::ItemGiven { item, to })?;
        self.remember(to, &format!("received:{template}"))?;
        let completed: Vec<(QuestId, u32)> = self
            .world
            .quests
            .values()
            .filter(|q| q.status == QuestStatus::Active && q.giver == to)
            .filter(
                |q| matches!(q.primitive, QuestPrimitive::Retrieve { item: i, .. } if i == item),
            )
            .map(|q| (q.id, q.reward.xp()))
            .collect();
        for (quest, xp) in completed {
            self.emit(DomainEvent::QuestCompleted { quest })?;
            self.gain_xp(xp)?;
        }
        Ok(())
    }

    fn gain_xp(&mut self, amount: u32) -> Result<(), DomainError> {
        let total = self
            .world
            .player
            .xp
            .checked_add(amount)
            .ok_or(DomainError::Overflow("xp"))?;
        self.emit(DomainEvent::XpGained { amount, total })
    }

    fn descend(&mut self) -> Result<(), DomainError> {
        if self.world.map.tile(self.world.player.position) != Tile::Exit {
            return Err(DomainError::NotOnExit);
        }
        if !self.world.exit_unlocked() {
            let pass =
                content::item_template(&self.world.exit_pass).map_or("a pass", |t| t.name.as_str());
            return Err(DomainError::ExitLocked(format!("{pass} required")));
        }
        self.emit(DomainEvent::FloorCompleted)
    }

    fn talk(&mut self, target: CharacterId) -> Result<(), DomainError> {
        let c = self
            .world
            .character(target)
            .ok_or(DomainError::UnknownCharacter(target))?;
        if !c.is_alive() {
            return Err(DomainError::NotAlive(target));
        }
        if c.is_hostile() {
            return Err(DomainError::Hostile(target));
        }
        if !c.position.is_adjacent(self.world.player.position) {
            return Err(DomainError::NotAdjacent(target));
        }
        let entry = self
            .world
            .entry_node(c)
            .ok_or(DomainError::NothingToSay(target))?;
        self.emit(DomainEvent::ConversationStarted { with: target })?;
        self.enter_node(target, &entry.key)
    }

    /// Move the conversation to `node`: the speaker says its line, and the
    /// conversation ends there if nothing is left to choose.
    fn enter_node(&mut self, with: CharacterId, node: &str) -> Result<(), DomainError> {
        let (_, def) = content::catalog()
            .dialogue_node(node)
            .ok_or_else(|| DomainError::Corrupt(format!("unknown dialogue node {node}")))?;
        self.emit(DomainEvent::DialogueNodeEntered {
            with,
            node: def.key.clone(),
        })?;
        let line = self.world.node_line(def).to_owned();
        self.emit(DomainEvent::DialogueSpoken {
            speaker: with,
            line,
        })?;
        let speaker = self
            .world
            .character(with)
            .ok_or(DomainError::UnknownCharacter(with))?;
        if self.world.available_choices(speaker, def).is_empty() {
            self.emit(DomainEvent::ConversationEnded { with })?;
        }
        Ok(())
    }

    fn leave(&mut self) -> Result<(), DomainError> {
        let with = self
            .world
            .conversation
            .as_ref()
            .ok_or(DomainError::NotInConversation)?
            .with;
        self.emit(DomainEvent::ConversationEnded { with })
    }

    fn choose(&mut self, option: u8) -> Result<(), DomainError> {
        let conv = self
            .world
            .conversation
            .clone()
            .ok_or(DomainError::NotInConversation)?;
        let with = conv.with;
        let node = self
            .world
            .current_node()
            .ok_or_else(|| DomainError::Corrupt(format!("unknown dialogue node {}", conv.node)))?;
        let speaker = self
            .world
            .character(with)
            .ok_or(DomainError::UnknownCharacter(with))?;
        let (choice, def) = self
            .world
            .available_choices(speaker, node)
            .get(usize::from(option))
            .copied()
            .ok_or(DomainError::NoSuchOption(option))?;
        self.emit(DomainEvent::DialogueChoiceMade {
            with,
            node: node.key.clone(),
            choice,
            text: def.text.clone(),
        })?;
        for effect in &def.effects {
            self.dialogue_effect(with, effect)?;
        }
        let still_friendly = self
            .world
            .character(with)
            .is_some_and(|c| c.is_alive() && !c.is_hostile());
        match &def.next {
            Some(next) if still_friendly => self.enter_node(with, next),
            _ => self.emit(DomainEvent::ConversationEnded { with }),
        }
    }

    /// Run one authored effect. Availability was checked when the choice was
    /// offered; it is checked again here so a bug cannot half-apply a choice.
    fn dialogue_effect(&mut self, with: CharacterId, effect: &Effect) -> Result<(), DomainError> {
        let speaker = self
            .world
            .character(with)
            .ok_or(DomainError::UnknownCharacter(with))?;
        if !self.world.effect_applicable(speaker, effect) {
            return Err(DomainError::Corrupt(format!(
                "dialogue effect no longer applies: {effect:?}"
            )));
        }
        let quest_id = |w: &World, key: &str| {
            w.quest_by_key(key)
                .map(|q| q.id)
                .ok_or_else(|| DomainError::Corrupt(format!("no quest {key}")))
        };
        match effect {
            Effect::SetFlag(flag) => {
                if !self.world.has_flag(flag) {
                    self.emit(DomainEvent::FlagSet { flag: flag.clone() })?;
                }
                Ok(())
            }
            Effect::Remember(memory) => self.remember(with, memory),
            Effect::Relationship(delta) => {
                let from = Party::Character(with);
                let value = self
                    .world
                    .relationship(from, Party::Player)
                    .saturating_add(*delta)
                    .clamp(Relationship::MIN, Relationship::MAX);
                self.emit(DomainEvent::RelationshipChanged {
                    from,
                    to: Party::Player,
                    delta: *delta,
                    value,
                })
            }
            Effect::StartQuest(key) => {
                let quest = quest_id(self.world, key)?;
                self.emit(DomainEvent::QuestStarted { quest })
            }
            Effect::CompleteQuest(key) => {
                let quest = quest_id(self.world, key)?;
                let item = self
                    .world
                    .quest(quest)
                    .map(|q| match q.primitive {
                        QuestPrimitive::Retrieve { item, .. } => item,
                    })
                    .ok_or_else(|| DomainError::Corrupt(format!("no quest {key}")))?;
                self.give(item, with)
            }
            Effect::FailQuest(key) => {
                let quest = quest_id(self.world, key)?;
                self.emit(DomainEvent::QuestFailed { quest })
            }
            Effect::GiveItem(template) => {
                let id = next_key(&self.world.items, ItemId::get)
                    .map(ItemId::new)
                    .ok_or(DomainError::Overflow("item id"))?;
                self.emit(DomainEvent::ItemReceived {
                    item: Item {
                        id,
                        template: template.clone(),
                        location: ItemLocation::Player,
                        inscription: None,
                    },
                    from: with,
                })
            }
            Effect::GiveKnobItem(knob) => {
                let template = content::catalog()
                    .knob_value(&self.world.knobs, knob)
                    .ok_or_else(|| DomainError::Corrupt(format!("no item knob {knob}")))?
                    .to_owned();
                self.dialogue_effect(with, &Effect::GiveItem(template))
            }
            Effect::TakeItem(template) => {
                let item = self
                    .world
                    .inventory()
                    .find(|i| i.template == *template)
                    .map(|i| i.id)
                    .ok_or_else(|| DomainError::Corrupt(format!("no {template} carried")))?;
                self.give(item, with)
            }
            Effect::Reveal(key) => {
                let fact = self
                    .world
                    .facts()
                    .find(|f| f.key.as_deref() == Some(key.as_str()))
                    .map(|f| f.id)
                    .ok_or_else(|| DomainError::Corrupt(format!("no secret {key}")))?;
                if !self.world.player_knows(fact) {
                    self.emit(DomainEvent::FactRevealedToPlayer { fact })?;
                }
                Ok(())
            }
            Effect::TurnHostile => self.emit(DomainEvent::CharacterTurnedHostile { id: with }),
        }
    }

    fn remember(&mut self, character: CharacterId, memory: &str) -> Result<(), DomainError> {
        let known = self
            .world
            .character(character)
            .is_some_and(|c| c.memories.contains(memory));
        if known {
            return Ok(());
        }
        self.emit(DomainEvent::MemoryRecorded {
            character,
            memory: memory.to_owned(),
        })
    }

    fn stats(&self, party: Party) -> Result<CombatStats, DomainError> {
        Ok(match party {
            Party::Player => CombatStats {
                attack_bonus: self.world.player.attack_bonus,
                armor: self.world.player.armor,
                damage_die: self.world.player.damage_die,
            },
            Party::Character(id) => {
                let m = &self
                    .world
                    .character(id)
                    .ok_or(DomainError::UnknownCharacter(id))?
                    .mechanics;
                CombatStats {
                    attack_bonus: m.attack_bonus,
                    armor: m.armor,
                    damage_die: m.damage_die,
                }
            }
        })
    }

    /// d20 + attack bonus against 10 + armor; natural 1 misses, natural 20 hits.
    fn attack(&mut self, attacker: Party, target: Party) -> Result<(), DomainError> {
        let a = self.stats(attacker)?;
        let d = self.stats(target)?;
        let roll = self.world.rng_combat.die(20);
        let total = u16::from(roll) + u16::from(a.attack_bonus);
        let hit = roll == 20 || (roll != 1 && total >= 10 + u16::from(d.armor));
        let damage = if hit {
            u16::from(self.world.rng_combat.die(a.damage_die))
        } else {
            0
        };
        self.emit(DomainEvent::AttackResolved {
            attacker,
            target,
            roll,
            hit,
            damage,
        })?;
        match target {
            Party::Player if self.world.player.hp == 0 => self.emit(DomainEvent::PlayerDefeated),
            Party::Character(id)
                if self
                    .world
                    .character(id)
                    .is_some_and(|c| c.mechanics.hp == 0) =>
            {
                self.emit(DomainEvent::CharacterDied { id })?;
                if attacker == Party::Player {
                    let xp = self
                        .world
                        .character(id)
                        .and_then(|c| content::archetype(c.archetype.as_str()))
                        .map_or(0, |a| a.xp);
                    self.gain_xp(xp)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Deterministic policies for hostile generic characters, in ID order.
    fn enemy_phase(&mut self) -> Result<(), DomainError> {
        let actors: Vec<CharacterId> = self
            .world
            .characters
            .values()
            .filter(|c| c.is_alive() && c.is_hostile())
            .map(|c| c.id)
            .collect();
        for id in actors {
            if self.world.player.is_defeated() {
                break;
            }
            let Some(me) = self.world.character(id) else {
                continue;
            };
            if !me.is_alive() {
                continue;
            }
            let here = me.position;
            let target = self.world.player.position;
            if here.is_adjacent(target) {
                self.attack(Party::Character(id), Party::Player)?;
            } else if here.manhattan(target) <= limits::ENEMY_SIGHT
                && let Some(to) = self.step_towards(here, target)
            {
                self.emit(DomainEvent::CharacterMoved { id, from: here, to })?;
            }
        }
        Ok(())
    }

    /// Shortest-path step for an enemy. Enemies do not open doors or cross
    /// hazards; ties break by direction order, so behaviour is deterministic.
    fn step_towards(&self, from: Pos, target: Pos) -> Option<Pos> {
        let map = &self.world.map;
        let dir = map.first_step(
            from,
            |p| p == target,
            |p| {
                // Other characters block only the immediate step (see
                // `World::is_free_for_walking`).
                let t = map.tile(p);
                t.is_walkable()
                    && t != Tile::Hazard
                    && !(p.is_adjacent(from) && self.world.living_character_at(p).is_some())
            },
        )?;
        let to = from.step(dir)?;
        (to != target).then_some(to)
    }

    // ----- narrative batches ----------------------------------------------

    fn narrative(&mut self, batch: &NarrativeBatch) -> Result<(), DomainError> {
        if batch.base_revision != self.world.revision {
            return Err(DomainError::StaleRevision {
                base: batch.base_revision,
                current: self.world.revision,
            });
        }
        if self.world.committed_requests.contains(&batch.request_id) {
            return Err(DomainError::DuplicateRequest(batch.request_id.clone()));
        }
        if batch.commands.len() > limits::MAX_BATCH_COMMANDS {
            return Err(invalid("too many commands in one batch"));
        }
        // Presentation may be empty (e.g. a beat that is only dialogue).
        if !batch.presentation.is_empty() {
            check_text(
                "presentation",
                &batch.presentation,
                limits::MAX_PRESENTATION,
            )?;
        }
        let provenance = Provenance {
            revision: self.world.revision.next()?,
            request: Some(batch.request_id.clone()),
        };
        for command in &batch.commands {
            self.narrative_command(command, &provenance)?;
        }
        self.emit(DomainEvent::NarrativePresented {
            request: batch.request_id.clone(),
            text: batch.presentation.clone(),
        })
    }

    fn narrative_command(
        &mut self,
        command: &NarrativeCommand,
        provenance: &Provenance,
    ) -> Result<(), DomainError> {
        match command {
            NarrativeCommand::CommitFact {
                temp,
                subject,
                statement,
                visibility,
                known_by,
            } => {
                if let Some(t) = temp {
                    self.claim_temp(t)?;
                }
                check_text("statement", statement, limits::MAX_STATEMENT)?;
                let subject = subject
                    .as_ref()
                    .map(|s| self.resolve_char(s, false))
                    .transpose()?;
                let known_by = known_by
                    .iter()
                    .map(|c| self.resolve_char(c, false))
                    .collect::<Result<BTreeSet<_>, _>>()?;
                let id = next_key(&self.world.facts, FactId::get)
                    .map(FactId::new)
                    .ok_or(DomainError::Overflow("fact id"))?;
                if let Some(t) = temp {
                    self.temps.insert(t.clone(), Resolved::Fact(id));
                }
                self.emit(DomainEvent::FactCommitted {
                    fact: Fact {
                        id,
                        key: None,
                        subject,
                        statement: statement.clone(),
                        visibility: *visibility,
                        known_by,
                        provenance: provenance.clone(),
                    },
                })
            }
            NarrativeCommand::RevealFactToPlayer { fact } => {
                let id = self.resolve_fact(fact)?;
                if self.world.player_knows(id) {
                    return Err(invalid(format!("player already knows {id}")));
                }
                self.emit(DomainEvent::FactRevealedToPlayer { fact: id })
            }
            NarrativeCommand::RecordBelief { holder, statement } => {
                let holder = self.resolve_char(holder, true)?;
                check_text("belief", statement, limits::MAX_STATEMENT)?;
                let id = next_key(&self.world.beliefs, BeliefId::get)
                    .map(BeliefId::new)
                    .ok_or(DomainError::Overflow("belief id"))?;
                self.emit(DomainEvent::BeliefRecorded {
                    belief: Belief {
                        id,
                        holder,
                        statement: statement.clone(),
                        provenance: provenance.clone(),
                    },
                })
            }
            NarrativeCommand::AdjustRelationship { from, to, delta } => {
                let from = self.resolve_party(from)?;
                let to = self.resolve_party(to)?;
                if from == to {
                    return Err(invalid("relationship with oneself"));
                }
                if *delta == 0
                    || delta.unsigned_abs() > limits::MAX_RELATIONSHIP_DELTA.unsigned_abs()
                {
                    return Err(invalid(format!("relationship delta {delta} out of bounds")));
                }
                let value = self
                    .world
                    .relationship(from, to)
                    .saturating_add(*delta)
                    .clamp(Relationship::MIN, Relationship::MAX);
                self.emit(DomainEvent::RelationshipChanged {
                    from,
                    to,
                    delta: *delta,
                    value,
                })
            }
            NarrativeCommand::OpenThread { temp, stakes } => {
                if let Some(t) = temp {
                    self.claim_temp(t)?;
                }
                check_text("stakes", stakes, limits::MAX_MOTIVE)?;
                if self.world.open_thread_count() >= limits::MAX_OPEN_THREADS {
                    return Err(invalid(format!(
                        "open thread budget exhausted (at most {} open)",
                        limits::MAX_OPEN_THREADS
                    )));
                }
                let id = next_key(&self.world.threads, ThreadId::get)
                    .map(ThreadId::new)
                    .ok_or(DomainError::Overflow("thread id"))?;
                if let Some(t) = temp {
                    self.temps.insert(t.clone(), Resolved::Thread);
                }
                self.emit(DomainEvent::ThreadOpened {
                    thread: Thread {
                        id,
                        stakes: stakes.clone(),
                        status: ThreadStatus::Open,
                        provenance: provenance.clone(),
                    },
                })
            }
            NarrativeCommand::Dialogue { speaker, line } => {
                let speaker = self.resolve_char(speaker, true)?;
                check_text("line", line, limits::MAX_LINE)?;
                self.emit(DomainEvent::DialogueSpoken {
                    speaker,
                    line: line.clone(),
                })
            }
            NarrativeCommand::OfferQuest {
                temp,
                giver,
                item_template,
                location,
                reward,
            } => {
                if let Some(t) = temp {
                    self.claim_temp(t)?;
                }
                let location = self.resolve_location(location)?;
                let giver = self.resolve_char(giver, true)?;
                self.offer_quest(
                    None,
                    giver,
                    item_template,
                    location,
                    *reward,
                    QuestStatus::Active,
                    provenance,
                )?;
                if let Some(t) = temp {
                    self.temps.insert(t.clone(), Resolved::Quest);
                }
                Ok(())
            }
        }
    }

    // ----- authored floor (genesis) ----------------------------------------

    /// Place the floor's authored boss, cast, secrets, clues and quests.
    /// Runs once at genesis; content validation guarantees the references,
    /// and placement keeps the floor solvable or fails.
    fn author_floor(&mut self, floor: &content::FloorDef) -> Result<(), DomainError> {
        let provenance = Provenance {
            revision: WorldRevision::GENESIS,
            request: None,
        };
        let room = |w: &World, a: Affordance| {
            w.map
                .location_by_affordance(a)
                .map(|l| l.id)
                .ok_or_else(|| DomainError::Corrupt(format!("floor has no {}", a.key())))
        };

        let b = &floor.boss;
        let archetype = authored_archetype(&b.archetype)?;
        let location = room(self.world, b.room)?;
        self.place_authored(
            Some(&b.key),
            archetype,
            Tier::Major,
            Identity {
                name: b.name.clone(),
                species: b.species.clone(),
                appearance: b.appearance.clone(),
                voice: b.voice.clone(),
            },
            None,
            archetype.default_faction.as_deref(),
            location,
        )?;
        let catalog = content::catalog();
        let knobs = self.world.knobs.clone();
        if let Some(m) = catalog.boss_modifier(&knobs) {
            let boss = self
                .world
                .character_by_key(&b.key)
                .map(|c| c.id)
                .ok_or_else(|| DomainError::Corrupt("boss not placed".into()))?;
            // Genesis is not journaled: the modifier is part of the floor as
            // built, like the boss's authored stats.
            let mech = &mut self.world.character_mut(boss)?.mechanics;
            mech.max_hp = mech.max_hp.saturating_add(m.hp);
            mech.hp = mech.max_hp;
            mech.attack_bonus = mech.attack_bonus.saturating_add(m.attack);
            mech.armor = mech.armor.saturating_add(m.armor);
        }

        for c in &floor.cast {
            let archetype = authored_archetype(&c.archetype)?;
            let location = match catalog.presence(&knobs, &c.key) {
                Presence::Absent => continue,
                Presence::Present => room(self.world, c.room)?,
                Presence::Room(elsewhere) => room(self.world, elsewhere)?,
            };
            let faction = c
                .faction
                .as_deref()
                .or(archetype.default_faction.as_deref());
            self.place_authored(
                Some(&c.key),
                archetype,
                c.tier,
                c.identity.clone(),
                Some(c.psychology.clone()),
                faction,
                location,
            )?;
        }

        for c in &floor.cast {
            let (Some(id), Some(d)) = (
                self.world.character_by_key(&c.key).map(|c| c.id),
                catalog.disposition(&knobs, &c.key),
            ) else {
                continue;
            };
            let from = Party::Character(id);
            if d.trust() != 0 {
                self.emit(DomainEvent::RelationshipChanged {
                    from,
                    to: Party::Player,
                    delta: d.trust(),
                    value: d.trust(),
                })?;
            }
            if d == Disposition::Hostile {
                self.emit(DomainEvent::CharacterTurnedHostile { id })?;
            }
        }

        let by_key = |w: &World, key: &str| {
            w.character_by_key(key)
                .map(|c| c.id)
                .ok_or_else(|| DomainError::Corrupt(format!("no cast member {key}")))
        };
        let mut secrets = BTreeMap::new();
        for sdef in &floor.secrets {
            let subject = sdef
                .subject
                .as_deref()
                .map(|k| by_key(self.world, k))
                .transpose()?;
            let known_by = sdef
                .known_by
                .iter()
                .map(|k| by_key(self.world, k))
                .collect::<Result<BTreeSet<_>, _>>()?;
            let id = next_key(&self.world.facts, FactId::get)
                .map(FactId::new)
                .ok_or(DomainError::Overflow("fact id"))?;
            secrets.insert(sdef.key.as_str(), id);
            self.emit(DomainEvent::FactCommitted {
                fact: Fact {
                    id,
                    key: Some(sdef.key.clone()),
                    subject,
                    statement: sdef.statement.clone(),
                    visibility: Visibility::Hidden,
                    known_by,
                    provenance: provenance.clone(),
                },
            })?;
        }

        for clue in &floor.clues {
            let fact = *secrets
                .get(clue.secret.as_str())
                .ok_or_else(|| DomainError::Corrupt(format!("no secret {}", clue.secret)))?;
            let location = room(self.world, clue.room)?;
            let at = self.free_item_cell(location)?;
            let id = next_key(&self.world.items, ItemId::get)
                .map(ItemId::new)
                .ok_or(DomainError::Overflow("item id"))?;
            self.emit(DomainEvent::CluePlaced {
                item: Item {
                    id,
                    template: floor.clue_template.clone(),
                    location: ItemLocation::Floor { at },
                    inscription: Some(Inscription {
                        fact,
                        text: clue.text.clone(),
                    }),
                },
            })?;
        }

        for q in &floor.quests {
            // A withheld side quest, or one whose giver is absent, is not
            // placed at all; validation keeps the main quest out of reach of
            // both knobs.
            if !catalog.quest_offered(&knobs, &q.key)
                || self.world.character_by_key(&q.giver).is_none()
            {
                continue;
            }
            let giver = by_key(self.world, &q.giver)?;
            let location = room(self.world, q.room)?;
            self.offer_quest(
                Some(&q.key),
                giver,
                &q.item,
                location,
                q.reward,
                QuestStatus::Available,
                &provenance,
            )?;
        }
        Ok(())
    }

    /// Put an authored character on the first free cell of `location` (stable
    /// order) where standing there cuts nothing off.
    #[allow(clippy::too_many_arguments)]
    fn place_authored(
        &mut self,
        key: Option<&str>,
        archetype: &Archetype,
        tier: Tier,
        identity: Identity,
        psychology: Option<crate::character::Psychology>,
        faction: Option<&str>,
        location: LocationId,
    ) -> Result<(), DomainError> {
        let faction = faction
            .map(|k| {
                self.world
                    .faction_by_key(k)
                    .map(|f| f.id)
                    .ok_or_else(|| DomainError::Corrupt(format!("unknown faction {k}")))
            })
            .transpose()?;
        let hostile = archetype.policy != crate::character::ActionPolicy::Passive;
        let position = self
            .world
            .map
            .floor_cells(location)
            .into_iter()
            .find(|p| {
                *p != self.world.player.position
                    && self.world.living_character_at(*p).is_none()
                    && self.world.items_at(*p).next().is_none()
                    && (hostile || self.world.floor_solvable_with(Some(*p)))
            })
            .ok_or_else(|| DomainError::Corrupt(format!("no free space in {location}")))?;
        let id = next_key(&self.world.characters, CharacterId::get)
            .map(CharacterId::new)
            .ok_or(DomainError::Overflow("character id"))?;
        let character = Character {
            id,
            key: key.map(str::to_owned),
            archetype: ArchetypeId::new(archetype.key.as_str()),
            tier,
            status: LifecycleStatus::Alive,
            profile_revision: 1,
            identity,
            psychology,
            mechanics: mechanics_from(archetype),
            faction,
            position,
            interactions: 0,
            memories: BTreeSet::new(),
        };
        self.emit(DomainEvent::CharacterIntroduced {
            temp: TempRef(format!("@{}", key.unwrap_or("authored"))),
            character: Box::new(character),
        })
    }

    // Slice 5 retires the narrative caller and with it most of these.
    #[allow(clippy::too_many_arguments)]
    fn offer_quest(
        &mut self,
        key: Option<&str>,
        giver: CharacterId,
        item_template: &str,
        location: LocationId,
        reward: crate::quest::RewardTier,
        status: QuestStatus,
        provenance: &Provenance,
    ) -> Result<(), DomainError> {
        let g = self
            .world
            .character(giver)
            .ok_or(DomainError::UnknownCharacter(giver))?;
        if g.is_hostile() || g.tier == Tier::Generic {
            return Err(invalid(format!("{giver} cannot give quests")));
        }
        let giver_pos = g.position;
        if !content::item_template(item_template).is_some_and(|t| t.quest_target) {
            return Err(invalid(format!("{item_template:?} is not a quest item")));
        }
        let active = |q: &&Quest| q.status == QuestStatus::Active;
        if self.world.quests.values().filter(active).count()
            >= content::rules().limits.max_active_quests
        {
            return Err(invalid("too many active quests"));
        }
        if self
            .world
            .quests
            .values()
            .filter(active)
            .any(|q| q.giver == giver)
        {
            return Err(invalid(format!("{giver} already has an active quest")));
        }
        let committed: u32 = self
            .world
            .quests
            .values()
            .filter(|q| q.status != QuestStatus::Failed)
            .map(|q| q.reward.xp())
            .sum();
        if committed.saturating_add(reward.xp()) > content::floor().reward_budget {
            return Err(invalid("floor reward budget exceeded"));
        }
        let at = self.free_item_cell(location)?;
        // Solvability: a cell next to the giver is reachable.
        let reach = self.world.reachability(None);
        let giver_reachable = Direction::ALL
            .into_iter()
            .filter_map(|d| giver_pos.step(d))
            .any(|p| self.world.map.distance_at(&reach, p).is_some());
        if !giver_reachable {
            return Err(invalid("quest would be unsolvable"));
        }
        let item_id = next_key(&self.world.items, ItemId::get)
            .map(ItemId::new)
            .ok_or(DomainError::Overflow("item id"))?;
        let quest_id = next_key(&self.world.quests, QuestId::get)
            .map(QuestId::new)
            .ok_or(DomainError::Overflow("quest id"))?;
        self.emit(DomainEvent::QuestOffered {
            quest: Quest {
                id: quest_id,
                key: key.map(str::to_owned),
                giver,
                primitive: QuestPrimitive::Retrieve {
                    item: item_id,
                    location,
                },
                reward,
                status,
                provenance: provenance.clone(),
            },
            item: Item {
                id: item_id,
                template: item_template.to_owned(),
                location: ItemLocation::Floor { at },
                inscription: None,
            },
        })
    }

    fn resolve_location(&self, r: &LocationRef) -> Result<LocationId, DomainError> {
        let map = &self.world.map;
        match r {
            LocationRef::Id(id) => map.location(*id).map(|l| l.id),
            LocationRef::Key(key) => map.location_by_key(key).map(|l| l.id),
        }
        .ok_or_else(|| match r {
            // Name the current keys: a requested affordance renames the
            // office it takes over, which a repair needs to know.
            LocationRef::Key(key) => invalid(format!(
                "unknown location {key:?}; current locations: {}",
                map.locations()
                    .iter()
                    .map(|l| l.key.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            LocationRef::Id(id) => invalid(format!("unknown location {id}")),
        })
    }

    /// A free floor cell of `location`, chosen by the map stream, that the
    /// player can reach.
    fn free_item_cell(&mut self, location: LocationId) -> Result<Pos, DomainError> {
        let world = &*self.world;
        let reach = world.reachability(None);
        let cells: Vec<Pos> = world
            .map
            .floor_cells(location)
            .into_iter()
            .filter(|p| {
                *p != world.player.position
                    && world.living_character_at(*p).is_none()
                    && world.items_at(*p).next().is_none()
                    && world.map.distance_at(&reach, *p).is_some()
            })
            .collect();
        let len = u32::try_from(cells.len()).map_err(|_| DomainError::Overflow("cells"))?;
        if len == 0 {
            return Err(invalid(format!("no reachable free space in {location}")));
        }
        let pick = usize::try_from(self.world.rng_map.below(len)).unwrap_or(0);
        cells
            .get(pick)
            .copied()
            .ok_or_else(|| DomainError::Corrupt("placement".into()))
    }

    fn claim_temp(&self, temp: &TempRef) -> Result<(), DomainError> {
        let valid = temp.0.len() <= 32
            && temp.0.strip_prefix('@').is_some_and(|s| {
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
        if !valid {
            return Err(invalid(format!(
                "malformed temporary reference {:?}",
                temp.0
            )));
        }
        if self.temps.contains_key(temp) {
            return Err(invalid(format!("temporary reference {} reused", temp.0)));
        }
        Ok(())
    }

    fn resolve_char(&self, r: &CharRef, must_be_alive: bool) -> Result<CharacterId, DomainError> {
        let id = match r {
            CharRef::Id(id) => *id,
            // No command introduces characters any more (ADR 0005).
            CharRef::Temp(t) => return Err(DomainError::UnresolvedRef(t.0.clone())),
        };
        let c = self
            .world
            .character(id)
            .ok_or(DomainError::UnknownCharacter(id))?;
        if must_be_alive && !c.is_alive() {
            return Err(DomainError::NotAlive(id));
        }
        Ok(id)
    }

    fn resolve_fact(&self, r: &FactRef) -> Result<FactId, DomainError> {
        let id = match r {
            FactRef::Id(id) => *id,
            FactRef::Temp(t) => match self.temps.get(t) {
                Some(Resolved::Fact(id)) => *id,
                _ => return Err(DomainError::UnresolvedRef(t.0.clone())),
            },
        };
        if self.world.facts.contains_key(&id) {
            Ok(id)
        } else {
            Err(DomainError::UnknownFact(id))
        }
    }

    fn resolve_party(&self, r: &PartyRef) -> Result<Party, DomainError> {
        Ok(match r {
            PartyRef::Player => Party::Player,
            PartyRef::Character(c) => Party::Character(self.resolve_char(c, true)?),
        })
    }
}

fn invalid(msg: impl Into<String>) -> DomainError {
    DomainError::InvalidNarrative(msg.into())
}

/// Bidirectional-override and isolate characters can disguise terminal text.
pub fn is_forbidden_char(c: char) -> bool {
    (c.is_control() && c != '\n')
        || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}')
}

fn check_text(field: &str, text: &str, max_chars: usize) -> Result<(), DomainError> {
    if text.trim().is_empty() {
        return Err(invalid(format!("{field} is empty")));
    }
    if text.chars().count() > max_chars {
        return Err(invalid(format!("{field} exceeds {max_chars} characters")));
    }
    if text.chars().any(is_forbidden_char) {
        return Err(invalid(format!("{field} contains control characters")));
    }
    Ok(())
}
