//! Knob declarations (`content/floors/<floor>/knobs.toml`) and knob sets.
//!
//! A knob is a finite, typed parameter of an authored floor. Between floors
//! adaptation proposes a [`KnobSet`]; Rust checks it against the
//! declarations ([`KnobSet::check`]) before a floor is built with it. Keys a
//! set leaves out take their default, so the defaults alone make the floor.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::catalog::{Catalog, ContentError, FloorContent};
use crate::map::Affordance;

/// A character's starting attitude towards the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Hostile,
    Wary,
    Neutral,
    Friendly,
    Devoted,
}

impl Disposition {
    pub const ALL: [Self; 5] = [
        Self::Hostile,
        Self::Wary,
        Self::Neutral,
        Self::Friendly,
        Self::Devoted,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Hostile => "hostile",
            Self::Wary => "wary",
            Self::Neutral => "neutral",
            Self::Friendly => "friendly",
            Self::Devoted => "devoted",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.key() == key)
    }

    /// Starting regard for the player.
    pub fn trust(self) -> i8 {
        match self {
            Self::Hostile => -6,
            Self::Wary => -2,
            Self::Neutral => 0,
            Self::Friendly => 2,
            Self::Devoted => 4,
        }
    }
}

/// Where a character is when the floor is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Present,
    Absent,
    /// In this room instead of their authored one.
    Room(Affordance),
}

