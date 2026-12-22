//! Authored content catalogue loaded from the versioned `content/` tree.
//!
//! The TOML files are embedded at compile time, so the domain does no IO and
//! replay always sees the content the binary was built with. Parsing rejects
//! unknown fields; [`Catalog::from_sources`] then checks cross-references.
//! `content/MANIFEST` pins a hash of every file together with
//! [`super::CONTENT_VERSION`], so a content change cannot ship without a
//! deliberate version decision.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Deserialize;
use thiserror::Error;

use super::dialogue::{DialogueFile, DialogueIndex, DialogueTree, NodeDef};
use super::knobs::{KnobDef, KnobFile};
use crate::character::{ActionPolicy, Identity, Psychology, Tier};
use crate::item::{ItemKind, ItemTemplate};
use crate::map::Affordance;
use crate::quest::RewardTier;
use crate::status::StatusKind;

/// Number of floors compiled into this binary.
pub const FLOOR_COUNT: usize = 4;

/// Raw text of one floor's files (`content/floors/<key>/`).
#[derive(Debug, Clone, Copy)]
pub struct FloorSources<'a> {
    pub key: &'a str,
    pub floor: &'a str,
    pub dialogue: &'a str,
    pub knobs: &'a str,
}

/// Raw text of each content file, by path relative to `content/`.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub campaign: &'a str,
    pub factions: &'a str,
    pub rules: &'a str,
    pub archetypes: &'a str,
    pub items: &'a str,
    pub classes: &'a str,
    pub skills: &'a str,
    pub endings: &'a str,
    /// In campaign order; `campaign.toml` must list the same keys.
    pub floors: [FloorSources<'a>; FLOOR_COUNT],
}

macro_rules! embedded_floor {
    ($key:literal) => {
        FloorSources {
            key: $key,
            floor: include_str!(concat!("../../../../content/floors/", $key, "/floor.toml")),
            dialogue: include_str!(concat!(
                "../../../../content/floors/",
                $key,
                "/dialogue.toml"
            )),
            knobs: include_str!(concat!("../../../../content/floors/", $key, "/knobs.toml")),
        }
    };
}

/// The content compiled into this binary.
pub const EMBEDDED: Sources<'static> = Sources {
    campaign: include_str!("../../../../content/campaign.toml"),
    factions: include_str!("../../../../content/world/factions.toml"),
    rules: include_str!("../../../../content/mechanics/rules.toml"),
    archetypes: include_str!("../../../../content/mechanics/archetypes.toml"),
    items: include_str!("../../../../content/mechanics/items.toml"),
    classes: include_str!("../../../../content/mechanics/classes.toml"),
    skills: include_str!("../../../../content/mechanics/skills.toml"),
    endings: include_str!("../../../../content/endings.toml"),
    floors: [
        embedded_floor!("intake"),
        embedded_floor!("showroom"),
        embedded_floor!("underworks"),
        embedded_floor!("tribunal"),
    ],
};

impl<'a> Sources<'a> {
    /// Every file with its path, in manifest order.
    pub fn files(&self) -> Vec<(String, &'a str)> {
        let mut files = vec![
            ("campaign.toml".to_owned(), self.campaign),
            ("world/factions.toml".to_owned(), self.factions),
            ("mechanics/rules.toml".to_owned(), self.rules),
            ("mechanics/archetypes.toml".to_owned(), self.archetypes),
            ("mechanics/items.toml".to_owned(), self.items),
            ("mechanics/classes.toml".to_owned(), self.classes),
            ("mechanics/skills.toml".to_owned(), self.skills),
            ("endings.toml".to_owned(), self.endings),
        ];
        for f in &self.floors {
            for (name, text) in [
                ("floor", f.floor),
                ("dialogue", f.dialogue),
                ("knobs", f.knobs),
            ] {
                files.push((format!("floors/{}/{name}.toml", f.key), text));
            }
        }
        files
    }
}

/// The manifest compiled into this binary.
pub const EMBEDDED_MANIFEST: &str = include_str!("../../../../content/MANIFEST");

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContentError {
    #[error("{file}: {message}")]
    Parse { file: String, message: String },
    #[error("duplicate {kind} key {key:?}")]
    Duplicate { kind: &'static str, key: String },
    #[error("{owner}: unknown {kind} {key:?}")]
    UnknownRef {
        owner: String,
        kind: &'static str,
        key: String,
    },
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactionDef {
    pub key: String,
    pub name: String,
    pub public_goal: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archetype {
    pub key: String,
    pub label: String,
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
    pub policy: ActionPolicy,
    #[serde(default)]
    pub default_faction: Option<String>,
    pub glyph: char,
    /// Experience for defeating one.
    pub xp: u32,
    /// Sponsor credits for defeating one (hostile archetypes).
    #[serde(default)]
    pub credits: u32,
    /// Used on the player when adjacent and ready (hostile archetypes).
    #[serde(default)]
    pub skill: Option<String>,
    /// Flavour for generic enemies (named characters have identities).
    #[serde(default)]
    pub species: String,
    #[serde(default)]
    pub appearance: String,
}

/// A player class (`mechanics/classes.toml`): base statistics and a
/// starting kit.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassDef {
    pub key: String,
    pub name: String,
    /// One line for the class picker.
    pub pitch: String,
    pub stats: PlayerStats,
    /// Item templates the contestant starts with.
    #[serde(default)]
    pub kit: Vec<String>,
    /// Signature skill (`skills.toml`).
    pub skill: String,
}

/// Who a skill is aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillTarget {
    /// The user.
    #[serde(rename = "self")]
    User,
    /// An adjacent opponent.
    Foe,
}

/// One effect of a skill, from a closed list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SkillEffect {
    /// Rolled damage to the foe; never misses.
    Damage { die: u8 },
    /// Hit points back to the user.
    Heal { amount: u16 },
    Status {
        status: StatusKind,
        turns: u8,
        on: SkillTarget,
    },
    /// The foe one step straight away from the user, if that cell is free.
    Push,
}

/// An authored skill (`mechanics/skills.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillDef {
    pub key: String,
    pub name: String,
    pub description: String,
    /// Turns before it can be used again.
    pub cooldown: u8,
    pub target: SkillTarget,
    pub effects: Vec<SkillEffect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SkillFile {
    skill: Vec<SkillDef>,
}

/// Negotiation checks (`rules.toml`, see `CheckDef`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NegotiationRules {
    /// A total this far below the difficulty is a partial success.
    pub partial_band: u8,
    /// The speaker's regard adds to the roll, capped at ± this.
    pub regard_cap: u8,
}

/// Status magnitudes (`rules.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusRules {
    pub bleeding_damage: u16,
    pub shielded_armor: u8,
    pub hyped_attack: u8,
    pub exposed_armor: u8,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassFile {
    class: Vec<ClassDef>,
}

/// Player starting statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerStats {
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub inventory_capacity: usize,
    pub max_active_quests: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub player: PlayerStats,
    pub limits: Limits,
    pub statuses: StatusRules,
    pub negotiation: NegotiationRules,
    pub credits: super::economy::CreditRules,
}

/// Seeded layout bounds for a floor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LayoutDef {
    pub width: u16,
    pub height: u16,
    pub min_rooms: u8,
    pub max_rooms: u8,
    pub hazards: u8,
    /// Rooms that must exist besides the lobby and checkpoint.
    pub required_rooms: Vec<Affordance>,
    /// Names for this floor's rooms, replacing the generic labels.
    #[serde(default)]
    pub names: std::collections::BTreeMap<Affordance, String>,
}

/// The floor boss: a hostile authored character.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BossDef {
    pub key: String,
    pub archetype: String,
    pub room: Affordance,
    pub name: String,
    pub species: String,
    pub appearance: String,
    pub voice: String,
    /// The exit stays sealed while the boss is alive.
    #[serde(default)]
    pub guards_exit: bool,
    /// Modifiers a `boss_modifier` knob may pick.
    #[serde(default, rename = "modifier")]
    pub modifiers: Vec<BossModifier>,
}

