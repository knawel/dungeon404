//! The world aggregate. All mutation is private and happens inside
//! [`World::execute`], which works on a copy and swaps it in only on success.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::character::{Character, Identity, LifecycleStatus, Mechanics, Tier};
use crate::command::{
    CharRef, Command, FactRef, NarrativeBatch, NarrativeCommand, PartyRef, PlayerCommand, TempRef,
};
use crate::content::{self, Archetype};
use crate::error::DomainError;
use crate::event::DomainEvent;
use crate::geometry::{Direction, Pos};
use crate::hash::StateHash;
use crate::ids::{
    ArchetypeId, BeliefId, CharacterId, FactId, FactionId, RequestId, ThreadId, Turn, WorldRevision,
};
use crate::knowledge::{
    Belief, Fact, Party, Provenance, Relationship, Thread, ThreadStatus, Visibility,
};
use crate::map::{Map, Tile};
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
    pub const MIN_TRAITS: usize = 2;
    pub const MAX_TRAITS: usize = 4;
    pub const MAX_RELATIONSHIP_DELTA: i8 = 3;
    /// Hostile enemies notice the player within this Manhattan distance.
    pub const ENEMY_SIGHT: u32 = 8;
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
    rng_combat: RngStream,
}

impl World {
    /// Deterministic campaign genesis: the first floor is generated from the
    /// seed's map stream.
    pub fn new_campaign(seed: u64) -> Result<Self, DomainError> {
        let mut rng_map = RngStream::new(seed, StreamKind::MapGen);
        let floor = crate::mapgen::generate(&mut rng_map, &crate::mapgen::FloorSpec::intake())?;
        Ok(Self::genesis(seed, floor.map, floor.start, rng_map))
    }

    /// Genesis on the small authored layout. For rule tests that need fixed
    /// positions; never used for campaigns.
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
        let factions = content::FACTIONS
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
            .location_by_affordance(content::ENEMY_SPAWN)
            .map(|l| map.floor_cells(l.id))
            .unwrap_or_default();
        let drone = content::archetype("maintenance_drone");
        if let (Some(drone), Ok(len)) = (drone, u32::try_from(spawn_cells.len())) {
            let pick = usize::try_from(rng_map.below(len.max(1))).unwrap_or(0);
            if let Some(&position) = spawn_cells.get(pick) {
                let id = CharacterId::new(1);
                characters.insert(
                    id,
                    Character {
                        id,
                        archetype: ArchetypeId::new(drone.key),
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
                    },
                );
            }
        }

        Self {
            seed,
            ruleset_version: crate::RULESET_VERSION,
            content_version: content::CONTENT_VERSION.to_owned(),
            revision: WorldRevision::GENESIS,
            turn: Turn::default(),
            map,
            player: Player {
                position: start,
                hp: content::PLAYER_MAX_HP,
                max_hp: content::PLAYER_MAX_HP,
                attack_bonus: content::PLAYER_ATTACK_BONUS,
                armor: content::PLAYER_ARMOR,
                damage_die: content::PLAYER_DAMAGE_DIE,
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
            rng_combat: RngStream::new(seed, StreamKind::Combat),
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
            |p| p.is_adjacent(target) && self.is_free_for_walking(p),
            |p| self.is_free_for_walking(p),
        )
    }

    fn is_free_for_walking(&self, p: Pos) -> bool {
        let t = self.map.tile(p);
        t.is_traversable() && t != Tile::Hazard && self.living_character_at(p).is_none()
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
            DomainEvent::NarrativePresented { request, .. } => {
                self.committed_requests.insert(request.clone());
            }
        }
        Ok(())
    }

    fn character_mut(&mut self, id: CharacterId) -> Result<&mut Character, DomainError> {
        self.characters
            .get_mut(&id)
            .ok_or(DomainError::UnknownCharacter(id))
    }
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
    Character(CharacterId),
    Fact(FactId),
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
        match command {
            PlayerCommand::Move { dir } => self.player_move(*dir)?,
            PlayerCommand::Wait => self.emit(DomainEvent::PlayerWaited)?,
            PlayerCommand::Talk { target } => self.talk(*target)?,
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
        self.emit(DomainEvent::ConversationStarted { with: target })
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
                self.emit(DomainEvent::CharacterDied { id })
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
                let t = map.tile(p);
                t.is_walkable() && t != Tile::Hazard && self.world.living_character_at(p).is_none()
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
            NarrativeCommand::IntroduceCharacter { temp, spec } => {
                self.claim_temp(temp)?;
                let archetype = content::archetype(spec.archetype.as_str())
                    .ok_or_else(|| invalid(format!("unknown archetype {}", spec.archetype)))?;
                if !archetype.narrative_tiers.contains(&spec.tier) {
                    return Err(invalid(format!(
                        "archetype {} cannot be introduced as {:?}",
                        archetype.key, spec.tier
                    )));
                }
                let id = &spec.identity;
                check_text("name", &id.name, limits::MAX_NAME)?;
                check_text("species", &id.species, limits::MAX_SHORT_TEXT)?;
                check_text("appearance", &id.appearance, limits::MAX_MOTIVE)?;
                check_text("voice", &id.voice, limits::MAX_SHORT_TEXT)?;
                let lower = id.name.trim().to_lowercase();
                if self
                    .world
                    .characters
                    .values()
                    .any(|c| c.identity.name.trim().to_lowercase() == lower)
                {
                    return Err(invalid(format!("name {:?} is already taken", id.name)));
                }
                let psy = &spec.psychology;
                if !(limits::MIN_TRAITS..=limits::MAX_TRAITS).contains(&psy.traits.len()) {
                    return Err(invalid("a character needs 2-4 traits"));
                }
                for t in &psy.traits {
                    check_text("trait", t, limits::MAX_SHORT_TEXT)?;
                }
                check_text("public motive", &psy.public_motive, limits::MAX_MOTIVE)?;
                check_text("private motive", &psy.private_motive, limits::MAX_MOTIVE)?;
                if let Some(f) = spec.faction
                    && !self.world.factions.contains_key(&f)
                {
                    return Err(invalid(format!("unknown faction {f}")));
                }
                let position = self
                    .world
                    .map
                    .floor_cells(spec.location)
                    .into_iter()
                    .find(|p| {
                        *p != self.world.player.position
                            && self.world.living_character_at(*p).is_none()
                    })
                    .ok_or_else(|| invalid(format!("no free space in {}", spec.location)))?;
                let new_id = next_key(&self.world.characters, CharacterId::get)
                    .map(CharacterId::new)
                    .ok_or(DomainError::Overflow("character id"))?;
                let character = Character {
                    id: new_id,
                    archetype: spec.archetype.clone(),
                    tier: spec.tier,
                    status: LifecycleStatus::Alive,
                    profile_revision: 1,
                    identity: spec.identity.clone(),
                    psychology: Some(spec.psychology.clone()),
                    mechanics: mechanics_from(archetype),
                    faction: spec.faction,
                    position,
                    interactions: 0,
                };
                self.temps.insert(temp.clone(), Resolved::Character(new_id));
                self.emit(DomainEvent::CharacterIntroduced {
                    temp: temp.clone(),
                    character: Box::new(character),
                })
            }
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
                    return Err(invalid("open thread budget exhausted"));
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
        }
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
            CharRef::Temp(t) => match self.temps.get(t) {
                Some(Resolved::Character(id)) => *id,
                _ => return Err(DomainError::UnresolvedRef(t.0.clone())),
            },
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