impl Presence {
    pub fn parse(key: &str) -> Option<Self> {
        match key {
            "present" => Some(Self::Present),
            "absent" => Some(Self::Absent),
            other => Affordance::from_key(other).map(Self::Room),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum KnobDef {
    Disposition {
        key: String,
        character: String,
        options: Vec<String>,
        default: String,
    },
    Presence {
        key: String,
        character: String,
        options: Vec<String>,
        default: String,
    },
    SideQuest {
        key: String,
        quest: String,
        options: Vec<String>,
        default: String,
    },
    LineVariant {
        key: String,
        node: String,
        options: Vec<String>,
        default: String,
    },
    TextSlot {
        key: String,
        node: String,
        max_chars: usize,
    },
    Item {
        key: String,
        options: Vec<String>,
        default: String,
    },
    BossModifier {
        key: String,
        options: Vec<String>,
        default: String,
    },
    /// The sponsor stand's featured offer, from `[[shop.featured]]`.
    SponsorOffer {
        key: String,
        options: Vec<String>,
        default: String,
    },
    /// The loot box's table: `none` or one of `[[loot_box.bias]]`.
    LootBias {
        key: String,
        options: Vec<String>,
        default: String,
    },
}

impl KnobDef {
    pub fn key(&self) -> &str {
        match self {
            Self::Disposition { key, .. }
            | Self::Presence { key, .. }
            | Self::SideQuest { key, .. }
            | Self::LineVariant { key, .. }
            | Self::TextSlot { key, .. }
            | Self::Item { key, .. }
            | Self::BossModifier { key, .. }
            | Self::SponsorOffer { key, .. }
            | Self::LootBias { key, .. } => key,
        }
    }

    /// The finite domain; `None` for a text slot.
    pub fn options(&self) -> Option<&[String]> {
        match self {
            Self::Disposition { options, .. }
            | Self::Presence { options, .. }
            | Self::SideQuest { options, .. }
            | Self::LineVariant { options, .. }
            | Self::Item { options, .. }
            | Self::BossModifier { options, .. }
            | Self::SponsorOffer { options, .. }
            | Self::LootBias { options, .. } => Some(options),
            Self::TextSlot { .. } => None,
        }
    }

    /// The default for a choice knob; `None` for a text slot (whose default
    /// is the node's authored line).
    pub fn default_value(&self) -> Option<&str> {
        match self {
            Self::Disposition { default, .. }
            | Self::Presence { default, .. }
            | Self::SideQuest { default, .. }
            | Self::LineVariant { default, .. }
            | Self::Item { default, .. }
            | Self::BossModifier { default, .. }
            | Self::SponsorOffer { default, .. }
            | Self::LootBias { default, .. } => Some(default),
            Self::TextSlot { .. } => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Disposition { .. } => "disposition",
            Self::Presence { .. } => "presence",
            Self::SideQuest { .. } => "side_quest",
            Self::LineVariant { .. } => "line_variant",
            Self::TextSlot { .. } => "text_slot",
            Self::Item { .. } => "item",
            Self::BossModifier { .. } => "boss_modifier",
            Self::SponsorOffer { .. } => "sponsor_offer",
            Self::LootBias { .. } => "loot_bias",
        }
    }

    /// What the knob is about, for one-knob-per-target checks.
    fn target(&self) -> Option<&str> {
        match self {
            Self::Disposition { character, .. } | Self::Presence { character, .. } => {
                Some(character)
            }
            Self::SideQuest { quest, .. } => Some(quest),
            Self::LineVariant { node, .. } | Self::TextSlot { node, .. } => Some(node),
            Self::Item { .. } => None,
            Self::BossModifier { .. } => Some("boss"),
            Self::SponsorOffer { .. } => Some("shop"),
            Self::LootBias { .. } => Some("loot box"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KnobFile {
    #[serde(default)]
    pub knob: Vec<KnobDef>,
    /// Fallback adjustment rules (`rules.rs`).
    #[serde(default)]
    pub rule: Vec<super::rules::RuleDef>,
}

/// Knob values for one floor, by knob key. Missing keys take the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct KnobSet(BTreeMap<String, String>);

impl KnobSet {
    /// Every knob at its default.
    pub fn defaults() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: impl Into<String>, value: impl Into<String>) -> &mut Self {
        self.0.insert(key.into(), value.into());
        self
    }

    /// The explicit value of `key`, if the set has one.
    pub fn explicit(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Check every value against its declaration. Returns all problems, so
    /// a rejected adjustment can be repaired in one go.
    pub fn check(&self, floor: &FloorContent) -> Result<(), Vec<String>> {
        let mut issues = Vec::new();
        for (key, value) in &self.0 {
            let Some(def) = floor.knob(key) else {
                issues.push(format!("unknown knob {key:?}"));
                continue;
            };
            match def {
                KnobDef::TextSlot { max_chars, .. } => {
                    if value.trim().is_empty() || value.chars().count() > *max_chars {
                        issues.push(format!("{key}: text must be 1..={max_chars} characters"));
                    }
                    if value.chars().any(crate::world::is_forbidden_char) {
                        issues.push(format!("{key}: control characters in text"));
                    }
                }
                _ => {
                    if !def.options().unwrap_or_default().contains(value) {
                        issues.push(format!("{key}: {value:?} is not one of its options"));
                    }
                }
            }
        }
        let (rewards, budget) = (floor.rewards(self), floor.def.reward_budget);
        if rewards > budget {
            issues.push(format!(
                "rewards of up to {rewards} exceed the floor's budget of {budget}"
            ));
        }
        if issues.is_empty() {
            Ok(())
        } else {
            Err(issues)
        }
    }
}

impl FloorContent {
    pub fn knob(&self, key: &str) -> Option<&KnobDef> {
        self.knobs.iter().find(|k| k.key() == key)
    }

    /// The value `knobs` gives `key`, falling back to its default. `None`
    /// for an unknown knob, or a text slot left at its default.
    pub fn knob_value<'a>(&'a self, knobs: &'a KnobSet, key: &str) -> Option<&'a str> {
        knobs
            .explicit(key)
            .or_else(|| self.knob(key)?.default_value())
    }

    /// The disposition knob of a character, resolved.
    pub fn disposition(&self, knobs: &KnobSet, character: &str) -> Option<Disposition> {
        self.knobs.iter().find_map(|k| match k {
            KnobDef::Disposition {
                key, character: c, ..
            } if c == character => Disposition::parse(self.knob_value(knobs, key)?),
            _ => None,
        })
    }

    /// The presence knob of a character, resolved (present if none).
    /// Explicit knob values in `knobs` that contradict committed events in
    /// `world`: a dead character cannot be present, or have a disposition.
    /// Building the floor would silently skip them; an adjustment that
    /// asks for them is wrong about canon and is rejected instead.
    pub fn contradictions(&self, knobs: &KnobSet, world: &crate::world::World) -> Vec<String> {
        let dead = |c: &str| {
            world
                .known_character_by_key(c)
                .is_some_and(|c| !c.is_alive())
        };
        self.knobs
            .iter()
            .filter_map(|k| {
                let value = knobs.explicit(k.key())?;
                match k {
                    KnobDef::Presence { character, .. } if value != "absent" && dead(character) => {
                        Some(format!(
                            "{}: {character} is dead and cannot be {value}",
                            k.key()
                        ))
                    }
                    KnobDef::Disposition {
                        character, default, ..
                    } if value != default && dead(character) => {
                        Some(format!("{}: {character} is dead", k.key()))
                    }
                    _ => None,
                }
            })
            .collect()
    }

    pub fn presence(&self, knobs: &KnobSet, character: &str) -> Presence {
        self.knobs
            .iter()
            .find_map(|k| match k {
                KnobDef::Presence {
                    key, character: c, ..
                } if c == character => Presence::parse(self.knob_value(knobs, key)?),
                _ => None,
            })
            .unwrap_or(Presence::Present)
    }

    /// Whether a quest is offered on this floor (side-quest knob).
    pub fn quest_offered(&self, knobs: &KnobSet, quest: &str) -> bool {
        self.knobs.iter().all(|k| match k {
            KnobDef::SideQuest { key, quest: q, .. } if q == quest => {
                self.knob_value(knobs, key) != Some("withheld")
            }
            _ => true,
        })
    }

    /// The line a node says under `knobs`: a text slot, a variant, or the
    /// authored line.
    pub fn node_line<'a>(&'a self, knobs: &'a KnobSet, node: &str) -> Option<&'a str> {
        let (_, def) = self.dialogue_node(node)?;
        for k in &self.knobs {
            match k {
                KnobDef::TextSlot { key, node: n, .. } if n == node => {
                    if let Some(text) = knobs.explicit(key) {
                        return Some(text);
                    }
                }
                KnobDef::LineVariant { key, node: n, .. } if n == node => {
                    let variant = self.knob_value(knobs, key)?;
                    if let Some(line) = def.variants.get(variant) {
                        return Some(line);
                    }
                }
                _ => {}
            }
        }
        Some(&def.line)
    }

    /// The boss modifier picked by the knobs, if any.
    pub fn boss_modifier(&self, knobs: &KnobSet) -> Option<&super::BossModifier> {
        let value = self.knobs.iter().find_map(|k| match k {
            KnobDef::BossModifier { key, .. } => self.knob_value(knobs, key),
            _ => None,
        })?;
        self.def.boss.modifiers.iter().find(|m| m.key == value)
    }
}

impl Catalog {
    pub(super) fn validate_knobs(&self, index: usize) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let f = &fc.def;
        let bad = |msg: String| Err(ContentError::Invalid(format!("knobs: {msg}")));
        let unknown = |owner: &str, kind: &'static str, key: &str| ContentError::UnknownRef {
            owner: format!("knob {owner}"),
            kind,
            key: key.to_owned(),
        };
        super::catalog::unique("knob", fc.knobs.iter().map(KnobDef::key))?;
        let main_giver = f.quests.iter().find(|q| q.main).map(|q| q.giver.as_str());
        let mut targets = BTreeSet::new();
        for k in &fc.knobs {
            let key = k.key();
            // One knob per target and aspect; a node's line has one knob.
            let aspect = match k {
                KnobDef::LineVariant { .. } | KnobDef::TextSlot { .. } => "line",
                _ => k.kind(),
            };
            if let Some(t) = k.target()
                && !targets.insert((aspect, t))
            {
                return bad(format!("{key}: a second {aspect} knob for {t}"));
            }
            if let Some(options) = k.options() {
                let set: BTreeSet<&str> = options.iter().map(String::as_str).collect();
                if options.len() < 2 || set.len() != options.len() {
                    return bad(format!("{key}: needs two or more distinct options"));
                }
                let default = k.default_value().unwrap_or_default();
                if !set.contains(default) {
                    return bad(format!("{key}: default {default:?} is not an option"));
                }
            }
            let options = k.options().unwrap_or_default();
            match k {
                KnobDef::Disposition { character, .. } => {
                    if !f.has_character(character) {
                        return Err(unknown(key, "cast member", character));
                    }
                    for o in options {
                        match Disposition::parse(o) {
                            None => return bad(format!("{key}: unknown disposition {o:?}")),
                            Some(Disposition::Hostile)
                                if Some(character.as_str()) == main_giver =>
                            {
                                return bad(format!(
                                    "{key}: the main-quest giver cannot be hostile"
                                ));
                            }
                            Some(_) => {}
                        }
                    }
                }
                KnobDef::Presence { character, .. } => {
                    if !f.has_character(character) {
                        return Err(unknown(key, "cast member", character));
                    }
                    if Some(character.as_str()) == main_giver {
                        return bad(format!(
                            "{key}: the main-quest giver's presence is not a knob"
                        ));
                    }
                    let in_secret = f.secrets.iter().any(|sec| {
                        sec.subject.as_deref() == Some(character.as_str())
                            || sec.known_by.contains(character)
                    });
                    if in_secret {
                        return bad(format!(
                            "{key}: {character} is part of a secret and must be present"
                        ));
                    }
                    for o in options {
                        match Presence::parse(o) {
                            None => return bad(format!("{key}: unknown presence {o:?}")),
                            Some(Presence::Room(room)) if !f.has_room(room) => {
                                return bad(format!("{key}: {o} is not on every layout"));
                            }
                            Some(_) => {}
                        }
                    }
                }
                KnobDef::SideQuest { quest, .. } => {
                    let q = f
                        .quests
                        .iter()
                        .find(|q| &q.key == quest)
                        .ok_or_else(|| unknown(key, "quest", quest))?;
                    if q.main {
                        return bad(format!("{key}: the main quest is not a knob"));
                    }
                    if options.iter().any(|o| o != "offered" && o != "withheld") {
                        return bad(format!("{key}: options are offered and withheld"));
                    }
                }
                KnobDef::LineVariant { node, .. } => {
                    let (_, n) = fc
                        .dialogue_node(node)
                        .ok_or_else(|| unknown(key, "dialogue node", node))?;
                    let declared: BTreeSet<&str> = n
                        .variants
                        .keys()
                        .map(String::as_str)
                        .chain(["default"])
                        .collect();
                    let offered: BTreeSet<&str> = options.iter().map(String::as_str).collect();
                    if declared != offered {
                        return bad(format!(
                            "{key}: options must be \"default\" plus the variants of {node}"
                        ));
                    }
                }
                KnobDef::TextSlot {
                    node, max_chars, ..
                } => {
                    let (_, n) = fc
                        .dialogue_node(node)
                        .ok_or_else(|| unknown(key, "dialogue node", node))?;
                    if *max_chars == 0 || *max_chars > crate::world::limits::MAX_LINE {
                        return bad(format!(
                            "{key}: max_chars must be 1..={}",
                            crate::world::limits::MAX_LINE
                        ));
                    }
                    if n.line.chars().count() > *max_chars {
                        return bad(format!(
                            "{key}: the authored line of {node} is longer than max_chars"
                        ));
                    }
                }
                KnobDef::Item { .. } => {
                    for o in options {
                        if self.require_item(&format!("knob {key}"), o)?.quest_target {
                            return bad(format!("{key}: quest item {o} cannot be an option"));
                        }
                    }
                }
                KnobDef::SponsorOffer { .. } => {
                    let featured = f.shop.iter().flat_map(|s| &s.featured);
                    let pool: BTreeSet<&str> = featured.map(|o| o.item.as_str()).collect();
                    if let Some(o) = options.iter().find(|o| !pool.contains(o.as_str())) {
                        return Err(unknown(key, "featured offer", o));
                    }
                }
                KnobDef::LootBias { .. } => {
                    let biases = f.loot_box.iter().flat_map(|b| &b.biases);
                    let pool: BTreeSet<&str> = biases.map(|b| b.key.as_str()).collect();
                    let known = |o: &str| f.loot_box.is_some() && (o == "none" || pool.contains(o));
                    if let Some(o) = options.iter().find(|o| !known(o)) {
                        return Err(unknown(key, "loot bias", o));
                    }
                }
                KnobDef::BossModifier { .. } => {
                    for o in options.iter().filter(|o| *o != "none") {
                        if !f.boss.modifiers.iter().any(|m| &m.key == o) {
                            return Err(unknown(key, "boss modifier", o));
                        }
                    }
                }
            }
        }
        // Variants exist only to be picked by a knob.
        for tree in &fc.dialogue {
            for n in tree.nodes.iter().filter(|n| !n.variants.is_empty()) {
                let picked = fc
                    .knobs
                    .iter()
                    .any(|k| matches!(k, KnobDef::LineVariant { node, .. } if *node == n.key));
                if !picked {
                    return bad(format!(
                        "node {} has variants but no line_variant knob",
                        n.key
                    ));
                }
            }
        }
        Ok(())
    }
}
