//! The floor report: what the player did on a floor, as typed facts.
//!
//! Between floors the adjuster (the authored fallback rules, or the model
//! through a validated proposal) reads this report to choose the next
//! floor's knob values. It is a pure function of the world, so the same
//! state always gives the same report and the same [`ReportHash`]; a
//! prefetched adjustment is stale when its [`FloorReport::decision_hash`]
//! no longer matches.
//!
//! The report holds facts only, never prose: content keys, statuses and
//! counts. Secret statements stay out (only keys, and whether the player
//! knows them), so nothing in it can leak a secret's text into a recap.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::character::Character;
use crate::content;
use crate::event::DomainEvent;
use crate::hash::StateHash;
use crate::ids::Turn;
use crate::item::{ItemKind, ItemLocation, Slot};
use crate::knowledge::Party;
use crate::quest::QuestStatus;
use crate::status::StatusKind;
use crate::world::World;

/// Bump when the report's shape or the habit rules change: prompts and
/// fallback rules are written against one version.
pub const REPORT_VERSION: u32 = 2;

/// Report fields left out of [`FloorReport::decision_view`].
pub const VOLATILE: [&str; 3] = ["turns", "completed", "player.hp"];

/// Habit thresholds (rules, not tuning knobs: changing one changes reports,
/// so it bumps [`REPORT_VERSION`]).
pub mod habit_rules {
    /// Attacks on one floor that make the player a brawler.
    pub const BRAWLER_ATTACKS: u32 = 12;
    /// Items picked up on one floor that make the player a collector.
    pub const COLLECTOR_ITEMS: u32 = 5;
    /// Damage taken on one floor, as a percentage of max HP, that marks the
    /// player as battered.
    pub const BATTERED_PERCENT: u32 = 150;
}

/// Counters for the current floor, updated as events are applied (so a
/// replay rebuilds them) and reset when a floor is built.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorLog {
    /// Turn when the floor began.
    pub entered_turn: Turn,
    /// Each authored character's regard for the player when the floor began.
    pub regard_at_entry: BTreeMap<String, i8>,
    /// Flags already set when the floor began.
    pub flags_at_entry: BTreeSet<String>,
    pub attacks: u32,
    pub kills: u32,
    pub damage_taken: u32,
    pub items_picked_up: u32,
    pub items_used: u32,
    pub conversations: u32,
    pub choices_made: u32,
    /// Class skill uses.
    #[serde(default)]
    pub skills_used: u32,
    /// Times each harmful status was put on the player.
    #[serde(default)]
    pub statuses_suffered: BTreeMap<StatusKind, u32>,
}

impl FloorLog {
    /// A fresh log for a floor that begins in `world`'s current state.
    pub(crate) fn begin(world: &World) -> Self {
        Self {
            entered_turn: world.turn(),
            regard_at_entry: authored(world)
                .map(|c| (key(c).to_owned(), regard(world, c)))
                .collect(),
            flags_at_entry: world.flags().map(str::to_owned).collect(),
            ..Self::default()
        }
    }

    /// Count `event`. Saturating: these are statistics, not rules.
    pub(crate) fn record(&mut self, event: &DomainEvent) {
        let bump = |n: &mut u32, by: u32| *n = n.saturating_add(by);
        match event {
            DomainEvent::AttackResolved {
                attacker,
                target,
                hit,
                damage,
                ..
            } => {
                if *attacker == Party::Player {
                    bump(&mut self.attacks, 1);
                }
                if *target == Party::Player && *hit {
                    bump(&mut self.damage_taken, u32::from(*damage));
                }
            }
            DomainEvent::HazardTriggered { damage, .. } => {
                bump(&mut self.damage_taken, u32::from(*damage));
            }
            DomainEvent::SkillDamage {
                target: Party::Player,
                damage,
                ..
            }
            | DomainEvent::StatusTicked {
                party: Party::Player,
                damage,
                ..
            } => bump(&mut self.damage_taken, u32::from(*damage)),
            DomainEvent::SkillUsed {
                by: Party::Player, ..
            } => bump(&mut self.skills_used, 1),
            DomainEvent::StatusApplied {
                party: Party::Player,
                status,
                ..
            } if status.is_harmful() => {
                bump(self.statuses_suffered.entry(*status).or_default(), 1);
            }
            // Only the player fights, so every death is a kill.
            DomainEvent::CharacterDied { .. } => bump(&mut self.kills, 1),
            DomainEvent::ItemPickedUp { .. } => bump(&mut self.items_picked_up, 1),
            DomainEvent::ItemUsed { .. } => bump(&mut self.items_used, 1),
            DomainEvent::ConversationStarted { .. } => bump(&mut self.conversations, 1),
            DomainEvent::DialogueChoiceMade { .. } => bump(&mut self.choices_made, 1),
            _ => {}
        }
    }
}