/// Bounded stat bonuses applied to the boss at floor entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BossModifier {
    pub key: String,
    pub description: String,
    #[serde(default)]
    pub hp: u16,
    #[serde(default)]
    pub attack: u8,
    #[serde(default)]
    pub armor: u8,
}

impl BossModifier {
    pub const MAX_HP: u16 = 10;
    pub const MAX_ATTACK: u8 = 2;
    pub const MAX_ARMOR: u8 = 2;
}

/// An authored, named character of a floor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CastDef {
    /// Stable content key; dialogue and quests refer to it.
    pub key: String,
    pub archetype: String,
    pub tier: Tier,
    pub room: Affordance,
    /// Overrides the archetype's default faction.
    #[serde(default)]
    pub faction: Option<String>,
    pub identity: Identity,
    pub psychology: Psychology,
}

/// A hidden fact committed at genesis.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretDef {
    pub key: String,
    /// Cast key of the character the secret is about.
    #[serde(default)]
    pub subject: Option<String>,
    pub statement: String,
    /// Cast keys of characters who know it.
    #[serde(default)]
    pub known_by: Vec<String>,
}

/// A readable note that reveals a secret.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClueDef {
    pub secret: String,
    pub room: Affordance,
    pub text: String,
}

/// A quest its giver offers: exactly one of retrieve, negotiate or
/// investigate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestDef {
    pub key: String,
    /// Cast key of the giver.
    pub giver: String,
    /// Retrieve: the quest-target item template, placed by the engine in
    /// `room`.
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub room: Option<Affordance>,
    /// Negotiate: talk this cast member round. A check in their dialogue
    /// completes the quest (or fails it).
    #[serde(default)]
    pub negotiate: Option<String>,
    /// Investigate: learn this secret of the floor, then tell the giver.
    #[serde(default)]
    pub investigate: Option<String>,
    pub reward: RewardTier,
    /// The floor's main quest (exactly one).
    #[serde(default)]
    pub main: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorDef {
    pub name: String,
    /// Exit condition: carry this item to the checkpoint.
    pub exit_pass: String,
    /// Items scattered at genesis besides the pass.
    pub genesis_items: Vec<String>,
    /// Affordance of the room where the floor's generic enemy spawns.
    pub enemy_spawn: Affordance,
    /// Archetype of that enemy.
    pub enemy: String,
    /// Cap on what the floor may hand out, in points (`economy.rs`).
    pub reward_budget: u32,
    /// Item template that carries clues.
    pub clue_template: String,
    pub layout: LayoutDef,
    pub boss: BossDef,
    pub cast: Vec<CastDef>,
    #[serde(default, rename = "secret")]
    pub secrets: Vec<SecretDef>,
    #[serde(default, rename = "clue")]
    pub clues: Vec<ClueDef>,
    #[serde(default, rename = "quest")]
    pub quests: Vec<QuestDef>,
    /// Characters from earlier floors who appear here too.
    #[serde(default)]
    pub returning: Vec<ReturningDef>,
    #[serde(default, rename = "achievement")]
    pub achievements: Vec<super::economy::AchievementDef>,
    /// Sponsor shop and loot box of the intermission before this floor.
    #[serde(default)]
    pub shop: Option<super::economy::ShopDef>,
    #[serde(default)]
    pub loot_box: Option<super::economy::LootBoxDef>,
}

/// A cast member of an earlier floor who appears on this one, keeping their
/// identity, memories and relationships. Not placed if dead.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReturningDef {
    pub key: String,
    pub room: Affordance,
}

impl FloorDef {
    pub fn cast_member(&self, key: &str) -> Option<&CastDef> {
        self.cast.iter().find(|c| c.key == key)
    }

    pub fn returning_member(&self, key: &str) -> Option<&ReturningDef> {
        self.returning.iter().find(|r| r.key == key)
    }

    /// A named, passive character on this floor: new cast or returning.
    pub fn has_character(&self, key: &str) -> bool {
        self.cast_member(key).is_some() || self.returning_member(key).is_some()
    }

    /// Rooms every generated layout of this floor contains.
    pub fn has_room(&self, room: Affordance) -> bool {
        matches!(room, Affordance::Lobby | Affordance::Checkpoint)
            || self.layout.required_rooms.contains(&room)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemDef {
    key: String,
    name: String,
    kind: ItemKind,
    #[serde(default)]
    quest_target: bool,
    #[serde(default)]
    value: u32,
    glyph: char,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CampaignFile {
    name: String,
    floors: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactionFile {
    faction: Vec<FactionDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchetypeFile {
    archetype: Vec<Archetype>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    item: Vec<ItemDef>,
}

/// One floor's authored content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorContent {
    /// Folder name under `content/floors/`.
    pub key: String,
    pub def: FloorDef,
    /// Dialogue trees, one per character on the floor.
    pub dialogue: Vec<DialogueTree>,
    pub(super) dialogue_index: DialogueIndex,
    /// Knob declarations.
    pub knobs: Vec<KnobDef>,
    /// Fallback adjustment rules, read against the previous floor's report.
    pub rules: Vec<super::rules::RuleDef>,
    pub(super) reward_table: super::economy::RewardTable,
}

impl FloorContent {
    /// The dialogue tree of a character on this floor.
    pub fn dialogue_tree(&self, character: &str) -> Option<&DialogueTree> {
        self.dialogue_index
            .tree_index(character)
            .and_then(|i| self.dialogue.get(i))
    }

    /// A dialogue node and the tree it belongs to, by node key.
    pub fn dialogue_node(&self, key: &str) -> Option<(&DialogueTree, &NodeDef)> {
        let (t, n) = self.dialogue_index.node_index(key)?;
        let tree = self.dialogue.get(t)?;
        Some((tree, tree.nodes.get(n)?))
    }
}

/// Validated authored content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub name: String,
    pub factions: Vec<FactionDef>,
    pub archetypes: Vec<Archetype>,
    pub items: Vec<ItemTemplate>,
    /// In picker order.
    pub classes: Vec<ClassDef>,
    pub skills: Vec<SkillDef>,
    pub rules: Rules,
    /// The finale: endings and what became of everyone.
    pub endings: super::Endings,
    /// In campaign order.
    pub floors: Vec<FloorContent>,
}

fn parse<T: for<'de> Deserialize<'de>>(file: &str, text: &str) -> Result<T, ContentError> {
    toml::from_str(text).map_err(|e| ContentError::Parse {
        file: file.to_owned(),
        message: e.to_string(),
    })
}

pub(super) fn unique<'k>(
    kind: &'static str,
    keys: impl IntoIterator<Item = &'k str>,
) -> Result<(), ContentError> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if key.is_empty() {
            return Err(ContentError::Invalid(format!("empty {kind} key")));
        }
        if !seen.insert(key) {
            return Err(ContentError::Duplicate {
                kind,
                key: key.to_owned(),
            });
        }
    }
    Ok(())
}

