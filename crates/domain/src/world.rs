//! The world aggregate. All mutation is private and happens inside
//! [`World::execute`], which works on a copy and swaps it in only on success.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::character::{Character, Identity, LifecycleStatus, Mechanics, Tier};
use crate::command::{AdjustmentSource, Command, FloorEntry, NarrativeBatch, PlayerCommand};
use crate::content::{
    self, Archetype, Disposition, Effect, FloorContent, KnobSet, Presence, SkillDef, SkillEffect,
    SkillTarget,
};
use crate::dialogue::{CheckOutcome, Conversation, choice_key};
use crate::error::DomainError;
use crate::event::DomainEvent;
use crate::geometry::{Direction, Pos};
use crate::hash::StateHash;
use crate::ids::{
    ArchetypeId, CharacterId, FactId, FactionId, ItemId, LocationId, QuestId, RequestId, Turn,
    WorldRevision,
};
use crate::item::{Inscription, Item, ItemKind, ItemLocation, Slot};
use crate::knowledge::{Fact, Party, Provenance, Relationship, Visibility};
use crate::map::{Affordance, Map, Tile};
use crate::quest::{Quest, QuestPrimitive, QuestStatus, RewardTier};
use crate::report::{FloorLog, FloorReport};
use crate::rng::{RngStream, StreamKind};
use crate::status::{StatusKind, Statuses};