/// Hash of a serialised [`FloorReport`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ReportHash(StateHash);

impl fmt::Display for ReportHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorReport {
    pub version: u32,
    /// Content key and campaign index of the floor reported on.
    pub floor: String,
    pub index: u8,
    /// The player left through the exit.
    pub completed: bool,
    pub turns: u64,
    pub player: PlayerReport,
    /// This floor's authored quests, in content order.
    pub quests: Vec<QuestReport>,
    /// Every authored character met so far (this floor's and earlier
    /// floors'), in content order, campaign-wide.
    pub characters: Vec<CharacterReport>,
    /// Every flag set so far, and those set on this floor.
    pub flags: Vec<String>,
    pub new_flags: Vec<String>,
    /// Authored secrets placed so far; only keys, never statements.
    pub secrets: Vec<SecretReport>,
    /// Item templates the player carries, sorted.
    pub inventory: Vec<ItemReport>,
    pub boss: BossReport,
    pub habits: Habits,
    pub tags: Vec<HabitTag>,
    /// Achievements earned so far, campaign-wide, in content order,
    /// including those this floor pays on leaving.
    pub achievements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerReport {
    /// Content key of the class, if one was chosen.
    pub class: Option<String>,
    pub hp: u16,
    pub max_hp: u16,
    pub xp: u32,
    /// Credits, including those this floor's achievements pay on leaving
    /// (so stepping through the exit does not change the report).
    pub credits: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestReport {
    pub key: String,
    /// Content key of the giver.
    pub giver: String,
    pub main: bool,
    /// `None` when the quest was never placed (its giver absent, or a
    /// withheld side quest).
    pub status: Option<QuestStatus>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CharacterState {
    Alive,
    Hostile,
    Dead,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterReport {
    pub key: String,
    pub name: String,
    /// On the floor reported on (rather than departed earlier).
    pub on_floor: bool,
    pub state: CharacterState,
    /// The player has ever talked to them.
    pub talked: bool,
    /// Their regard for the player (-100..=100) and its change on this
    /// floor (0 for someone not on it).
    pub regard: i8,
    pub regard_change: i16,
    /// What they remember about the player, sorted.
    pub memories: Vec<String>,
    /// Quests of theirs the player completed or failed (any floor).
    pub helped: bool,
    pub let_down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretReport {
    pub key: String,
    /// Content key of the character it is about, if any.
    pub subject: Option<String>,
    pub player_knows: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ItemReport {
    pub template: String,
    /// `consumable`, `key`, `document`, `note`, `curio`, `weapon`, `armor`
    /// or `trinket`.
    pub kind: String,
    /// The slot it is worn in, if worn.
    pub worn: Option<Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BossReport {
    pub key: String,
    pub defeated: bool,
    /// Alive, but talked out of fighting.
    pub stood_down: bool,
    /// The modifier it was built with, or `none`.
    pub modifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Habits {
    pub attacks: u32,
    pub kills: u32,
    /// Hostile characters (the boss included) still standing.
    pub hostiles_left: u32,
    pub damage_taken: u32,
    pub items_picked_up: u32,
    pub items_used: u32,
    pub conversations: u32,
    pub choices_made: u32,
    pub skills_used: u32,
    /// Times each harmful status hit the player.
    pub statuses_suffered: BTreeMap<StatusKind, u32>,
}

/// Habits named by fixed rules ([`habit_rules`]), in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HabitTag {
    /// Attacked a lot.
    Brawler,
    /// Left without fighting everything that was hostile.
    Avoider,
    /// Talked to every authored character on the floor.
    Sociable,
    /// Talked to nobody.
    Loner,
    /// Picked up many items.
    Collector,
    /// Took a lot of damage.
    Battered,
    /// Learned every secret placed on the floor.
    Snoop,
    /// Completed every quest of the floor that was placed.
    Completionist,
}

impl FloorReport {
    /// The report on `world`'s current floor, as it stands now.
    pub fn of(world: &World) -> Self {
        let fc = world.floor_content();
        let log = world.floor_log();
        let quests: Vec<QuestReport> = fc
            .def
            .quests
            .iter()
            .map(|q| QuestReport {
                key: q.key.clone(),
                giver: q.giver.clone(),
                main: q.main,
                status: world.quest_by_key(&q.key).map(|w| w.status),
            })
            .collect();

        let on_floor: BTreeSet<&str> = world
            .characters()
            .filter_map(|c| c.key.as_deref())
            .collect();
        let quest_status = |giver: &str, wanted: QuestStatus| {
            world.quests().any(|q| {
                q.status == wanted
                    && world
                        .character(q.giver)
                        .or_else(|| world.departed().find(|c| c.id == q.giver))
                        .and_then(|c| c.key.as_deref())
                        == Some(giver)
            })
        };
        let characters = content_order(world)
            .filter_map(|k| world.known_character_by_key(k))
            .filter(|c| c.tier != crate::character::Tier::Generic)
            .map(|c| {
                let k = key(c);
                let here = on_floor.contains(k);
                let now = regard(world, c);
                let change = match (here, log.regard_at_entry.get(k)) {
                    (true, Some(before)) => i16::from(now) - i16::from(*before),
                    _ => 0,
                };
                CharacterReport {
                    key: k.to_owned(),
                    name: c.identity.name.clone(),
                    on_floor: here,
                    state: if !c.is_alive() {
                        CharacterState::Dead
                    } else if c.is_hostile() {
                        CharacterState::Hostile
                    } else {
                        CharacterState::Alive
                    },
                    talked: c.interactions > 0,
                    regard: now,
                    regard_change: change,
                    memories: c.memories.iter().cloned().collect(),
                    helped: quest_status(k, QuestStatus::Completed),
                    let_down: quest_status(k, QuestStatus::Failed),
                }
            })
            .collect::<Vec<_>>();

        let flags: Vec<String> = world.flags().map(str::to_owned).collect();
        let new_flags = flags
            .iter()
            .filter(|f| !log.flags_at_entry.contains(*f))
            .cloned()
            .collect();

        let subject_key = |c| {
            world
                .character(c)
                .or_else(|| world.departed().find(|d| d.id == c))
                .and_then(|c| c.key.clone())
        };
        let secrets: Vec<SecretReport> = world
            .facts()
            .filter_map(|f| {
                Some(SecretReport {
                    key: f.key.clone()?,
                    subject: f.subject.and_then(subject_key),
                    player_knows: world.player_knows(f.id),
                })
            })
            .collect();

        let mut inventory: Vec<ItemReport> = world
            .items()
            .filter(|i| i.location == ItemLocation::Player)
            .map(|i| ItemReport {
                template: i.template.clone(),
                kind: content::item_template(&i.template)
                    .map_or("curio", |t| kind_label(&t.kind))
                    .to_owned(),
                worn: content::item_template(&i.template)
                    .and_then(|t| t.kind.slot())
                    .filter(|_| i.equipped),
            })
            .collect();
        inventory.sort();

        let boss_def = &fc.def.boss;
        let boss = BossReport {
            key: boss_def.key.clone(),
            defeated: world
                .character_by_key(&boss_def.key)
                .is_some_and(|b| !b.is_alive()),
            stood_down: world
                .character_by_key(&boss_def.key)
                .is_some_and(|b| b.is_alive() && !b.is_hostile()),
            modifier: fc
                .boss_modifier(world.knobs())
                .map_or_else(|| "none".to_owned(), |m| m.key.clone()),
        };

        let hostiles_left = world
            .characters()
            .filter(|c| c.is_alive() && c.is_hostile())
            .count();
        let habits = Habits {
            attacks: log.attacks,
            kills: log.kills,
            hostiles_left: u32::try_from(hostiles_left).unwrap_or(u32::MAX),
            damage_taken: log.damage_taken,
            items_picked_up: log.items_picked_up,
            items_used: log.items_used,
            conversations: log.conversations,
            choices_made: log.choices_made,
            skills_used: log.skills_used,
            statuses_suffered: log.statuses_suffered.clone(),
        };
        let p = world.player();
        let tags = tags(&habits, &characters, &secrets, &quests, fc, p.max_hp);
        let mut report = Self {
            version: REPORT_VERSION,
            floor: fc.key.clone(),
            index: world.floor_number(),
            completed: world.is_floor_completed(),
            turns: world.turn().get().saturating_sub(log.entered_turn.get()),
            player: PlayerReport {
                class: p.class.clone(),
                hp: p.hp,
                max_hp: p.max_hp,
                xp: p.xp,
                credits: p.credits,
            },
            quests,
            characters,
            flags,
            new_flags,
            secrets,
            inventory,
            boss,
            habits,
            tags,
            achievements: Vec::new(),
        };
        // Achievements never read achievements or credits, so the order of
        // evaluation does not matter. Those already paid are not added to
        // the credits again.
        for f in content::catalog()
            .floors
            .iter()
            .take(world.floor_index() + 1)
        {
            for a in &f.def.achievements {
                let paid = world.has_achievement(&a.key);
                let due = f.key == fc.key && a.when.iter().all(|c| c.holds(&report));
                if due && !paid {
                    report.player.credits = report.player.credits.saturating_add(a.credits);
                }
                if paid || due {
                    report.achievements.push(a.key.clone());
                }
            }
        }
        report
    }

    /// Canonical hash: FNV-1a over the canonical JSON (all collections are
    /// ordered).
    pub fn hash(&self) -> ReportHash {
        // Plain data with string keys: serialisation cannot fail.
        let bytes = serde_json::to_vec(self).unwrap_or_default();
        ReportHash(StateHash::of_bytes(&bytes))
    }

    /// The report as an adjuster reads it: without the readings that change
    /// while the player walks to an open exit ([`VOLATILE`]: turns taken,
    /// current HP, and whether they have stepped through yet). The fallback
    /// rules never read those, and the model's context leaves them out.
    pub fn decision_view(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.remove("turns");
            o.remove("completed");
            if let Some(p) = o.get_mut("player").and_then(|p| p.as_object_mut()) {
                p.remove("hp");
            }
        }
        v
    }

    /// Hash of [`Self::decision_view`]: an adjustment fetched when the exit
    /// opened is still current on leaving when this is unchanged.
    pub fn decision_hash(&self) -> ReportHash {
        let bytes = serde_json::to_vec(&self.decision_view()).unwrap_or_default();
        ReportHash(StateHash::of_bytes(&bytes))
    }
}

fn tags(
    h: &Habits,
    characters: &[CharacterReport],
    secrets: &[SecretReport],
    quests: &[QuestReport],
    fc: &content::FloorContent,
    max_hp: u16,
) -> Vec<HabitTag> {
    use habit_rules::*;
    let mut tags = Vec::new();
    if h.attacks >= BRAWLER_ATTACKS {
        tags.push(HabitTag::Brawler);
    }
    if h.hostiles_left > 0 {
        tags.push(HabitTag::Avoider);
    }
    let here: Vec<&CharacterReport> = characters
        .iter()
        .filter(|c| c.on_floor && c.key != fc.def.boss.key)
        .collect();
    if !here.is_empty()
        && here
            .iter()
            .all(|c| c.talked && c.state != CharacterState::Dead)
    {
        tags.push(HabitTag::Sociable);
    }
    if h.conversations == 0 {
        tags.push(HabitTag::Loner);
    }
    if h.items_picked_up >= COLLECTOR_ITEMS {
        tags.push(HabitTag::Collector);
    }
    if h.damage_taken.saturating_mul(100) >= u32::from(max_hp).saturating_mul(BATTERED_PERCENT) {
        tags.push(HabitTag::Battered);
    }
    let floor_secrets: Vec<&SecretReport> = secrets
        .iter()
        .filter(|s| fc.def.secrets.iter().any(|d| d.key == s.key))
        .collect();
    if !floor_secrets.is_empty() && floor_secrets.iter().all(|s| s.player_knows) {
        tags.push(HabitTag::Snoop);
    }
    let placed: Vec<&QuestReport> = quests.iter().filter(|q| q.status.is_some()).collect();
    if !placed.is_empty()
        && placed
            .iter()
            .all(|q| q.status == Some(QuestStatus::Completed))
    {
        tags.push(HabitTag::Completionist);
    }
    tags
}

fn kind_label(kind: &ItemKind) -> &'static str {
    match kind {
        ItemKind::Consumable { .. } => "consumable",
        ItemKind::Key => "key",
        ItemKind::Document => "document",
        ItemKind::Curio => "curio",
        ItemKind::Note => "note",
        ItemKind::Weapon { .. } => "weapon",
        ItemKind::Armor { .. } => "armor",
        ItemKind::Trinket { .. } => "trinket",
    }
}

/// Authored characters currently on the floor.
fn authored(world: &World) -> impl Iterator<Item = &Character> {
    world.characters().filter(|c| c.key.is_some())
}

fn key(c: &Character) -> &str {
    c.key.as_deref().unwrap_or_default()
}

fn regard(world: &World, c: &Character) -> i8 {
    world.relationship(Party::Character(c.id), Party::Player)
}

/// Authored character keys in campaign content order: each floor's boss,
/// then its cast.
fn content_order(world: &World) -> impl Iterator<Item = &'static str> {
    let upto = world.floor_index();
    content::catalog()
        .floors
        .iter()
        .take(upto + 1)
        .flat_map(|f| {
            std::iter::once(f.def.boss.key.as_str())
                .chain(f.def.cast.iter().map(|c| c.key.as_str()))
        })
}