impl Catalog {
    pub fn from_sources(src: &Sources<'_>) -> Result<Self, ContentError> {
        let campaign = parse::<CampaignFile>("campaign.toml", src.campaign)?;
        let keys: Vec<&str> = src.floors.iter().map(|f| f.key).collect();
        if campaign.floors != keys {
            return Err(ContentError::Invalid(format!(
                "campaign.toml: floors {:?} do not match the embedded floors {keys:?}",
                campaign.floors
            )));
        }
        let factions = parse::<FactionFile>("world/factions.toml", src.factions)?.faction;
        let rules = parse::<Rules>("mechanics/rules.toml", src.rules)?;
        let archetypes =
            parse::<ArchetypeFile>("mechanics/archetypes.toml", src.archetypes)?.archetype;
        let items = parse::<ItemFile>("mechanics/items.toml", src.items)?
            .item
            .into_iter()
            .map(|d| ItemTemplate {
                key: d.key,
                name: d.name,
                kind: d.kind,
                quest_target: d.quest_target,
                value: d.value,
                glyph: d.glyph,
            })
            .collect();
        let classes = parse::<ClassFile>("mechanics/classes.toml", src.classes)?.class;
        let skills = parse::<SkillFile>("mechanics/skills.toml", src.skills)?.skill;
        let endings = parse::<super::Endings>("endings.toml", src.endings)?;
        let mut floors = Vec::with_capacity(src.floors.len());
        for f in &src.floors {
            let path = |name: &str| format!("floors/{}/{name}.toml", f.key);
            let def = parse::<FloorDef>(&path("floor"), f.floor)?;
            let dialogue = parse::<DialogueFile>(&path("dialogue"), f.dialogue)?.tree;
            let dialogue_index = DialogueIndex::build(&dialogue)?;
            let knob_file = parse::<KnobFile>(&path("knobs"), f.knobs)?;
            floors.push(FloorContent {
                key: f.key.to_owned(),
                def,
                dialogue,
                dialogue_index,
                knobs: knob_file.knob,
                rules: knob_file.rule,
                reward_table: Default::default(),
            });
        }
        let mut catalog = Self {
            name: campaign.name,
            factions,
            archetypes,
            items,
            classes,
            skills,
            rules,
            endings,
            floors,
        };
        catalog.tabulate_rewards();
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn skill(&self, key: &str) -> Option<&SkillDef> {
        self.skills.iter().find(|s| s.key == key)
    }

    pub fn class(&self, key: &str) -> Option<&ClassDef> {
        self.classes.iter().find(|c| c.key == key)
    }

    pub fn archetype(&self, key: &str) -> Option<&Archetype> {
        self.archetypes.iter().find(|a| a.key == key)
    }

    pub fn item(&self, key: &str) -> Option<&ItemTemplate> {
        self.items.iter().find(|t| t.key == key)
    }

    pub fn faction(&self, key: &str) -> Option<&FactionDef> {
        self.factions.iter().find(|f| f.key == key)
    }

    /// The floor at `index` in campaign order.
    pub fn floor(&self, index: usize) -> Option<&FloorContent> {
        self.floors.get(index)
    }

    /// The authored definition of a cast member, on whichever floor
    /// introduced them (cast keys are unique across the campaign).
    pub fn cast_def(&self, key: &str) -> Option<&CastDef> {
        self.floors.iter().find_map(|f| f.def.cast_member(key))
    }

    /// Floors up to and including `index`: what that floor may refer to.
    pub(super) fn upto(&self, index: usize) -> impl Iterator<Item = &FloorContent> {
        self.floors.iter().take(index.saturating_add(1))
    }

    /// A character (cast or boss) introduced on a floor up to `index`.
    pub(super) fn character_upto(&self, index: usize, key: &str) -> bool {
        self.upto(index)
            .any(|f| f.def.cast_member(key).is_some() || f.def.boss.key == key)
    }

    pub(super) fn quest_upto(&self, index: usize, key: &str) -> bool {
        self.upto(index)
            .any(|f| f.def.quests.iter().any(|q| q.key == key))
    }

    pub(super) fn secret_upto(&self, index: usize, key: &str) -> bool {
        self.upto(index)
            .any(|f| f.def.secrets.iter().any(|s| s.key == key))
    }

    fn validate_skills(&self) -> Result<(), ContentError> {
        unique("skill", self.skills.iter().map(|s| s.key.as_str()))?;
        let printable = |t: &str| !t.is_empty() && !t.chars().any(char::is_control);
        for s in &self.skills {
            let bad = |why: &str| Err(ContentError::Invalid(format!("skill {}: {why}", s.key)));
            if !printable(&s.name)
                || !printable(&s.description)
                || s.description.chars().count() > 80
            {
                return bad("name and description must be printable (at most 80 characters)");
            }
            if !(1..=20).contains(&s.cooldown) {
                return bad("cooldown is 1..20 turns");
            }
            if s.effects.is_empty() {
                return bad("no effects");
            }
            for e in &s.effects {
                match *e {
                    SkillEffect::Damage { die } if ![4, 6, 8, 10].contains(&die) => {
                        return bad("damage die is 4|6|8|10");
                    }
                    SkillEffect::Heal { amount } if !(1..=12).contains(&amount) => {
                        return bad("heal is 1..12");
                    }
                    SkillEffect::Status { turns, .. } if !(1..=5).contains(&turns) => {
                        return bad("a status lasts 1..5 turns");
                    }
                    _ => {}
                }
                let on_foe = match e {
                    SkillEffect::Damage { .. } | SkillEffect::Push => true,
                    SkillEffect::Status { on, .. } => *on == SkillTarget::Foe,
                    SkillEffect::Heal { .. } => false,
                };
                if on_foe && s.target == SkillTarget::User {
                    return bad("a self-targeted skill only heals and sets the user's statuses");
                }
            }
        }
        for c in &self.classes {
            if self.skill(&c.skill).is_none() {
                return Err(ContentError::UnknownRef {
                    owner: format!("class {}", c.key),
                    kind: "skill",
                    key: c.skill.clone(),
                });
            }
        }
        for a in &self.archetypes {
            let Some(k) = &a.skill else { continue };
            let Some(s) = self.skill(k) else {
                return Err(ContentError::UnknownRef {
                    owner: format!("archetype {}", a.key),
                    kind: "skill",
                    key: k.clone(),
                });
            };
            if a.policy == ActionPolicy::Passive || s.target != SkillTarget::Foe {
                return Err(ContentError::Invalid(format!(
                    "archetype {}: only hostile archetypes have skills, aimed at the player",
                    a.key
                )));
            }
        }
        Ok(())
    }

    fn validate_classes(&self) -> Result<(), ContentError> {
        if self.classes.is_empty() {
            return Err(ContentError::Invalid("no classes".into()));
        }
        unique("class", self.classes.iter().map(|c| c.key.as_str()))?;
        let printable = |t: &str| !t.is_empty() && !t.chars().any(char::is_control);
        for c in &self.classes {
            let bad = |why: String| Err(ContentError::Invalid(format!("class {}: {why}", c.key)));
            let s = &c.stats;
            if !(12..=30).contains(&s.max_hp)
                || s.attack_bonus > 5
                || s.armor > 3
                || ![4, 6, 8].contains(&s.damage_die)
            {
                return bad("stats out of bounds".into());
            }
            if !printable(&c.name) || !printable(&c.pitch) || c.pitch.chars().count() > 80 {
                return bad(
                    "name and pitch must be printable (pitch at most 80 characters)".into(),
                );
            }
            if c.kit.len() > self.rules.limits.inventory_capacity.saturating_sub(2) {
                return bad("the kit leaves no room".into());
            }
            for key in &c.kit {
                let t = self.require_item(&format!("class {}", c.key), key)?;
                if t.quest_target || t.kind == ItemKind::Key {
                    return bad(format!("{key} is a key or quest item"));
                }
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), ContentError> {
        unique("faction", self.factions.iter().map(|f| f.key.as_str()))?;
        unique("archetype", self.archetypes.iter().map(|a| a.key.as_str()))?;
        unique("item", self.items.iter().map(|t| t.key.as_str()))?;

        for a in &self.archetypes {
            if let Some(f) = &a.default_faction {
                self.require_faction(&a.key, f)?;
            }
            if a.max_hp == 0 || a.damage_die == 0 {
                return Err(ContentError::Invalid(format!(
                    "archetype {}: max_hp and damage_die must be positive",
                    a.key
                )));
            }
        }
        for t in &self.items {
            let bad = |why: &str| Err(ContentError::Invalid(format!("item {}: {why}", t.key)));
            match t.kind {
                ItemKind::Consumable { heal: 0 } => return bad("a consumable must heal"),
                ItemKind::Weapon { die, attack } => {
                    if ![4, 6, 8, 10, 12].contains(&die) || attack > 2 {
                        return bad("a weapon has die 4|6|8|10|12 and attack 0..2");
                    }
                }
                ItemKind::Armor { armor } if !(1..=3).contains(&armor) => {
                    return bad("armor gives 1..3");
                }
                ItemKind::Trinket { attack, armor } if attack + armor != 1 => {
                    return bad("a trinket gives exactly one bonus point");
                }
                _ => {}
            }
            if t.quest_target && t.kind.slot().is_some() {
                return bad("gear cannot be a quest target");
            }
        }
        self.validate_classes()?;
        self.validate_skills()?;
        self.validate_bounties()?;
        let p = &self.rules.player;
        if p.max_hp == 0 || p.damage_die == 0 {
            return Err(ContentError::Invalid(
                "player max_hp and damage_die must be positive".into(),
            ));
        }
        if self.rules.limits.inventory_capacity == 0 || self.rules.limits.max_active_quests == 0 {
            return Err(ContentError::Invalid("limits must be positive".into()));
        }
        if self.floors.is_empty() {
            return Err(ContentError::Invalid("campaign has no floors".into()));
        }
        // Keys that dialogue, quests and the journal use are unique across
        // the whole campaign.
        unique(
            "character",
            self.floors.iter().flat_map(|f| {
                f.def
                    .cast
                    .iter()
                    .map(|c| c.key.as_str())
                    .chain(std::iter::once(f.def.boss.key.as_str()))
            }),
        )?;
        unique(
            "quest",
            self.floors
                .iter()
                .flat_map(|f| f.def.quests.iter().map(|q| q.key.as_str())),
        )?;
        unique(
            "secret",
            self.floors
                .iter()
                .flat_map(|f| f.def.secrets.iter().map(|s| s.key.as_str())),
        )?;
        unique(
            "dialogue node",
            self.floors.iter().flat_map(|f| {
                f.dialogue
                    .iter()
                    .flat_map(|t| t.nodes.iter().map(|n| n.key.as_str()))
            }),
        )?;
        unique(
            "achievement",
            self.floors
                .iter()
                .flat_map(|f| f.def.achievements.iter().map(|a| a.key.as_str())),
        )?;
        let mut story = super::dialogue::StoryKeys::default();
        for i in 0..self.floors.len() {
            self.validate_floor(i)?;
            // Rules read earlier floors only: check before this floor's
            // dialogue adds its flags and memories.
            self.validate_rules(i, &story)?;
            self.validate_dialogue(i, &mut story)?;
            self.validate_knobs(i)?;
            self.validate_economy(i, &story)?;
        }
        self.validate_endings(&story)
    }

    fn validate_floor(&self, index: usize) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let f = &fc.def;
        let owner = format!("floors/{}", fc.key);
        let owner = owner.as_str();
        let bad = |msg: String| Err(ContentError::Invalid(format!("{owner}: {msg}")));
        unique(
            "boss modifier",
            f.boss.modifiers.iter().map(|m| m.key.as_str()),
        )?;
        for m in &f.boss.modifiers {
            if m.key == "none"
                || m.hp > BossModifier::MAX_HP
                || m.attack > BossModifier::MAX_ATTACK
                || m.armor > BossModifier::MAX_ARMOR
                || (m.hp, m.attack, m.armor) == (0, 0, 0)
            {
                return bad(format!(
                    "boss modifier {}: bonuses must be within hp {}, attack {}, armor {} and not all zero",
                    m.key,
                    BossModifier::MAX_HP,
                    BossModifier::MAX_ATTACK,
                    BossModifier::MAX_ARMOR
                ));
            }
        }
        let pass = self.require_item(owner, &f.exit_pass)?;
        if pass.quest_target || pass.kind != ItemKind::Key {
            return bad(format!(
                "exit pass {} must be a key that is not a quest target",
                f.exit_pass
            ));
        }
        for key in &f.genesis_items {
            self.require_item(owner, key)?;
        }
        if self.require_item(owner, &f.clue_template)?.kind != ItemKind::Note {
            return bad(format!("clue template {} must be a note", f.clue_template));
        }
        if !f.has_room(f.enemy_spawn) {
            return bad(format!(
                "enemy spawn {} is not a floor room",
                f.enemy_spawn.key()
            ));
        }
        let enemy = self.require_archetype(owner, &f.enemy)?;
        if enemy.policy != ActionPolicy::HostileMelee {
            return bad(format!("enemy {} must be hostile", f.enemy));
        }

        let l = &f.layout;
        unique("required room", l.required_rooms.iter().map(|a| a.key()))?;
        if l.required_rooms.iter().any(|a| !a.is_requestable())
            || usize::from(l.min_rooms) < l.required_rooms.len() + 2
            || l.max_rooms < l.min_rooms
            || l.width < 20
            || l.height < 12
        {
            return bad("unsatisfiable layout".into());
        }

        // Any room type may be named; spare rooms only sometimes appear.
        for (room, name) in &l.names {
            if name.trim().is_empty()
                || name.chars().count() > 40
                || name.chars().any(crate::world::is_forbidden_char)
            {
                return bad(format!(
                    "room name for {} must be 1..=40 printable characters",
                    room.key()
                ));
            }
        }

        let b = &f.boss;
        let boss = self.require_archetype(owner, &b.archetype)?;
        if boss.policy != ActionPolicy::HostileMelee {
            return bad(format!("boss {} must be hostile", b.archetype));
        }
        if !f.has_room(b.room) {
            return bad(format!("boss room {} is not a floor room", b.room.key()));
        }

        unique(
            "character",
            f.cast
                .iter()
                .map(|c| c.key.as_str())
                .chain(f.returning.iter().map(|r| r.key.as_str()))
                .chain(std::iter::once(b.key.as_str())),
        )?;
        for r in &f.returning {
            let earlier = self
                .floors
                .iter()
                .take(index)
                .any(|e| e.def.cast_member(&r.key).is_some());
            if !earlier {
                return Err(ContentError::UnknownRef {
                    owner: format!("{owner} returning"),
                    kind: "cast member of an earlier floor",
                    key: r.key.clone(),
                });
            }
            if !f.has_room(r.room) {
                return bad(format!("{} stands in a room the floor lacks", r.key));
            }
        }
        for c in &f.cast {
            let a = self.require_archetype(&c.key, &c.archetype)?;
            if a.policy != ActionPolicy::Passive {
                return bad(format!("cast member {} must be passive", c.key));
            }
            if !matches!(c.tier, Tier::Major | Tier::Minor) {
                return bad(format!("cast member {} must be major or minor", c.key));
            }
            if !f.has_room(c.room) {
                return bad(format!("{} stands in a room the floor lacks", c.key));
            }
            if let Some(fac) = &c.faction {
                self.require_faction(&c.key, fac)?;
            }
            let p = &c.psychology;
            if !(2..=4).contains(&p.traits.len()) {
                return bad(format!("{} needs 2-4 traits", c.key));
            }
            if c.tier == Tier::Major && (p.short_goal.is_none() || p.long_goal.is_none()) {
                return bad(format!("major {} needs short and long goals", c.key));
            }
        }

        for s in &f.secrets {
            for who in s.subject.iter().chain(&s.known_by) {
                require_character(f, &s.key, who)?;
            }
        }
        for c in &f.clues {
            if !f.secrets.iter().any(|s| s.key == c.secret) {
                return Err(ContentError::UnknownRef {
                    owner: "clue".into(),
                    kind: "secret",
                    key: c.secret.clone(),
                });
            }
            if !f.has_room(c.room) {
                return bad(format!(
                    "clue for {} is in a room the floor lacks",
                    c.secret
                ));
            }
        }

        unique("quest giver", f.quests.iter().map(|q| q.giver.as_str()))?;
        if f.quests.iter().filter(|q| q.main).count() != 1 {
            return bad("exactly one quest must be the main quest".into());
        }
        if let Some(q) = f.quests.iter().find(|q| q.main)
            && f.cast_member(&q.giver).is_none()
        {
            // A returning giver may have died on an earlier floor.
            return bad(format!(
                "main quest {}: its giver must be new cast of this floor",
                q.key
            ));
        }
        if f.quests.len() > self.rules.limits.max_active_quests {
            return bad("more quests than may be active at once".into());
        }
        for q in &f.quests {
            require_character(f, &q.key, &q.giver)?;
            match (&q.item, q.room, &q.negotiate, &q.investigate) {
                (Some(item), Some(room), None, None) => {
                    if !self.require_item(&q.key, item)?.quest_target {
                        return bad(format!("quest {} item is not a quest target", q.key));
                    }
                    if !f.has_room(room) {
                        return bad(format!("quest {} item is in a room the floor lacks", q.key));
                    }
                }
                (None, None, Some(with), None) => {
                    require_character(f, &q.key, with)?;
                    if *with == q.giver {
                        return bad(format!(
                            "quest {}: the giver negotiates with someone else",
                            q.key
                        ));
                    }
                    if q.main {
                        return bad(format!("main quest {} cannot hang on a roll", q.key));
                    }
                }
                (None, None, None, Some(secret)) => {
                    let Some(s) = f.secrets.iter().find(|s| s.key == *secret) else {
                        return Err(ContentError::UnknownRef {
                            owner: q.key.clone(),
                            kind: "secret",
                            key: secret.clone(),
                        });
                    };
                    if s.known_by.contains(&q.giver) {
                        return bad(format!("quest {}: the giver already knows", q.key));
                    }
                    // Solvable without anyone's goodwill.
                    if !f.clues.iter().any(|c| c.secret == *secret) {
                        return bad(format!("quest {}: no clue reveals {secret}", q.key));
                    }
                }
                _ => {
                    return bad(format!(
                        "quest {}: give either item and room, negotiate, or investigate",
                        q.key
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn require_item(
        &self,
        owner: &str,
        key: &str,
    ) -> Result<&ItemTemplate, ContentError> {
        self.item(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "item",
            key: key.to_owned(),
        })
    }

    fn require_archetype(&self, owner: &str, key: &str) -> Result<&Archetype, ContentError> {
        self.archetype(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "archetype",
            key: key.to_owned(),
        })
    }

    fn require_faction(&self, owner: &str, key: &str) -> Result<&FactionDef, ContentError> {
        self.faction(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "faction",
            key: key.to_owned(),
        })
    }
}

/// A named character on this floor (new cast or returning).
fn require_character(f: &FloorDef, owner: &str, key: &str) -> Result<(), ContentError> {
    if f.has_character(key) {
        Ok(())
    } else {
        Err(ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "cast member",
            key: key.to_owned(),
        })
    }
}

/// Manifest text for `sources`: the content version, then one
/// `<fnv1a-64 hex>  <path>` line per file.
pub fn manifest(version: &str, sources: &Sources<'_>) -> String {
    let mut out = format!("version {version}\n");
    for (path, text) in sources.files() {
        let hash = crate::hash::StateHash::of_bytes(text.as_bytes());
        out.push_str(&format!("{hash}  {path}\n"));
    }
    out
}

/// The embedded catalogue, parsed and validated once.
///
/// # Panics
/// If the embedded content is invalid. That is a build defect, caught by the
/// `embedded_content_is_valid` test before release.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| match Catalog::from_sources(&EMBEDDED) {
        Ok(c) => c,
        Err(e) => panic!("embedded content is invalid: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_content_is_valid() {
        let c = Catalog::from_sources(&EMBEDDED).expect("valid content");
        assert_eq!(c.items.len(), 43);
        assert_eq!(c.factions.len(), 2);
        assert_eq!(c.floors.len(), FLOOR_COUNT);
        assert_eq!(c.floors[0].def.cast.len(), 5);
        for f in &c.floors {
            assert_eq!(f.def.quests.iter().filter(|q| q.main).count(), 1);
        }
    }

    #[test]
    fn manifest_matches_content_and_version() {
        let expected = manifest(super::super::CONTENT_VERSION, &EMBEDDED);
        if std::env::var_os("DUNGEON404_UPDATE_FIXTURES").is_some() {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/MANIFEST");
            std::fs::write(path, &expected).expect("write manifest");
            return;
        }
        assert_eq!(
            EMBEDDED_MANIFEST, expected,
            "content/ changed: if rules or state change, bump CONTENT_VERSION and \
             regenerate the replay fixture; then regenerate the manifest with \
             DUNGEON404_UPDATE_FIXTURES=1"
        );
    }

    fn with(edit: impl FnOnce(&mut Sources<'static>)) -> Result<Catalog, ContentError> {
        let mut s = EMBEDDED;
        edit(&mut s);
        Catalog::from_sources(&s)
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    /// The embedded floor with one text replacement (which must apply).
    fn floor_with(from: &str, to: &str) -> Result<Catalog, ContentError> {
        let text = EMBEDDED.floors[0].floor;
        assert!(text.contains(from), "{from}");
        with(|s| s.floors[0].floor = leak(text.replacen(from, to, 1)))
    }

    fn is_invalid(r: &Result<Catalog, ContentError>) -> bool {
        matches!(r, Err(ContentError::Invalid(_)))
    }

    fn unknown(r: &Result<Catalog, ContentError>, what: &str) -> bool {
        matches!(r, Err(ContentError::UnknownRef { kind, .. }) if *kind == what)
    }

    #[test]
    fn rejects_broken_endings() {
        let text = EMBEDDED.endings;
        let edit = |from: &str, to: &str| {
            assert!(text.contains(from), "{from}");
            with(|s| s.endings = leak(text.replacen(from, to, 1)))
        };
        let add = |more: &str| with(|s| s.endings = leak(format!("{text}\n{more}\n")));
        let flag = "{ flag = \"settled\" }";
        assert!(unknown(&edit(flag, "{ flag = \"nope\" }"), "flag"));
        // Only an epilogue entry is about a person.
        assert!(is_invalid(&edit(flag, "{ remembers = \"helper\" }")));
        // Somebody nobody ever met, or somebody left out.
        assert!(unknown(
            &add("[[epilogue]]\ncharacter = \"nobody\"\n[[epilogue.entry]]\ntext = \"x\""),
            "character"
        ));
        let start = text
            .find("[[epilogue]]\ncharacter = \"broker\"")
            .expect("broker");
        let next = text[start + 1..].find("[[epilogue]]").expect("next") + start + 1;
        let without = format!("{}{}", &text[..start], &text[next..]);
        assert!(is_invalid(&with(|s| s.endings = leak(without))));
        // Every list ends in an entry that always fits, and only there.
        assert!(is_invalid(&add("[[you]]\ntext = \"x\"")));
        assert!(is_invalid(&add(
            "[[you]]\nwhen = [{ class = \"medic\" }]\ntext = \"x\""
        )));
        assert!(is_invalid(&add("[[restarts]]\nat_least = 1\ntext = \"x\"")));
        assert!(is_invalid(&edit("at_least = 1", "at_least = 0")));
        assert!(is_invalid(&edit(
            "title = \"Season Twelve\"",
            "title = \"\""
        )));
    }

    #[test]
    fn rejects_unknown_fields() {
        let r = with(|s| s.rules = leak(format!("{}\nsurprise = 1\n", EMBEDDED.rules)));
        assert!(matches!(r, Err(ContentError::Parse { .. })), "{r:?}");
    }

    #[test]
    fn rejects_duplicate_keys() {
        let dup = "\n[[item]]\nkey = \"memo\"\nname = \"Again\"\nkind = \"note\"\nglyph = \"?\"\n";
        let r = with(|s| s.items = leak(format!("{}{dup}", EMBEDDED.items)));
        assert_eq!(
            r,
            Err(ContentError::Duplicate {
                kind: "item",
                key: "memo".into()
            })
        );
        let r = floor_with("key = \"broker\"", "key = \"clerk\"");
        assert!(
            matches!(
                r,
                Err(ContentError::Duplicate {
                    kind: "character",
                    ..
                })
            ),
            "{r:?}"
        );
    }

    #[test]
    fn rejects_broken_references() {
        let r = floor_with(
            "exit_pass = \"checkpoint_pass\"",
            "exit_pass = \"golden_ticket\"",
        );
        assert!(unknown(&r, "item"), "{r:?}");

        let r = with(|s| {
            s.archetypes = leak(
                EMBEDDED
                    .archetypes
                    .replace("\"maintenance_collective\"", "\"night_shift\""),
            );
        });
        assert!(unknown(&r, "faction"), "{r:?}");

        let r = floor_with("archetype = \"broker\"", "archetype = \"wizard\"");
        assert!(unknown(&r, "archetype"), "{r:?}");

        let r = floor_with("giver = \"technician\"", "giver = \"ghost\"");
        assert!(unknown(&r, "cast member"), "{r:?}");

        let r = floor_with("secret = \"prisk_quota\"", "secret = \"nothing\"");
        assert!(unknown(&r, "secret"), "{r:?}");
    }

    #[test]
    fn rejects_semantic_errors() {
        // Clue template must be a note.
        let r = floor_with("clue_template = \"memo\"", "clue_template = \"ration_bar\"");
        assert!(is_invalid(&r), "{r:?}");
        // The floor enemy and the boss must be hostile.
        let r = floor_with("enemy = \"maintenance_drone\"", "enemy = \"clerk\"");
        assert!(is_invalid(&r), "{r:?}");
        let r = floor_with("archetype = \"intake_supervisor\"", "archetype = \"clerk\"");
        assert!(is_invalid(&r), "{r:?}");
        // Cast members must be passive.
        let r = floor_with(
            "archetype = \"broker\"",
            "archetype = \"maintenance_drone\"",
        );
        assert!(is_invalid(&r), "{r:?}");
        // Exactly one main quest.
        let r = floor_with("reward = \"minor\"", "reward = \"minor\"\nmain = true");
        assert!(is_invalid(&r), "{r:?}");
        // A room the layout does not guarantee.
        let r = floor_with("room = \"storage\"", "room = \"vault\"");
        assert!(is_invalid(&r), "{r:?}");
        // Rewards above the floor budget.
        let r = floor_with("reward_budget = 180", "reward_budget = 20");
        assert!(is_invalid(&r), "{r:?}");
        // A major character without goals.
        let r = floor_with(
            "short_goal = \"Recover her audit ledger before anyone else reads it.\"\n",
            "",
        );
        assert!(is_invalid(&r), "{r:?}");
    }

    #[test]
    fn classes_are_checked() {
        let classes = |from: &str, to: &str| {
            assert!(EMBEDDED.classes.contains(from), "{from}");
            with(|s| s.classes = leak(EMBEDDED.classes.replacen(from, to, 1)))
        };
        let r = classes("kit = [\"taped_fists\"]", "kit = [\"boxing_gloves\"]");
        assert!(unknown(&r, "item"), "{r:?}");
        let r = classes("kit = [\"taped_fists\"]", "kit = [\"checkpoint_pass\"]");
        assert!(is_invalid(&r), "{r:?}");
        let r = classes(
            "max_hp = 20, attack_bonus = 2",
            "max_hp = 99, attack_bonus = 2",
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = classes("key = \"medic\"", "key = \"fixer\"");
        assert!(
            matches!(r, Err(ContentError::Duplicate { kind: "class", .. })),
            "{r:?}"
        );
    }

    #[test]
    fn skills_are_checked() {
        let skills = |from: &str, to: &str| {
            assert!(EMBEDDED.skills.contains(from), "{from}");
            with(|s| s.skills = leak(EMBEDDED.skills.replacen(from, to, 1)))
        };
        // A self-targeted skill that hurts someone.
        let r = skills(
            "effects = [{ kind = \"heal\", amount = 4 }]",
            "effects = [{ kind = \"damage\", die = 6 }]",
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = skills("cooldown = 12", "cooldown = 0");
        assert!(is_invalid(&r), "{r:?}");
        let r = skills(
            "{ kind = \"damage\", die = 8 }",
            "{ kind = \"damage\", die = 20 }",
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = skills("{ kind = \"damage\", die = 8 }", "{ kind = \"teleport\" }");
        assert!(matches!(r, Err(ContentError::Parse { .. })), "{r:?}");
        // References from classes and archetypes.
        let r = with(|s| {
            s.classes = leak(EMBEDDED.classes.replacen(
                "skill = \"haymaker\"",
                "skill = \"fireball\"",
                1,
            ));
        });
        assert!(unknown(&r, "skill"), "{r:?}");
        let r = with(|s| {
            s.archetypes = leak(EMBEDDED.archetypes.replacen(
                "key = \"clerk\"\n",
                "key = \"clerk\"\nskill = \"flashbulb\"\n",
                1,
            ));
        });
        assert!(is_invalid(&r), "a passive archetype with a skill: {r:?}");
    }

    #[test]
    fn gear_is_bounded() {
        let items = |from: &str, to: &str| {
            assert!(EMBEDDED.items.contains(from), "{from}");
            with(|s| s.items = leak(EMBEDDED.items.replacen(from, to, 1)))
        };
        for (from, to) in [
            ("{ die = 8 }", "{ die = 7 }"),
            ("{ die = 6, attack = 1 }", "{ die = 6, attack = 3 }"),
            ("{ armor = 2 }", "{ armor = 4 }"),
            (
                "{ trinket = { attack = 1 } }",
                "{ trinket = { attack = 1, armor = 1 } }",
            ),
            ("{ trinket = { attack = 1 } }", "{ trinket = {} }"),
        ] {
            let r = items(from, to);
            assert!(is_invalid(&r), "{to}: {r:?}");
        }
        let r = items(
            "kind = { armor = { armor = 1 } }",
            "kind = { armor = { armor = 1 } }\nquest_target = true",
        );
        assert!(is_invalid(&r), "{r:?}");
    }

    /// The embedded dialogue with one text replacement (which must apply).
    fn dialogue_with(from: &str, to: &str) -> Result<Catalog, ContentError> {
        let text = EMBEDDED.floors[0].dialogue;
        assert!(text.contains(from), "{from}");
        with(|s| s.floors[0].dialogue = leak(text.replacen(from, to, 1)))
    }

    #[test]
    fn negotiation_is_checked() {
        const CHECK: &str = "text = \"He's earned it. Stamp it.\"\nonce = true\n";
        // A check is rolled once.
        let r = dialogue_with(CHECK, "text = \"He's earned it. Stamp it.\"\n");
        assert!(is_invalid(&r), "{r:?}");
        // Its outcomes carry the effects.
        let r = dialogue_with(
            CHECK,
            &format!("{CHECK}effects = [{{ relationship = 1 }}]\n"),
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = dialogue_with("check = { difficulty = 14,", "check = { difficulty = 40,");
        assert!(is_invalid(&r), "{r:?}");
        let r = dialogue_with("add = 5 },", "add = 9 },");
        assert!(is_invalid(&r), "{r:?}");
        let r = dialogue_with(
            "{ when = { class = \"grifter\" }, add = 3 },",
            "{ when = { class = \"wizard\" }, add = 3 },",
        );
        assert!(unknown(&r, "class"), "{r:?}");
        let r = dialogue_with("next = \"clerk_stamped\" }", "next = \"nowhere\" }");
        assert!(unknown(&r, "dialogue node"), "{r:?}");
        // A negotiate quest must be completable by a successful check.
        let r = dialogue_with(
            "success = { effects = [{ complete_quest = \"transfer\" }, ",
            "success = { effects = [",
        );
        assert!(is_invalid(&r), "{r:?}");
        // ...in the other party's dialogue, by a check.
        let r = dialogue_with(
            "effects = [{ complete_quest = \"keycard\" }, { relationship = 2 }]",
            "effects = [{ complete_quest = \"transfer\" }, { relationship = 2 }]",
        );
        assert!(is_invalid(&r), "{r:?}");
        // stand_down ends the conversation.
        let r = dialogue_with(
            "fail = { effects = [{ fail_quest = \"transfer\" }, { relationship = -1 }], next",
            "fail = { effects = [\"stand_down\"], next",
        );
        assert!(is_invalid(&r), "{r:?}");
        // The main quest cannot hang on a roll; a quest is one or the other.
        let r = floor_with(
            "item = \"audit_ledger\"\nroom = \"archive\"\n",
            "negotiate = \"technician\"\n",
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = floor_with(
            "negotiate = \"clerk\"",
            "negotiate = \"clerk\"\nitem = \"memo\"",
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = floor_with("negotiate = \"clerk\"", "negotiate = \"guard\"");
        assert!(
            is_invalid(&r),
            "the giver negotiates with someone else: {r:?}"
        );
    }

    #[test]
    fn investigation_is_checked() {
        let floor3 = |from: &str, to: &str| {
            let text = EMBEDDED.floors[2].floor;
            assert!(text.contains(from), "{from}");
            with(|s| s.floors[2].floor = leak(text.replacen(from, to, 1)))
        };
        let quest = "investigate = \"steward_knew\"";
        let r = floor3(quest, "investigate = \"nothing\"");
        assert!(unknown(&r, "secret"), "{r:?}");
        let r = floor3(quest, &format!("{quest}\nnegotiate = \"inspector\""));
        assert!(is_invalid(&r), "one task only: {r:?}");
        let r = floor3(
            "known_by = [\"steward\"]",
            "known_by = [\"steward\", \"technician\"]",
        );
        assert!(is_invalid(&r), "the giver already knows: {r:?}");
        let r = floor3(
            "[[clue]]\nsecret = \"steward_knew\"",
            "[[clue]]\nsecret = \"notice_unserved\"",
        );
        assert!(is_invalid(&r), "no clue: {r:?}");
        // Telling the giver must be possible.
        let text = EMBEDDED.floors[2].dialogue;
        let tell = "{ complete_quest = \"valve\" }, ";
        assert!(text.contains(tell));
        let r = with(|s| s.floors[2].dialogue = leak(text.replacen(tell, "", 1)));
        assert!(is_invalid(&r), "{r:?}");
    }

    #[test]
    fn dialogue_references_are_checked() {
        let r = dialogue_with(r#"next = "clerk_favour""#, r#"next = "clerk_nowhere""#);
        assert!(unknown(&r, "dialogue node"), "{r:?}");
        let r = dialogue_with(r#"start_quest = "ledger""#, r#"start_quest = "heist""#);
        assert!(unknown(&r, "quest"), "{r:?}");
        let r = dialogue_with(r#"{ knows = "prisk_quota" }"#, r#"{ knows = "nothing" }"#);
        assert!(unknown(&r, "secret"), "{r:?}");
        let r = dialogue_with(r#"character = "broker""#, r#"character = "stranger""#);
        assert!(unknown(&r, "cast member"), "{r:?}");
    }

    #[test]
    fn dialogue_rules_are_checked() {
        // Every cast member needs a tree.
        let r = dialogue_with(r#"character = "broker""#, r#"character = "clerk""#);
        assert!(matches!(r, Err(ContentError::Duplicate { .. })), "{r:?}");
        // The fallback entry must be unconditional.
        let r = dialogue_with(
            r#"start = ["dani_scoop", "dani_hello", "dani_again"]"#,
            r#"start = ["dani_scoop", "dani_again", "dani_hello"]"#,
        );
        assert!(is_invalid(&r), "{r:?}");
        // Giving items is once only.
        let r = dialogue_with(
            "once = true\neffects = [{ give_item = \"ration_bar\" }]",
            "effects = [{ give_item = \"ration_bar\" }]",
        );
        assert!(is_invalid(&r), "{r:?}");
        // Only the giver hands out a quest.
        let r = dialogue_with(
            r#"effects = [{ start_quest = "keycard" }]"#,
            r#"effects = [{ start_quest = "ledger" }]"#,
        );
        assert!(is_invalid(&r), "{r:?}");
        // A quest nobody hands out is unsolvable.
        let r = dialogue_with(
            r#"effects = [{ start_quest = "keycard" }]"#,
            r#"effects = [{ relationship = 1 }]"#,
        );
        assert!(is_invalid(&r), "{r:?}");
        // Flags and memories must be set somewhere to be read.
        let r = dialogue_with(
            r#"{ flag = "glimmer_sponsored" }"#,
            r#"{ flag = "glimmer_typo" }"#,
        );
        assert!(is_invalid(&r), "{r:?}");
        let r = dialogue_with(
            r#"{ remembers = "mocked" }"#,
            r#"{ remembers = "mocked_twice" }"#,
        );
        assert!(is_invalid(&r), "{r:?}");
        // Unreachable nodes are authoring mistakes.
        let r = dialogue_with(
            "\n[[tree.node]]\nkey = \"guard_thanks\"",
            "\n[[tree.node]]\nkey = \"guard_orphan\"\nline = \"Nobody hears this.\"\n\n[[tree.node]]\nkey = \"guard_thanks\"",
        );
        assert!(is_invalid(&r), "{r:?}");
        // Relationship deltas are bounded.
        let r = dialogue_with("{ relationship = -3 }", "{ relationship = -9 }");
        assert!(is_invalid(&r), "{r:?}");
        // Text is printable.
        let r = dialogue_with("text = \"Still no.\"", "text = \"Still \\u001b[2Jno.\"");
        assert!(is_invalid(&r), "{r:?}");
    }

    /// The embedded knobs with one text replacement (which must apply).
    fn knobs_with(from: &str, to: &str) -> Result<Catalog, ContentError> {
        let text = EMBEDDED.floors[0].knobs;
        assert!(text.contains(from), "{from}");
        with(|s| s.floors[0].knobs = leak(text.replacen(from, to, 1)))
    }

    #[test]
    fn knob_declarations_are_checked() {
        let invalid = |from: &str, to: &str| {
            let r = knobs_with(from, to);
            assert!(is_invalid(&r), "{from} -> {to}: {r:?}");
        };
        // The default must be an option.
        invalid(r#"default = "neutral""#, r#"default = "devoted""#);
        // Options are from the kind's vocabulary.
        invalid(
            r#"options = ["wary", "neutral", "friendly"]"#,
            r#"options = ["wary", "neutral", "grumpy"]"#,
        );
        // The main-quest giver can neither turn hostile nor go missing.
        invalid(
            r#"options = ["wary", "neutral", "friendly"]"#,
            r#"options = ["hostile", "neutral", "friendly"]"#,
        );
        invalid(r#"character = "broker""#, r#"character = "clerk""#);
        // The main quest is not a side quest.
        invalid(r#"quest = "keycard""#, r#"quest = "ledger""#);
        // Presence rooms must exist on every layout.
        invalid(
            r#"options = ["present", "absent", "storage"]"#,
            r#"options = ["present", "absent", "vault"]"#,
        );
        // Line variants must match the node's variants.
        invalid(
            r#"options = ["default", "desperate", "smug"]"#,
            r#"options = ["default", "desperate"]"#,
        );
        // A node's line has one knob.
        invalid(r#"node = "dani_hello""#, r#"node = "felix_hello""#);
        // A text slot must fit its authored default.
        invalid("max_chars = 300", "max_chars = 20");
        // Gifts are never quest items.
        invalid(
            r#"options = ["first_aid_kit", "ration_bar"]"#,
            r#"options = ["first_aid_kit", "audit_ledger"]"#,
        );
        // One option is no choice.
        invalid(
            r#"options = ["offered", "withheld"]"#,
            r#"options = ["offered"]"#,
        );
        let r = knobs_with(
            r#"options = ["none", "armored", "overclocked"]"#,
            r#"options = ["none", "armored", "cursed"]"#,
        );
        assert!(unknown(&r, "boss modifier"), "{r:?}");
        let r = knobs_with(r#"node = "felix_hello""#, r#"node = "felix_gone""#);
        assert!(unknown(&r, "dialogue node"), "{r:?}");
        let r = knobs_with(
            r#"key = "broker_presence""#,
            r#"key = "competitor_presence""#,
        );
        assert!(matches!(r, Err(ContentError::Duplicate { .. })), "{r:?}");
    }

    #[test]
    fn boss_modifiers_are_bounded() {
        let r = floor_with("attack = 1\nhp = 4", "attack = 1\nhp = 40");
        assert!(is_invalid(&r), "{r:?}");
        // Variants need a knob to pick them.
        let r = knobs_with(
            "[[knob]]\nkey = \"broker_greeting\"\nkind = \"line_variant\"\nnode = \"felix_hello\"\noptions = [\"default\", \"desperate\", \"smug\"]\ndefault = \"default\"\n",
            "",
        );
        assert!(is_invalid(&r), "{r:?}");
    }

    /// Floor 2 with one text replacement (which must apply).
    fn showroom_with(from: &str, to: &str) -> Result<Catalog, ContentError> {
        let text = EMBEDDED.floors[1].floor;
        assert!(text.contains(from), "{from}");
        with(|s| s.floors[1].floor = leak(text.replacen(from, to, 1)))
    }

    #[test]
    fn the_economy_is_checked() {
        for (from, to) in [
            // Odds add up to 100.
            ("chance = 35", "chance = 36"),
            // Never sold below value; bounded.
            ("price = 30", "price = 14"),
            ("price = 45", "price = 29"),
            ("price = 45", "price = 5000"),
            // Keys and quest items are not rewards.
            (
                "item = \"glimmer_cola\"\nprice",
                "item = \"vip_wristband\"\nprice",
            ),
            ("item = \"foam_finger\"\n", "item = \"demo_unit\"\n"),
            // An entry is an item or credits.
            (
                "item = \"foam_finger\"\n",
                "item = \"foam_finger\"\ncredits = 5\n",
            ),
            // Achievements never reveal hidden facts.
            (
                "when = [{ tag = \"battered\" }]",
                "when = [{ regard_at_least = [\"host\", 3] }]",
            ),
            (
                "when = [{ tag = \"battered\" }]",
                "when = [{ not_knows = \"gloss_rigged\" }]",
            ),
            ("when = [{ tag = \"battered\" }]", "when = []"),
            // Everything counts against the budget.
            ("reward_budget = 260", "reward_budget = 240"),
        ] {
            let r = showroom_with(from, to);
            assert!(is_invalid(&r), "{from} -> {to}: {r:?}");
        }
        let r = showroom_with("{ flag = \"gloss_exposed\" }", "{ flag = \"gloss_typo\" }");
        assert!(unknown(&r, "flag"), "{r:?}");
        let r = with(|s| {
            s.archetypes = leak(EMBEDDED.archetypes.replacen(
                "key = \"clerk\"\n",
                "key = \"clerk\"\ncredits = 5\n",
                1,
            ));
        });
        assert!(is_invalid(&r), "a bounty on cast: {r:?}");
        // The first floor has no intermission.
        let r = floor_with(
            "[layout]",
            "[shop]\nname = \"S\"\npitch = \"P\"\n[[shop.offer]]\nitem = \"ration_bar\"\nprice = 5\n\n[layout]",
        );
        assert!(is_invalid(&r), "{r:?}");
    }

    #[test]
    fn a_knob_set_over_the_reward_budget_is_refused() {
        // An option no rule picks may be dearer than the budget allows...
        let r = with(|s| {
            s.floors[1].knobs = leak(EMBEDDED.floors[1].knobs.replacen(
                "\"encore_pin\", \"field_surgery_kit\"]",
                "\"encore_pin\", \"field_surgery_kit\", \"branded_vest\"]",
                1,
            ));
        });
        assert!(unknown(&r, "featured offer"), "{r:?}");
        let r = with(|s| {
            s.floors[1].knobs = leak(EMBEDDED.floors[1].knobs.replacen(
                "\"souvenirs\", \"backstage\"]",
                "\"souvenirs\", \"jackpot\"]",
                1,
            ));
        });
        assert!(unknown(&r, "loot bias"), "{r:?}");
        let knobs = EMBEDDED.floors[1].knobs.replacen(
            "options = [\"first_aid_kit\", \"ration_bar\"]",
            "options = [\"first_aid_kit\", \"ration_bar\", \"branded_vest\"]",
            1,
        );
        let c = with(|s| s.floors[1].knobs = leak(knobs)).expect("valid content");
        let floor = &c.floors[1];
        let mut set = super::super::KnobSet::defaults();
        assert_eq!(set.check(floor), Ok(()));
        set.set("sponsor_care", "first_aid_kit");
        assert_eq!(set.check(floor), Ok(()));
        // ...and then an adjustment that asks for it is refused.
        set.set("sponsor_care", "branded_vest");
        let issues = set.check(floor).expect_err("over budget");
        assert!(
            issues[0].contains("exceed the floor's budget"),
            "{issues:?}"
        );
        assert!(floor.rewards(&set) > floor.def.reward_budget);
    }

    /// Floor 2's knobs file with `rule` appended.
    fn with_rule(floor: usize, rule: &str) -> Result<Catalog, ContentError> {
        let text = EMBEDDED.floors[floor].knobs;
        with(|s| s.floors[floor].knobs = leak(format!("{text}\n[[rule]]\n{rule}\n")))
    }

    #[test]
    fn fallback_rules_are_checked() {
        let ok = "key = \"probe\"\nwhen = [{ flag = \"prisk_reported\" }]\nset = { guard_presence = \"present\" }";
        assert!(with_rule(1, ok).is_ok());
        // Nothing precedes the first floor.
        let first = "key = \"probe\"\nset = { keycard_offer = \"withheld\" }";
        assert!(is_invalid(&with_rule(0, first)));
        // Values come from the knob's domain; text slots stay authored.
        let r = with_rule(1, "key = \"probe\"\nset = { guard_presence = \"vault\" }");
        assert!(is_invalid(&r), "{r:?}");
        let r = with_rule(1, "key = \"probe\"\nset = { host_greeting = \"Hi\" }");
        assert!(is_invalid(&r), "{r:?}");
        let r = with_rule(1, "key = \"probe\"\nset = { moon_phase = \"full\" }");
        assert!(unknown(&r, "knob"), "{r:?}");
        let r = with_rule(1, "key = \"probe\"\nset = {}");
        assert!(is_invalid(&r), "{r:?}");
        // References must exist by the end of the previous floor: a flag
        // set only on floor 2 cannot be in floor 1's report.
        let r = with_rule(
            1,
            "key = \"probe\"\nwhen = [{ flag = \"gloss_exposed\" }]\nset = { guard_presence = \"present\" }",
        );
        assert!(unknown(&r, "flag"), "{r:?}");
        let r = with_rule(
            1,
            "key = \"probe\"\nwhen = [{ remembers = [\"guard\", \"bribed\"] }]\nset = { guard_presence = \"present\" }",
        );
        assert!(unknown(&r, "memory"), "{r:?}");
        let r = with_rule(
            1,
            "key = \"probe\"\nwhen = [{ quest_failed = \"demo\" }]\nset = { guard_presence = \"present\" }",
        );
        assert!(unknown(&r, "quest of the previous floor"), "{r:?}");
        let r = with_rule(
            1,
            "key = \"probe\"\nwhen = [{ dead = \"host\" }]\nset = { guard_presence = \"present\" }",
        );
        assert!(unknown(&r, "character"), "{r:?}");
        let r = with_rule(
            1,
            "key = \"probe\"\nwhen = [{ tag = \"speedrunner\" }]\nset = { guard_presence = \"present\" }",
        );
        assert!(matches!(r, Err(ContentError::Parse { .. })), "{r:?}");
    }
}