/// Narrative limits enforced by the engine regardless of what the
/// narrative layer already checked.
pub mod limits {
    pub const MAX_BATCH_COMMANDS: usize = 12;
    pub const MAX_LINE: usize = 400;
    pub const MAX_PRESENTATION: usize = 800;
    /// Longest floor recap a model adjustment may carry.
    pub const MAX_RECAP: usize = 600;
    pub const MAX_RELATIONSHIP_DELTA: i8 = 3;
    /// Bounds of an authored negotiation check.
    pub const CHECK_DIFFICULTY: std::ops::RangeInclusive<u8> = 2..=30;
    pub const MAX_CHECK_MODIFIERS: usize = 6;
    pub const MAX_CHECK_MODIFIER: u8 = 6;
    /// Longest status an authored effect may set.
    pub const MAX_STATUS_TURNS: u8 = 5;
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
    /// Sponsor credits; they carry over between floors.
    #[serde(default)]
    pub credits: u32,
    /// Content key of the chosen class; `None` plays with the base
    /// statistics of `rules.toml`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub statuses: Statuses,
    /// First turn the class skill can be used again.
    #[serde(default)]
    pub skill_ready: Turn,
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

/// The sponsors' stand between floors: open from entering a floor until its
/// first turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intermission {
    /// Shop offers already bought.
    pub sold: BTreeSet<u8>,
    pub box_opened: bool,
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
    /// Negotiation checks in dialogue.
    rng_talk: RngStream,
    /// Loot boxes.
    rng_loot: RngStream,
    /// Achievements earned so far.
    #[serde(default)]
    achievements: BTreeSet<String>,
    #[serde(default)]
    intermission: Option<Intermission>,
    /// Floor-wide story flags set by dialogue effects.
    #[serde(default)]
    flags: BTreeSet<String>,
    /// Authored choices taken so far (`node#index`), for `once` choices.
    #[serde(default)]
    taken_choices: BTreeSet<String>,
    #[serde(default)]
    conversation: Option<Conversation>,
    /// The knob values the current floor was built with.
    #[serde(default)]
    knobs: KnobSet,
    /// Index of the current floor in campaign order.
    #[serde(default)]
    floor: u8,
    /// Characters of earlier floors who are not on this one, with their
    /// memories; relationships stay in `relationships`.
    #[serde(default)]
    departed: BTreeMap<CharacterId, Character>,
    /// Highest ID of an item removed with its floor; IDs are never reused.
    #[serde(default)]
    retired_item_id: u32,
    #[serde(default)]
    campaign_completed: bool,
    /// What happened on the current floor so far, for the floor report.
    #[serde(default)]
    floor_log: FloorLog,
    /// This floor as the player entered it, to start it again after a
    /// defeat. Its own `checkpoint` is always empty. Missing on a floor
    /// entered before ruleset 11.
    #[serde(default)]
    checkpoint: Option<Arc<World>>,
    /// Floors started again after a defeat, over the whole campaign.
    #[serde(default)]
    restarts: u32,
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
            .check(content::first_floor())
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
        let fc = content::first_floor();
        let spec = crate::mapgen::FloorSpec::from_layout(&fc.def.layout);
        let mut last = None;
        for attempt in 0..limits::GENESIS_ATTEMPTS {
            let floor = crate::mapgen::generate(&mut rng_map, &spec)?;
            let mut world = Self::genesis(seed, floor.map, floor.start, rng_map);
            world.knobs = knobs.clone();
            let mut tx = Tx {
                world: &mut world,
                events: Vec::new(),
            };
            match tx
                .place_floor_basics(&fc.def)
                .and_then(|()| tx.author_floor(fc))
            {
                Ok(()) => {
                    world.floor_log = FloorLog::begin(&world);
                    world.set_checkpoint();
                    return Ok((world, attempt));
                }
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
        let mut world = Self::genesis(
            seed,
            content::test_floor(),
            content::TEST_PLAYER_START,
            rng_map,
        );
        let mut tx = Tx {
            world: &mut world,
            events: Vec::new(),
        };
        // Fresh IDs on an empty world cannot overflow.
        if let Err(e) = tx.place_floor_basics(&content::first_floor().def) {
            panic!("test floor: {e}");
        }
        world.set_checkpoint();
        world
    }

    fn genesis(seed: u64, map: Map, start: Pos, rng_map: RngStream) -> Self {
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
                credits: 0,
                class: None,
                statuses: Statuses::new(),
                skill_ready: Turn::default(),
            },
            characters: BTreeMap::new(),
            factions,
            facts: BTreeMap::new(),
            relationships: Vec::new(),
            player_known_facts: BTreeSet::new(),
            committed_requests: BTreeSet::new(),
            rng_map,
            items: BTreeMap::new(),
            quests: BTreeMap::new(),
            exit_pass: content::first_floor().def.exit_pass.clone(),
            floor_completed: false,
            rng_combat: RngStream::new(seed, StreamKind::Combat),
            rng_talk: RngStream::new(seed, StreamKind::Talk),
            rng_loot: RngStream::new(seed, StreamKind::Loot),
            achievements: BTreeSet::new(),
            intermission: None,
            flags: BTreeSet::new(),
            taken_choices: BTreeSet::new(),
            conversation: None,
            knobs: KnobSet::defaults(),
            floor: 0,
            departed: BTreeMap::new(),
            retired_item_id: 0,
            floor_log: FloorLog::default(),
            campaign_completed: false,
            checkpoint: None,
            restarts: 0,
        }
    }

    /// Remember this state as the start of the floor.
    fn set_checkpoint(&mut self) {
        self.checkpoint = None;
        self.checkpoint = Some(Arc::new(self.clone()));
    }

    /// Validate and apply a command atomically. On error the world is unchanged.
    pub fn execute(&mut self, command: &Command) -> Result<Committed, DomainError> {
        let mut next = self.clone();
        let mut tx = Tx {
            world: &mut next,
            events: Vec::new(),
        };
        match command {
            Command::Player(c) => tx.player(c)?,
            Command::Narrative(b) => tx.narrative(b)?,
            Command::EnterFloor(e) => tx.enter_floor(e)?,
            Command::RestartFloor => tx.restart_floor()?,
        }
        let events = tx.events;
        next.revision = next.revision.next()?;
        let revision = next.revision;
        *self = next;
        Ok(Committed { revision, events })
    }

    // ----- read-only accessors -------------------------------------------

    /// Whether `RestartFloor` would be accepted now.
    pub fn can_restart_floor(&self) -> bool {
        self.player.is_defeated() && self.checkpoint.is_some()
    }
    /// Floors started again after a defeat, over the whole campaign.
    pub fn restarts(&self) -> u32 {
        self.restarts
    }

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
    /// The current floor is done: the player is between floors (or the
    /// campaign is over).
    pub fn is_floor_completed(&self) -> bool {
        self.floor_completed
    }
    pub fn is_campaign_completed(&self) -> bool {
        self.campaign_completed
    }
    /// The sponsors' stand, while it is open.
    pub fn intermission(&self) -> Option<&Intermission> {
        self.intermission.as_ref()
    }

    /// What the sponsor stand sells: the featured offer comes last.
    pub fn shop_offers(&self) -> Vec<&'static content::OfferDef> {
        self.floor_content().shop_offers(&self.knobs)
    }

    /// The table the floor's loot box rolls on.
    pub fn loot_table(&self) -> &'static [content::LootEntry] {
        self.floor_content().loot_table(&self.knobs)
    }

    pub fn has_achievement(&self, key: &str) -> bool {
        self.achievements.contains(key)
    }

    pub fn floor_index(&self) -> usize {
        usize::from(self.floor)
    }

    /// The current floor's index as journaled (campaign order).
    pub fn floor_number(&self) -> u8 {
        self.floor
    }

    /// Counters for the current floor (see [`FloorReport`]).
    pub fn floor_log(&self) -> &FloorLog {
        &self.floor_log
    }

    /// The report on the current floor as it stands now.
    pub fn floor_report(&self) -> FloorReport {
        FloorReport::of(self)
    }
    /// The authored content of the current floor.
    pub fn floor_content(&self) -> &'static FloorContent {
        content::floor(self.floor_index()).unwrap_or_else(content::first_floor)
    }
    /// The floor after this one, if the campaign has one.
    pub fn next_floor(&self) -> Option<&'static FloorContent> {
        content::floor(self.floor_index().saturating_add(1))
    }
    /// Characters of earlier floors who are not on this one.
    pub fn departed(&self) -> impl Iterator<Item = &Character> {
        self.departed.values()
    }
    /// A character with this content key, on this floor or departed.
    pub fn known_character_by_key(&self, key: &str) -> Option<&Character> {
        self.character_by_key(key).or_else(|| {
            self.departed
                .values()
                .find(|c| c.key.as_deref() == Some(key))
        })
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

    /// The carried item worn in `slot`, if any.
    pub fn equipped(&self, slot: Slot) -> Option<&Item> {
        self.inventory().find(|i| {
            i.equipped
                && content::item_template(&i.template).and_then(|t| t.kind.slot()) == Some(slot)
        })
    }

    /// The player's combat statistics: base values plus worn gear. A weapon
    /// replaces the base damage die.
    pub fn player_stats(&self) -> PlayerStats {
        let p = &self.player;
        let mut s = PlayerStats {
            attack_bonus: p.attack_bonus,
            armor: p.armor,
            damage_die: p.damage_die,
        };
        for item in self.inventory().filter(|i| i.equipped) {
            match content::item_template(&item.template).map(|t| t.kind) {
                Some(ItemKind::Weapon { die, attack }) => {
                    s.damage_die = die;
                    s.attack_bonus = s.attack_bonus.saturating_add(attack);
                }
                Some(ItemKind::Armor { armor }) => s.armor = s.armor.saturating_add(armor),
                Some(ItemKind::Trinket { attack, armor }) => {
                    s.attack_bonus = s.attack_bonus.saturating_add(attack);
                    s.armor = s.armor.saturating_add(armor);
                }
                _ => {}
            }
        }
        let (attack, armor) = status_mods(&self.player.statuses);
        s.attack_bonus = shift(s.attack_bonus, attack);
        s.armor = shift(s.armor, armor);
        s
    }

    /// The player could leave this floor once they reach the exit: it is
    /// not finished, they carry the pass and no boss guards the way.
    pub fn exit_open(&self) -> bool {
        !self.floor_completed && self.exit_unlocked() && self.guarding_boss().is_none()
    }

    pub fn exit_unlocked(&self) -> bool {
        self.inventory().any(|i| i.template == self.exit_pass)
    }

    /// The floor boss, while it is alive and the floor says it guards the
    /// exit.
    pub fn guarding_boss(&self) -> Option<&Character> {
        let boss = &self.floor_content().def.boss;
        if !boss.guards_exit {
            return None;
        }
        self.character_by_key(&boss.key)
            .filter(|c| c.is_alive() && c.is_hostile())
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

    /// Friendly characters never move, so they are walls wherever they
    /// stand. Hostiles only block the very next step: planning around
    /// distant moving characters makes two walkers mirror each other
    /// forever.
    fn is_free_for_walking(&self, from: Pos, p: Pos) -> bool {
        let t = self.map.tile(p);
        t.is_traversable()
            && t != Tile::Hazard
            && self
                .living_character_at(p)
                .is_none_or(|c| c.is_hostile() && !p.is_adjacent(from))
    }

    /// Hash of the canonical serialization of the whole state.
    pub fn state_hash(&self) -> Result<StateHash, DomainError> {
        let bytes = serde_json::to_vec(self).map_err(|e| DomainError::Corrupt(e.to_string()))?;
        Ok(StateHash::of_bytes(&bytes))
    }

    /// Whether everything this state refers to by content key exists in the
    /// current content. Used on upgraded saves, whose state was written
    /// against older content; lists every issue.
    pub fn check_content(&self) -> Result<(), Vec<String>> {
        let catalog = content::catalog();
        let Some(fc) = catalog.floor(usize::from(self.floor)) else {
            return Err(vec![format!("floor {} does not exist", self.floor)]);
        };
        let mut issues = self.knobs.check(fc).err().unwrap_or_default();
        let mut need = |ok: bool, what: &str, key: &str| {
            if !ok {
                issues.push(format!("unknown {what} {key:?}"));
            }
        };
        need(
            self.exit_pass == fc.def.exit_pass,
            "exit pass",
            &self.exit_pass,
        );
        for i in self.items.values() {
            need(catalog.item(&i.template).is_some(), "item", &i.template);
        }
        if let Some(c) = &self.player.class {
            need(catalog.class(c).is_some(), "class", c);
        }
        for a in &self.achievements {
            need(content::achievement(a).is_some(), "achievement", a);
        }
        for f in self.factions.values() {
            need(catalog.faction(&f.key).is_some(), "faction", &f.key);
        }
        for key in self.characters.values().filter_map(|c| c.key.as_deref()) {
            let here = fc.def.has_character(key) || fc.def.boss.key == key;
            need(here, "character on this floor", key);
        }
        for key in self.departed.values().filter_map(|c| c.key.as_deref()) {
            let known = catalog.cast_def(key).is_some()
                || catalog.floors.iter().any(|f| f.def.boss.key == key);
            need(known, "character", key);
        }
        for key in self.quests.values().filter_map(|q| q.key.as_deref()) {
            let known = catalog
                .floors
                .iter()
                .any(|f| f.def.quests.iter().any(|q| q.key == key));
            need(known, "quest", key);
        }
        if let Some(c) = &self.conversation {
            need(
                fc.dialogue_node(&c.node).is_some(),
                "dialogue node",
                &c.node,
            );
            need(
                self.characters.contains_key(&c.with),
                "conversation partner",
                &c.node,
            );
        }
        if self.map.tile(self.player.position) == crate::map::Tile::Wall {
            issues.push("the player is inside a wall".into());
        }
        if let Some(Err(at_start)) = self.checkpoint.as_ref().map(|c| c.check_content()) {
            issues.extend(at_start.into_iter().map(|i| format!("floor start: {i}")));
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }

    // ----- event application (private) -------------------------------------

    fn apply(&mut self, event: &DomainEvent) -> Result<(), DomainError> {
        self.floor_log.record(event);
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
            DomainEvent::TurnAdvanced { turn } => {
                self.turn = *turn;
                // The first turn on a floor ends its intermission.
                self.intermission = None;
            }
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
            DomainEvent::ItemPickedUp { item, .. } => {
                self.item_mut(*item)?.location = ItemLocation::Player;
            }
            DomainEvent::ItemDropped { item, at } => {
                self.item_mut(*item)?.location = ItemLocation::Floor { at: *at };
            }
            DomainEvent::ItemEquipped { item } => self.item_mut(*item)?.equipped = true,
            DomainEvent::SkillUsed { by, ready_at, .. } => match by {
                Party::Player => self.player.skill_ready = *ready_at,
                Party::Character(id) => self.character_mut(*id)?.mechanics.skill_ready = *ready_at,
            },
            DomainEvent::SkillDamage { target, damage, .. } => {
                let (hp, _) = self.vitals_mut(*target)?;
                *hp = hp.saturating_sub(*damage);
            }
            DomainEvent::Healed { party, amount } => {
                let (hp, max) = self.vitals_mut(*party)?;
                *hp = hp.saturating_add(*amount).min(max);
            }
            DomainEvent::StatusApplied {
                party,
                status,
                turns,
            } => {
                let t = self.statuses_mut(*party)?.entry(*status).or_insert(0);
                *t = (*t).max(*turns);
            }
            DomainEvent::StatusTicked {
                party,
                status,
                damage,
            } => {
                let (hp, _) = self.vitals_mut(*party)?;
                *hp = hp.saturating_sub(*damage);
                if let Some(t) = self.statuses_mut(*party)?.get_mut(status) {
                    *t = t.saturating_sub(1);
                }
            }
            DomainEvent::StatusExpired { party, status } => {
                self.statuses_mut(*party)?.remove(status);
            }
            DomainEvent::ClassChosen { class, kit } => {
                let def = content::class(class)
                    .ok_or_else(|| DomainError::Corrupt(format!("unknown class {class}")))?;
                let s = def.stats;
                let p = &mut self.player;
                p.class = Some(class.clone());
                p.max_hp = s.max_hp;
                p.hp = s.max_hp;
                p.attack_bonus = s.attack_bonus;
                p.armor = s.armor;
                p.damage_die = s.damage_die;
                for item in kit {
                    if self.items.insert(item.id, item.clone()).is_some() {
                        return Err(DomainError::Corrupt("duplicate kit item".into()));
                    }
                }
            }
            DomainEvent::ItemUnequipped { item } => self.item_mut(*item)?.equipped = false,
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
            DomainEvent::CreditsGained { total, .. } => self.player.credits = *total,
            DomainEvent::AchievementEarned { achievement } => {
                self.achievements.insert(achievement.clone());
            }
            DomainEvent::ItemBought { offer, item, price } => {
                self.player.credits = self
                    .player
                    .credits
                    .checked_sub(*price)
                    .ok_or(DomainError::Overflow("credits"))?;
                self.intermission_mut()?.sold.insert(*offer);
                self.insert_item(item)?;
            }
            DomainEvent::LootBoxOpened { item, .. } => {
                self.intermission_mut()?.box_opened = true;
                if let Some(item) = item {
                    self.insert_item(item)?;
                }
            }
            DomainEvent::QuestOffered { quest, item } => {
                if item
                    .as_ref()
                    .is_some_and(|i| self.items.contains_key(&i.id))
                    || self.quests.contains_key(&quest.id)
                {
                    return Err(DomainError::Corrupt("duplicate quest or item".into()));
                }
                if let Some(item) = item {
                    self.items.insert(item.id, item.clone());
                }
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
            DomainEvent::QuestExpired { quest } => {
                self.set_quest_status(*quest, QuestStatus::Expired)?;
            }
            DomainEvent::FloorLeft {
                items, characters, ..
            } => {
                for id in items {
                    self.items.remove(id);
                    self.retired_item_id = self.retired_item_id.max(id.get());
                }
                for id in characters {
                    let c = self
                        .characters
                        .remove(id)
                        .ok_or(DomainError::UnknownCharacter(*id))?;
                    self.departed.insert(*id, c);
                }
                self.conversation = None;
            }
            DomainEvent::FloorEntered {
                index,
                knobs,
                source,
                ..
            } => {
                let fc = content::floor(usize::from(*index))
                    .ok_or_else(|| DomainError::Corrupt(format!("no floor {index}")))?;
                if let AdjustmentSource::Model { request } = source {
                    self.committed_requests.insert(request.clone());
                }
                self.floor = *index;
                self.knobs = knobs.clone();
                // A new floor starts clean.
                self.player.statuses.clear();
                self.exit_pass = fc.def.exit_pass.clone();
                self.floor_completed = false;
                self.intermission = (fc.def.shop.is_some() || fc.def.loot_box.is_some())
                    .then(Intermission::default);
            }
            DomainEvent::CharacterReturned { id, at } => {
                let mut c = self
                    .departed
                    .remove(id)
                    .ok_or(DomainError::UnknownCharacter(*id))?;
                c.position = *at;
                self.characters.insert(*id, c);
            }
            DomainEvent::FloorRestarted { restarts, .. } => {
                let start = self.checkpoint.clone().ok_or(DomainError::NoCheckpoint)?;
                let mut world = World::clone(&start);
                // What must not go back: the journal position, the requests
                // already used, and the fight dice, so that the same moves
                // do not lose the same fight. Loot and negotiation rolls do
                // go back: dying is not a way to roll them again.
                world.revision = self.revision;
                world.committed_requests = std::mem::take(&mut self.committed_requests);
                world.rng_combat = self.rng_combat.clone();
                world.restarts = *restarts;
                world.checkpoint = Some(start);
                *self = world;
            }
            DomainEvent::CampaignCompleted => self.campaign_completed = true,
            DomainEvent::CharacterTurnedHostile { id } => {
                self.character_mut(*id)?.mechanics.policy =
                    crate::character::ActionPolicy::HostileMelee;
            }
            DomainEvent::CharacterStoodDown { id } => {
                self.character_mut(*id)?.mechanics.policy = crate::character::ActionPolicy::Passive;
            }
            DomainEvent::CheckRolled { .. } => {}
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

    fn intermission_mut(&mut self) -> Result<&mut Intermission, DomainError> {
        self.intermission
            .as_mut()
            .ok_or(DomainError::IntermissionOver)
    }

    fn insert_item(&mut self, item: &Item) -> Result<(), DomainError> {
        if self.items.contains_key(&item.id) {
            return Err(DomainError::Corrupt("duplicate item".into()));
        }
        self.items.insert(item.id, item.clone());
        Ok(())
    }

    fn item_mut(&mut self, id: ItemId) -> Result<&mut Item, DomainError> {
        self.items
            .get_mut(&id)
            .ok_or_else(|| DomainError::Corrupt(format!("unknown item {id}")))
    }

    /// The next character ID; IDs of departed characters stay taken.
    fn next_character_id(&self) -> Result<CharacterId, DomainError> {
        let here = self.characters.last_key_value().map_or(0, |(k, _)| k.get());
        let gone = self.departed.last_key_value().map_or(0, |(k, _)| k.get());
        here.max(gone)
            .checked_add(1)
            .map(CharacterId::new)
            .ok_or(DomainError::Overflow("character id"))
    }

    /// Current and maximum hit points of a party.
    fn vitals_mut(&mut self, party: Party) -> Result<(&mut u16, u16), DomainError> {
        Ok(match party {
            Party::Player => (&mut self.player.hp, self.player.max_hp),
            Party::Character(id) => {
                let m = &mut self.character_mut(id)?.mechanics;
                let max = m.max_hp;
                (&mut m.hp, max)
            }
        })
    }

    fn statuses_mut(&mut self, party: Party) -> Result<&mut Statuses, DomainError> {
        Ok(match party {
            Party::Player => &mut self.player.statuses,
            Party::Character(id) => &mut self.character_mut(id)?.mechanics.statuses,
        })
    }

    /// A party's active statuses (empty for an unknown character).
    pub fn statuses(&self, party: Party) -> &Statuses {
        static NONE: Statuses = Statuses::new();
        match party {
            Party::Player => &self.player.statuses,
            Party::Character(id) => self.character(id).map_or(&NONE, |c| &c.mechanics.statuses),
        }
    }

    /// Turns until the player's class skill is ready (0 = ready).
    pub fn skill_cooldown(&self) -> u64 {
        self.player
            .skill_ready
            .get()
            .saturating_sub(self.turn.get())
    }

    /// The next item ID; IDs of items left on earlier floors stay taken.
    fn next_item_id(&self) -> Result<ItemId, DomainError> {
        let here = self.items.last_key_value().map_or(0, |(k, _)| k.get());
        here.max(self.retired_item_id)
            .checked_add(1)
            .map(ItemId::new)
            .ok_or(DomainError::Overflow("item id"))
    }

    fn character_mut(&mut self, id: CharacterId) -> Result<&mut Character, DomainError> {
        self.characters
            .get_mut(&id)
            .ok_or(DomainError::UnknownCharacter(id))
    }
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
        statuses: Statuses::new(),
        skill_ready: Turn::default(),
    }
}

fn next_key<K: Copy + Ord>(map: &BTreeMap<K, impl Sized>, get: impl Fn(K) -> u32) -> Option<u32> {
    map.last_key_value()
        .map_or(Some(1), |(k, _)| get(*k).checked_add(1))
}

/// An in-progress transaction over a scratch copy of the world.
struct Tx<'w> {
    world: &'w mut World,
    events: Vec<DomainEvent>,
}

/// What an authored quest asks, as placed on this floor.
#[derive(Debug, Clone, Copy)]
enum QuestTask<'a> {
    Retrieve { item: &'a str, location: LocationId },
    Negotiate { with: CharacterId },
    Investigate { fact: FactId },
}

/// Attack and armor changes from statuses.
fn status_mods(statuses: &Statuses) -> (i16, i16) {
    let r = content::rules().statuses;
    let (mut attack, mut armor) = (0i16, 0i16);
    for s in statuses.keys() {
        match s {
            StatusKind::Hyped => attack += i16::from(r.hyped_attack),
            StatusKind::Shielded => armor += i16::from(r.shielded_armor),
            StatusKind::Exposed => armor -= i16::from(r.exposed_armor),
            StatusKind::Stunned | StatusKind::Bleeding => {}
        }
    }
    (attack, armor)
}

fn shift(base: u8, by: i16) -> u8 {
    u8::try_from((i16::from(base) + by).clamp(0, i16::from(u8::MAX))).unwrap_or(0)
}

/// The player's effective combat statistics (see [`World::player_stats`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayerStats {
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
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
        if self.world.campaign_completed {
            return Err(DomainError::CampaignCompleted);
        }
        if self.world.floor_completed {
            return Err(DomainError::FloorCompleted);
        }
        // Conversations take no game time and hold the player until left.
        match command {
            PlayerCommand::Choose { option } => return self.choose(*option),
            PlayerCommand::Leave => return self.leave(),
            PlayerCommand::ChooseClass { class } => return self.choose_class(class),
            PlayerCommand::Buy { offer } => return self.buy(*offer),
            PlayerCommand::OpenLootBox => return self.open_loot_box(),
            _ if self.world.conversation.is_some() => return Err(DomainError::InConversation),
            PlayerCommand::Wait => {}
            _ if self
                .world
                .player
                .statuses
                .contains_key(&StatusKind::Stunned) =>
            {
                return Err(DomainError::Stunned);
            }
            _ => {}
        }
        match command {
            PlayerCommand::Choose { .. }
            | PlayerCommand::Leave
            | PlayerCommand::ChooseClass { .. }
            | PlayerCommand::Buy { .. }
            | PlayerCommand::OpenLootBox => {}
            PlayerCommand::Move { dir } => self.player_move(*dir)?,
            PlayerCommand::Wait => self.emit(DomainEvent::PlayerWaited)?,
            PlayerCommand::Talk { target } => self.talk(*target)?,
            PlayerCommand::PickUp => self.pick_up()?,
            PlayerCommand::Drop { item } => {
                self.carried(*item)?;
                self.take_off(*item)?;
                let at = self.world.player.position;
                self.emit(DomainEvent::ItemDropped { item: *item, at })?;
            }
            PlayerCommand::Use { item } => self.use_item(*item)?,
            PlayerCommand::Give { item, to } => self.hand_over(*item, *to)?,
            PlayerCommand::Equip { item } => self.equip(*item)?,
            PlayerCommand::UseSkill { target } => self.player_skill(*target)?,
            PlayerCommand::Unequip { item } => {
                if !self.carried(*item)?.equipped {
                    return Err(DomainError::NotEquipped);
                }
                self.take_off(*item)?;
            }
            PlayerCommand::Descend => {
                // Leaving ends the floor: no enemy phase afterwards.
                self.descend()?;
                let turn = self.world.turn.next()?;
                return self.emit(DomainEvent::TurnAdvanced { turn });
            }
        }
        self.enemy_phase()?;
        self.tick_statuses()?;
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

    /// Pick a class before anything else has happened: it sets the base
    /// statistics and hands over the kit (the first piece of gear for each
    /// slot is worn). Takes no game time.
    fn choose_class(&mut self, key: &str) -> Result<(), DomainError> {
        let w = &self.world;
        if w.player.class.is_some() || w.turn != Turn::default() || w.floor != 0 {
            return Err(DomainError::ClassLocked);
        }
        let class = content::class(key).ok_or_else(|| DomainError::UnknownClass(key.to_owned()))?;
        let mut next = w.next_item_id()?.get();
        let mut worn = BTreeSet::new();
        let mut kit = Vec::with_capacity(class.kit.len());
        for template in &class.kit {
            let slot = content::item_template(template).and_then(|t| t.kind.slot());
            kit.push(Item {
                id: ItemId::new(next),
                template: template.clone(),
                location: ItemLocation::Player,
                inscription: None,
                equipped: slot.is_some_and(|s| worn.insert(s)),
            });
            next = next
                .checked_add(1)
                .ok_or(DomainError::Overflow("item id"))?;
        }
        self.emit(DomainEvent::ClassChosen {
            class: key.to_owned(),
            kit,
        })
    }

    fn equip(&mut self, item: ItemId) -> Result<(), DomainError> {
        let it = self.carried(item)?;
        if it.equipped {
            return Ok(());
        }
        let slot = content::item_template(&it.template)
            .and_then(|t| t.kind.slot())
            .ok_or(DomainError::NotEquippable)?;
        if let Some(worn) = self.world.equipped(slot).map(|i| i.id) {
            self.emit(DomainEvent::ItemUnequipped { item: worn })?;
        }
        self.emit(DomainEvent::ItemEquipped { item })
    }

    /// Unequip `item` if it is worn (before it leaves the inventory).
    fn take_off(&mut self, item: ItemId) -> Result<(), DomainError> {
        if self.world.item(item).is_some_and(|i| i.equipped) {
            self.emit(DomainEvent::ItemUnequipped { item })?;
        }
        Ok(())
    }

    /// The player's plain "give". What a quest item means is decided in
    /// dialogue: handed over silently it would skip that choice, or be
    /// lost for good.
    fn hand_over(&mut self, item: ItemId, to: CharacterId) -> Result<(), DomainError> {
        let template = &self.carried(item)?.template;
        if content::item_template(template).is_some_and(|t| t.quest_target) {
            return Err(DomainError::NeedsTalk);
        }
        self.give(item, to)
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
        self.take_off(item)?;
        self.emit(DomainEvent::ItemGiven { item, to })?;
        self.remember(to, &format!("received:{template}"))?;
        let completed: Vec<(QuestId, RewardTier)> = self
            .world
            .quests
            .values()
            .filter(|q| q.status == QuestStatus::Active && q.giver == to)
            .filter(
                |q| matches!(q.primitive, QuestPrimitive::Retrieve { item: i, .. } if i == item),
            )
            .map(|q| (q.id, q.reward))
            .collect();
        for (quest, reward) in completed {
            self.complete_quest(quest, reward)?;
        }
        Ok(())
    }

    fn complete_quest(&mut self, quest: QuestId, reward: RewardTier) -> Result<(), DomainError> {
        self.emit(DomainEvent::QuestCompleted { quest })?;
        self.gain_xp(reward.xp())?;
        self.gain_credits(content::rules().credits.quest(reward))
    }

    /// Nothing happens for 0 credits.
    fn gain_credits(&mut self, amount: u32) -> Result<(), DomainError> {
        if amount == 0 {
            return Ok(());
        }
        let total = self
            .world
            .player
            .credits
            .checked_add(amount)
            .ok_or(DomainError::Overflow("credits"))?;
        self.emit(DomainEvent::CreditsGained { amount, total })
    }

    // ----- intermission ----------------------------------------------------

    fn buy(&mut self, offer: u8) -> Result<(), DomainError> {
        let w = &*self.world;
        let stand = w
            .intermission
            .as_ref()
            .ok_or(DomainError::IntermissionOver)?;
        let def = *w
            .shop_offers()
            .get(usize::from(offer))
            .ok_or(DomainError::NoSuchOffer(offer))?;
        if stand.sold.contains(&offer) {
            return Err(DomainError::SoldOut);
        }
        let credits = w.player.credits;
        if credits < def.price {
            return Err(DomainError::NotEnoughCredits {
                price: def.price,
                credits,
            });
        }
        if w.inventory().count() >= content::rules().limits.inventory_capacity {
            return Err(DomainError::InventoryFull);
        }
        self.emit(DomainEvent::ItemBought {
            offer,
            item: Item {
                id: w.next_item_id()?,
                template: def.item.clone(),
                location: ItemLocation::Player,
                inscription: None,
                equipped: false,
            },
            price: def.price,
        })
    }

    fn open_loot_box(&mut self) -> Result<(), DomainError> {
        let stand = self
            .world
            .intermission
            .as_ref()
            .ok_or(DomainError::IntermissionOver)?;
        if stand.box_opened || self.world.floor_content().def.loot_box.is_none() {
            return Err(DomainError::NoLootBox);
        }
        let roll = self.world.rng_loot.die(100);
        let prize = content::LootEntry::pick(self.world.loot_table(), roll)
            .cloned()
            .ok_or_else(|| DomainError::Corrupt(format!("no loot prize for {roll}")))?;
        let full = self.world.inventory().count() >= content::rules().limits.inventory_capacity;
        let item = match &prize.item {
            Some(template) => Some(Item {
                id: self.world.next_item_id()?,
                template: template.clone(),
                // A prize is never lost to full pockets.
                location: if full {
                    ItemLocation::Floor {
                        at: self.world.player.position,
                    }
                } else {
                    ItemLocation::Player
                },
                inscription: None,
                equipped: false,
            }),
            None => None,
        };
        self.emit(DomainEvent::LootBoxOpened { roll, item })?;
        self.gain_credits(prize.credits)
    }

    /// On leaving a floor: the achievements its final report earns.
    fn award_achievements(&mut self) -> Result<(), DomainError> {
        let report = self.world.floor_report();
        for a in &self.world.floor_content().def.achievements {
            if !self.world.has_achievement(&a.key) && report.achievements.contains(&a.key) {
                self.emit(DomainEvent::AchievementEarned {
                    achievement: a.key.clone(),
                })?;
                self.gain_credits(a.credits)?;
            }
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
        if let Some(boss) = self.world.guarding_boss() {
            return Err(DomainError::ExitLocked(format!(
                "{} is still operational",
                boss.identity.name
            )));
        }
        self.emit(DomainEvent::FloorCompleted)?;
        self.award_achievements()?;
        if self.world.next_floor().is_none() {
            self.emit(DomainEvent::CampaignCompleted)?;
        }
        Ok(())
    }

    fn talk(&mut self, target: CharacterId) -> Result<(), DomainError> {
        let c = self
            .world
            .character(target)
            .ok_or(DomainError::UnknownCharacter(target))?;
        if !c.is_alive() {
            return Err(DomainError::NotAlive(target));
        }
        // A hostile only talks if authored to talk while hostile.
        if c.is_hostile() && !self.world.will_talk(c) {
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
        let (_, def) = self
            .world
            .floor_content()
            .dialogue_node(node)
            .ok_or_else(|| DomainError::Corrupt(format!("unknown dialogue node {node}")))?;
        self.emit(DomainEvent::DialogueNodeEntered {
            with,
            node: def.key.clone(),
        })?;
        let line = self.world.node_line(def).into_owned();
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
        let was_hostile = speaker.is_hostile();
        let odds = def
            .check
            .as_ref()
            .map(|c| self.world.check_odds(speaker, c));
        self.emit(DomainEvent::DialogueChoiceMade {
            with,
            node: node.key.clone(),
            choice,
            text: def.text.clone(),
        })?;
        let (effects, next) = match (&def.check, odds) {
            (Some(check), Some(odds)) => {
                let roll = self.world.rng_talk.die(20);
                let outcome = odds.outcome(roll);
                self.emit(DomainEvent::CheckRolled {
                    with,
                    roll,
                    bonus: odds.bonus,
                    difficulty: check.difficulty,
                    outcome,
                })?;
                let o = match outcome {
                    CheckOutcome::Success => &check.success,
                    CheckOutcome::Partial => check.partial.as_ref().unwrap_or(&check.fail),
                    CheckOutcome::Fail => &check.fail,
                };
                (o.effects.as_slice(), o.next.as_ref())
            }
            _ => (def.effects.as_slice(), def.next.as_ref()),
        };
        for effect in effects {
            self.dialogue_effect(with, effect)?;
        }
        // A speaker that turned on the player, stood down or died says no
        // more.
        let carries_on = self
            .world
            .character(with)
            .is_some_and(|c| c.is_alive() && c.is_hostile() == was_hostile);
        match next {
            Some(next) if carries_on => self.enter_node(with, next),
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
                let q = self
                    .world
                    .quest(quest)
                    .ok_or_else(|| DomainError::Corrupt(format!("no quest {key}")))?;
                match q.primitive {
                    QuestPrimitive::Retrieve { item, .. } => self.give(item, with),
                    QuestPrimitive::Negotiate { .. } | QuestPrimitive::Investigate { .. } => {
                        let reward = q.reward;
                        self.complete_quest(quest, reward)
                    }
                }
            }
            Effect::FailQuest(key) => {
                let quest = quest_id(self.world, key)?;
                self.emit(DomainEvent::QuestFailed { quest })
            }
            Effect::GiveItem(template) => {
                let id = self.world.next_item_id()?;
                let full =
                    self.world.inventory().count() >= content::rules().limits.inventory_capacity;
                let location = if full {
                    ItemLocation::Floor {
                        at: self.world.player.position,
                    }
                } else {
                    ItemLocation::Player
                };
                self.emit(DomainEvent::ItemReceived {
                    item: Item {
                        id,
                        template: template.clone(),
                        location,
                        inscription: None,
                        equipped: false,
                    },
                    from: with,
                })
            }
            Effect::GiveKnobItem(knob) => {
                let template = self
                    .world
                    .floor_content()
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
            Effect::StandDown => {
                self.emit(DomainEvent::CharacterStoodDown { id: with })?;
                // Standing down ends the fight, and its lingering effects.
                let statuses: Vec<StatusKind> = self
                    .world
                    .statuses(Party::Character(with))
                    .keys()
                    .copied()
                    .collect();
                for status in statuses {
                    self.emit(DomainEvent::StatusExpired {
                        party: Party::Character(with),
                        status,
                    })?;
                }
                Ok(())
            }
            Effect::Status(status, turns) => self.emit(DomainEvent::StatusApplied {
                party: Party::Character(with),
                status: *status,
                turns: *turns,
            }),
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
            Party::Player => {
                let s = self.world.player_stats();
                CombatStats {
                    attack_bonus: s.attack_bonus,
                    armor: s.armor,
                    damage_die: s.damage_die,
                }
            }
            Party::Character(id) => {
                let m = &self
                    .world
                    .character(id)
                    .ok_or(DomainError::UnknownCharacter(id))?
                    .mechanics;
                let (attack, armor) = status_mods(&m.statuses);
                CombatStats {
                    attack_bonus: shift(m.attack_bonus, attack),
                    armor: shift(m.armor, armor),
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
        self.check_down(attacker, target)
    }

    /// After damage to `target`: defeat or death, and XP for a kill by the
    /// player.
    fn check_down(&mut self, attacker: Party, target: Party) -> Result<(), DomainError> {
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
                    let (xp, bounty) = self
                        .world
                        .character(id)
                        .and_then(|c| content::archetype(c.archetype.as_str()))
                        .map_or((0, 0), |a| (a.xp, a.credits));
                    self.gain_xp(xp)?;
                    self.gain_credits(bounty)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    // ----- skills and statuses ---------------------------------------------

    fn player_skill(&mut self, target: Option<CharacterId>) -> Result<(), DomainError> {
        let skill = self
            .world
            .player
            .class
            .as_deref()
            .and_then(content::class)
            .and_then(|c| content::skill(&c.skill))
            .ok_or(DomainError::NoSkill)?;
        let wait = self.world.skill_cooldown();
        if wait > 0 {
            return Err(DomainError::SkillCoolingDown(wait));
        }
        let foe = match (skill.target, target) {
            (SkillTarget::User, None) => None,
            (SkillTarget::User, Some(_)) => return Err(DomainError::NoTargetNeeded),
            (SkillTarget::Foe, None) => return Err(DomainError::NeedsTarget),
            (SkillTarget::Foe, Some(id)) => {
                let c = self
                    .world
                    .character(id)
                    .ok_or(DomainError::UnknownCharacter(id))?;
                if !c.is_alive() {
                    return Err(DomainError::NotAlive(id));
                }
                if !c.is_hostile() {
                    return Err(DomainError::NotHostile(id));
                }
                if !c.position.is_adjacent(self.world.player.position) {
                    return Err(DomainError::NotAdjacent(id));
                }
                Some(Party::Character(id))
            }
        };
        self.use_skill(Party::Player, skill, foe)
    }

    fn position_of(&self, party: Party) -> Option<Pos> {
        match party {
            Party::Player => Some(self.world.player.position),
            Party::Character(id) => self.world.character(id).map(|c| c.position),
        }
    }

    fn is_down(&self, party: Party) -> bool {
        match party {
            Party::Player => self.world.player.is_defeated(),
            Party::Character(id) => self.world.character(id).is_none_or(|c| !c.is_alive()),
        }
    }

    /// Use `skill` as `by` against `foe` (validated by the caller): start
    /// the cooldown, then apply the effects in order. Effects on a foe that
    /// went down stop.
    fn use_skill(
        &mut self,
        by: Party,
        skill: &SkillDef,
        foe: Option<Party>,
    ) -> Result<(), DomainError> {
        let ready_at = Turn::new(
            self.world
                .turn
                .get()
                .checked_add(u64::from(skill.cooldown))
                .ok_or(DomainError::Overflow("turn"))?,
        );
        self.emit(DomainEvent::SkillUsed {
            by,
            skill: skill.key.clone(),
            target: foe,
            ready_at,
        })?;
        for effect in &skill.effects {
            if self.is_down(by) {
                break;
            }
            match *effect {
                SkillEffect::Damage { die } => {
                    let Some(target) = foe.filter(|f| !self.is_down(*f)) else {
                        continue;
                    };
                    let damage = u16::from(self.world.rng_combat.die(die));
                    self.emit(DomainEvent::SkillDamage { by, target, damage })?;
                    self.check_down(by, target)?;
                }
                SkillEffect::Heal { amount } => {
                    let (hp, max) = match by {
                        Party::Player => (self.world.player.hp, self.world.player.max_hp),
                        Party::Character(id) => self
                            .world
                            .character(id)
                            .map_or((0, 0), |c| (c.mechanics.hp, c.mechanics.max_hp)),
                    };
                    let amount = amount.min(max.saturating_sub(hp));
                    self.emit(DomainEvent::Healed { party: by, amount })?;
                }
                SkillEffect::Status { status, turns, on } => {
                    let party = match on {
                        SkillTarget::User => Some(by),
                        SkillTarget::Foe => foe,
                    };
                    if let Some(party) = party.filter(|p| !self.is_down(*p)) {
                        self.emit(DomainEvent::StatusApplied {
                            party,
                            status,
                            turns,
                        })?;
                    }
                }
                SkillEffect::Push => {
                    let Some(target) = foe.filter(|f| !self.is_down(*f)) else {
                        continue;
                    };
                    self.push(by, target)?;
                }
            }
        }
        Ok(())
    }

    /// Move `target` one step straight away from `by`, onto a free,
    /// walkable, non-hazard cell; otherwise nothing happens.
    fn push(&mut self, by: Party, target: Party) -> Result<(), DomainError> {
        let (Some(from), Some(at)) = (self.position_of(by), self.position_of(target)) else {
            return Ok(());
        };
        let Some(dir) = Direction::ALL
            .into_iter()
            .find(|d| from.step(*d) == Some(at))
        else {
            return Ok(());
        };
        let Some(to) = at.step(dir) else {
            return Ok(());
        };
        let tile = self.world.map.tile(to);
        let free = tile.is_walkable()
            && tile != Tile::Hazard
            && self.world.living_character_at(to).is_none()
            && self.world.player.position != to;
        if !free {
            return Ok(());
        }
        match target {
            Party::Player => self.emit(DomainEvent::PlayerMoved { from: at, to }),
            Party::Character(id) => self.emit(DomainEvent::CharacterMoved { id, from: at, to }),
        }
    }

    /// End of turn: every status ticks once (bleeding hurts), and those that
    /// ran out expire. The player first, then characters in ID order.
    fn tick_statuses(&mut self) -> Result<(), DomainError> {
        if self.world.player.is_defeated() {
            return Ok(());
        }
        let mut parties = vec![Party::Player];
        parties.extend(
            self.world
                .characters
                .values()
                .filter(|c| c.is_alive() && !c.mechanics.statuses.is_empty())
                .map(|c| Party::Character(c.id)),
        );
        let bleed = content::rules().statuses.bleeding_damage;
        for party in parties {
            let active: Vec<StatusKind> = self.world.statuses(party).keys().copied().collect();
            for status in active {
                if self.is_down(party) {
                    break;
                }
                let damage = if status == StatusKind::Bleeding {
                    bleed
                } else {
                    0
                };
                self.emit(DomainEvent::StatusTicked {
                    party,
                    status,
                    damage,
                })?;
                if self.world.statuses(party).get(&status) == Some(&0) {
                    self.emit(DomainEvent::StatusExpired { party, status })?;
                }
                if damage > 0 {
                    // Bleeding a hostile out counts as the player's kill.
                    self.check_down(Party::Player, party)?;
                }
            }
        }
        Ok(())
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
            if me.mechanics.statuses.contains_key(&StatusKind::Stunned) {
                continue;
            }
            let ready = me.mechanics.skill_ready <= self.world.turn;
            let skill = content::archetype(me.archetype.as_str())
                .and_then(|a| a.skill.as_deref())
                .and_then(content::skill)
                .filter(|_| ready);
            let here = me.position;
            let target = self.world.player.position;
            if here.is_adjacent(target) {
                match skill {
                    Some(s) => self.use_skill(Party::Character(id), s, Some(Party::Player))?,
                    None => self.attack(Party::Character(id), Party::Player)?,
                }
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
        // No narrative command exists until M3 adds the floor adjustment.
        if let Some(command) = batch.commands.first() {
            match *command {}
        }
        self.emit(DomainEvent::NarrativePresented {
            request: batch.request_id.clone(),
            text: batch.presentation.clone(),
        })
    }

    // ----- floors ---------------------------------------------------------

    /// Move to the next floor: leave this one, then build the next with
    /// the entry's knob values. A layout that cannot hold the floor is
    /// discarded and the map stream continues, as at genesis.
    fn enter_floor(&mut self, entry: &FloorEntry) -> Result<(), DomainError> {
        if self.world.player.is_defeated() {
            return Err(DomainError::PlayerDefeated);
        }
        if self.world.campaign_completed {
            return Err(DomainError::CampaignCompleted);
        }
        if !self.world.floor_completed {
            return Err(DomainError::NotBetweenFloors);
        }
        let index = self
            .world
            .floor
            .checked_add(1)
            .ok_or(DomainError::Overflow("floor"))?;
        let fc = content::floor(usize::from(index)).ok_or(DomainError::NotBetweenFloors)?;
        if entry.floor != fc.key {
            return Err(DomainError::WrongFloor {
                expected: fc.key.clone(),
                found: entry.floor.clone(),
            });
        }
        entry
            .knobs
            .check(fc)
            .map_err(|issues| DomainError::InvalidKnobs(issues.join("; ")))?;
        match (&entry.source, &entry.recap) {
            (AdjustmentSource::Model { request }, recap) => {
                if self.world.committed_requests.contains(request) {
                    return Err(DomainError::DuplicateRequest(request.clone()));
                }
                if let Some(text) = recap {
                    check_text("recap", text, limits::MAX_RECAP)?;
                }
            }
            // Only a model writes a recap; fallback output is never
            // dressed up as generated text.
            (_, Some(_)) => return Err(invalid("a recap needs a model adjustment")),
            (_, None) => {}
        }
        self.leave_floor()?;
        let mut last = None;
        for _ in 0..limits::GENESIS_ATTEMPTS {
            let mut trial = self.world.clone();
            let (result, events) = {
                let mut tx = Tx {
                    world: &mut trial,
                    events: Vec::new(),
                };
                let result = tx.build_floor(index, fc, entry);
                (result, tx.events)
            };
            match result {
                Ok(()) => {
                    *self.world = trial;
                    self.events.extend(events);
                    return Ok(());
                }
                Err(e) => {
                    self.world.rng_map = trial.rng_map;
                    last = Some(e);
                }
            }
        }
        Err(last.unwrap_or_else(|| DomainError::Corrupt("no floor attempt".into())))
    }

    /// Unfinished quests expire; everything not carried stays behind (and
    /// so do the exit pass and quest items); every character departs.
    fn leave_floor(&mut self) -> Result<(), DomainError> {
        let open: Vec<QuestId> = self
            .world
            .quests
            .values()
            .filter(|q| matches!(q.status, QuestStatus::Available | QuestStatus::Active))
            .map(|q| q.id)
            .collect();
        for quest in open {
            self.emit(DomainEvent::QuestExpired { quest })?;
        }
        let pass = self.world.exit_pass.as_str();
        let keeps = |i: &Item| {
            i.location == ItemLocation::Player
                && i.template != pass
                && !content::item_template(&i.template).is_some_and(|t| t.quest_target)
        };
        let items = self
            .world
            .items
            .values()
            .filter(|i| !keeps(i))
            .map(|i| i.id)
            .collect();
        let characters = self.world.characters.keys().copied().collect();
        let floor = self.world.floor_content().key.clone();
        self.emit(DomainEvent::FloorLeft {
            floor,
            items,
            characters,
        })
    }

    /// Generate the layout from the map stream, restore the player for the
    /// new floor and author it.
    fn build_floor(
        &mut self,
        index: u8,
        fc: &'static FloorContent,
        entry: &FloorEntry,
    ) -> Result<(), DomainError> {
        let spec = crate::mapgen::FloorSpec::from_layout(&fc.def.layout);
        let generated = crate::mapgen::generate(&mut self.world.rng_map, &spec)?;
        self.world.map = generated.map;
        self.world.player.position = generated.start;
        // Contestants are patched up between floors.
        self.world.player.hp = self.world.player.max_hp;
        self.emit(DomainEvent::FloorEntered {
            floor: fc.key.clone(),
            index,
            knobs: entry.knobs.clone(),
            source: entry.source.clone(),
            recap: entry.recap.clone(),
        })?;
        self.place_floor_basics(&fc.def)?;
        self.author_floor(fc)?;
        self.world.floor_log = FloorLog::begin(self.world);
        self.world.set_checkpoint();
        Ok(())
    }

    /// After a defeat, put the floor back as the player entered it.
    fn restart_floor(&mut self) -> Result<(), DomainError> {
        if !self.world.player.is_defeated() {
            return Err(DomainError::NotDefeated);
        }
        let restarts = self
            .world
            .restarts
            .checked_add(1)
            .ok_or(DomainError::Overflow("restarts"))?;
        self.emit(DomainEvent::FloorRestarted {
            index: self.world.floor,
            restarts,
        })
    }

    /// The floor's generic enemy, its exit pass and its loose items, placed
    /// from the map stream. Part of building the floor, not separate events.
    fn place_floor_basics(&mut self, def: &content::FloorDef) -> Result<(), DomainError> {
        let w = &mut *self.world;
        let spawn_cells = w
            .map
            .location_by_affordance(def.enemy_spawn)
            .map(|l| w.map.floor_cells(l.id))
            .unwrap_or_default();
        if let (Some(enemy), Ok(len)) = (
            content::archetype(&def.enemy),
            u32::try_from(spawn_cells.len()),
        ) {
            let pick = usize::try_from(w.rng_map.below(len.max(1))).unwrap_or(0);
            if let Some(&position) = spawn_cells.get(pick) {
                let id = w.next_character_id()?;
                w.characters.insert(
                    id,
                    Character {
                        id,
                        key: None,
                        archetype: ArchetypeId::new(enemy.key.as_str()),
                        tier: Tier::Generic,
                        status: LifecycleStatus::Alive,
                        profile_revision: 1,
                        identity: Identity {
                            name: enemy.label.to_owned(),
                            species: enemy.species.to_owned(),
                            appearance: enemy.appearance.to_owned(),
                            voice: String::new(),
                        },
                        psychology: None,
                        mechanics: mechanics_from(enemy),
                        faction: None,
                        position,
                        interactions: 0,
                        memories: BTreeSet::new(),
                    },
                );
            }
        }
        // Distinct random cells outside the lobby and checkpoint.
        let start = w.player.position;
        let mut cells: Vec<Pos> = w
            .map
            .locations()
            .iter()
            .filter(|l| !matches!(l.affordance, Affordance::Lobby | Affordance::Checkpoint))
            .flat_map(|l| w.map.floor_cells(l.id))
            .filter(|p| *p != start && w.living_character_at(*p).is_none())
            .collect();
        for template in std::iter::once(&def.exit_pass).chain(&def.genesis_items) {
            let Ok(len) = u32::try_from(cells.len()) else {
                break;
            };
            if len == 0 {
                break;
            }
            let at = cells.swap_remove(usize::try_from(w.rng_map.below(len)).unwrap_or(0));
            let id = w.next_item_id()?;
            w.items.insert(
                id,
                Item {
                    id,
                    template: template.to_owned(),
                    location: ItemLocation::Floor { at },
                    inscription: None,
                    equipped: false,
                },
            );
        }
        Ok(())
    }

    /// Place the floor's authored boss, cast, returning characters,
    /// secrets, clues and quests. Content validation guarantees the
    /// references, and placement keeps the floor solvable or fails.
    fn author_floor(&mut self, fc: &'static FloorContent) -> Result<(), DomainError> {
        let floor = &fc.def;
        let provenance = Provenance {
            revision: self.world.revision,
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
        let knobs = self.world.knobs.clone();
        if let Some(m) = fc.boss_modifier(&knobs) {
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
            let location = match fc.presence(&knobs, &c.key) {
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

        for r in &floor.returning {
            let location = match fc.presence(&knobs, &r.key) {
                Presence::Absent => continue,
                Presence::Present => room(self.world, r.room)?,
                Presence::Room(elsewhere) => room(self.world, elsewhere)?,
            };
            let earlier = self
                .world
                .departed
                .values()
                .find(|c| c.key.as_deref() == Some(r.key.as_str()))
                .map(|c| (c.id, c.is_alive(), c.is_hostile()));
            match earlier {
                // The dead stay dead.
                Some((_, false, _)) => {}
                Some((id, true, hostile)) => {
                    let at = self.authored_cell(location, hostile)?;
                    self.emit(DomainEvent::CharacterReturned { id, at })?;
                }
                // Never placed before (absent on earlier floors): introduce
                // them as authored.
                None => {
                    let c = content::catalog()
                        .cast_def(&r.key)
                        .ok_or_else(|| DomainError::Corrupt(format!("no cast member {}", r.key)))?;
                    let archetype = authored_archetype(&c.archetype)?;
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
            }
        }

        // Dispositions shift the regard a character already has: none for
        // new cast, whatever was earned for returning characters.
        let named = floor
            .cast
            .iter()
            .map(|c| c.key.as_str())
            .chain(floor.returning.iter().map(|r| r.key.as_str()));
        for key in named {
            let (Some(id), Some(d)) = (
                self.world.character_by_key(key).map(|c| c.id),
                fc.disposition(&knobs, key),
            ) else {
                continue;
            };
            let from = Party::Character(id);
            if d.trust() != 0 {
                let current = self.world.relationship(from, Party::Player);
                let value = current
                    .saturating_add(d.trust())
                    .clamp(Relationship::MIN, Relationship::MAX);
                self.emit(DomainEvent::RelationshipChanged {
                    from,
                    to: Party::Player,
                    delta: value.saturating_sub(current),
                    value,
                })?;
            }
            if d == Disposition::Hostile
                && !self.world.character(id).is_some_and(|c| c.is_hostile())
            {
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
            // A returning character may have died since; the secret is
            // still true, they just are not here to know it.
            let here = |w: &World, k: &str| w.known_character_by_key(k).map(|c| c.id);
            let subject = sdef.subject.as_deref().and_then(|k| here(self.world, k));
            let known_by = sdef
                .known_by
                .iter()
                .filter_map(|k| self.world.character_by_key(k).map(|c| c.id))
                .collect::<BTreeSet<_>>();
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
            let id = self.world.next_item_id()?;
            self.emit(DomainEvent::CluePlaced {
                item: Item {
                    id,
                    template: floor.clue_template.clone(),
                    location: ItemLocation::Floor { at },
                    inscription: Some(Inscription {
                        fact,
                        text: clue.text.clone(),
                    }),
                    equipped: false,
                },
            })?;
        }

        for q in &floor.quests {
            // A withheld side quest, or one whose giver is absent, is not
            // placed at all; validation keeps the main quest out of reach of
            // both knobs.
            // A side quest is not placed while its giver or the other party
            // of a negotiation is absent or (by a disposition knob) hostile.
            let present = |k: &String| {
                self.world
                    .character_by_key(k)
                    .is_some_and(|c| !c.is_hostile())
            };
            if !fc.quest_offered(&knobs, &q.key)
                || !present(&q.giver)
                || q.negotiate.as_ref().is_some_and(|w| !present(w))
            {
                continue;
            }
            let giver = by_key(self.world, &q.giver)?;
            let task = match (&q.item, q.room, &q.negotiate, &q.investigate) {
                (Some(item), Some(r), _, _) => QuestTask::Retrieve {
                    item: item.as_str(),
                    location: room(self.world, r)?,
                },
                (_, _, Some(with), _) => QuestTask::Negotiate {
                    with: by_key(self.world, with)?,
                },
                (_, _, _, Some(secret)) => QuestTask::Investigate {
                    fact: *secrets
                        .get(secret.as_str())
                        .ok_or_else(|| DomainError::Corrupt(format!("no secret {secret}")))?,
                },
                _ => return Err(DomainError::Corrupt(format!("quest {} has no task", q.key))),
            };
            self.offer_quest(Some(&q.key), giver, task, q.reward, &provenance)?;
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
        let position = self.authored_cell(location, hostile)?;
        let id = self.world.next_character_id()?;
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
            character: Box::new(character),
        })
    }

    /// The first free cell of `location` (stable order) where a character
    /// standing there cuts nothing off; hostiles move, so may stand anywhere.
    fn authored_cell(&self, location: LocationId, hostile: bool) -> Result<Pos, DomainError> {
        self.world
            .map
            .floor_cells(location)
            .into_iter()
            .find(|p| {
                *p != self.world.player.position
                    && self.world.living_character_at(*p).is_none()
                    && self.world.items_at(*p).next().is_none()
                    && (hostile || self.world.floor_solvable_with(Some(*p)))
            })
            .ok_or_else(|| DomainError::Corrupt(format!("no free space in {location}")))
    }

    /// Place an authored quest (and its item, for a retrieve quest). Quests
    /// start `Available` and are handed out in conversation.
    fn offer_quest(
        &mut self,
        key: Option<&str>,
        giver: CharacterId,
        task: QuestTask<'_>,
        reward: crate::quest::RewardTier,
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
        if let QuestTask::Retrieve { item, .. } = task
            && !content::item_template(item).is_some_and(|t| t.quest_target)
        {
            return Err(invalid(format!("{item:?} is not a quest item")));
        }
        if let QuestTask::Negotiate { with } = task
            && (with == giver || !self.world.character(with).is_some_and(Character::is_alive))
        {
            return Err(invalid(format!("cannot negotiate with {with}")));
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
        let floor = &self.world.floor_content().def;
        let on_this_floor = |q: &&Quest| {
            floor
                .quests
                .iter()
                .any(|d| q.key.as_deref() == Some(&d.key))
        };
        let points = |r: RewardTier| r.xp().saturating_add(content::rules().credits.quest(r));
        let committed: u32 = self
            .world
            .quests
            .values()
            .filter(on_this_floor)
            .filter(|q| q.status != QuestStatus::Failed)
            .map(|q| points(q.reward))
            .sum();
        if committed.saturating_add(points(reward)) > floor.reward_budget {
            return Err(invalid("floor reward budget exceeded"));
        }
        // Solvability: a cell next to the giver (and the other party of a
        // negotiation) is reachable.
        let reach = self.world.reachability(None);
        let reachable = |at: Pos| {
            Direction::ALL
                .into_iter()
                .filter_map(|d| at.step(d))
                .any(|p| self.world.map.distance_at(&reach, p).is_some())
        };
        let mut parties = vec![giver_pos];
        if let QuestTask::Negotiate { with } = task {
            parties.extend(self.world.character(with).map(|c| c.position));
        }
        if !parties.into_iter().all(reachable) {
            return Err(invalid("quest would be unsolvable"));
        }
        let quest_id = next_key(&self.world.quests, QuestId::get)
            .map(QuestId::new)
            .ok_or(DomainError::Overflow("quest id"))?;
        let (primitive, item) = match task {
            QuestTask::Retrieve { item, location } => {
                let at = self.free_item_cell(location)?;
                let id = self.world.next_item_id()?;
                (
                    QuestPrimitive::Retrieve { item: id, location },
                    Some(Item {
                        id,
                        template: item.to_owned(),
                        location: ItemLocation::Floor { at },
                        inscription: None,
                        equipped: false,
                    }),
                )
            }
            QuestTask::Negotiate { with } => (QuestPrimitive::Negotiate { with }, None),
            QuestTask::Investigate { fact } => (QuestPrimitive::Investigate { fact }, None),
        };
        self.emit(DomainEvent::QuestOffered {
            quest: Quest {
                id: quest_id,
                key: key.map(str::to_owned),
                giver,
                primitive,
                reward,
                status: QuestStatus::Available,
                provenance: provenance.clone(),
            },
            item,
        })
    }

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
