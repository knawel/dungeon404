//! Authored dialogue trees (`content/floors/<floor>/dialogue.toml`).
//!
//! A tree belongs to one cast member. Conditions read world state and the
//! speaker's memories; effects are typed and run inside the domain
//! transaction like any other command. The file header documents the format.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use super::catalog::{Catalog, ContentError};
use crate::status::StatusKind;
use crate::world::limits;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueTree {
    /// Cast key of the speaker.
    pub character: String,
    /// Entry nodes, tried in order; the last one must have no conditions.
    pub start: Vec<String>,
    #[serde(rename = "node")]
    pub nodes: Vec<NodeDef>,
}

impl DialogueTree {
    pub fn node(&self, key: &str) -> Option<&NodeDef> {
        self.nodes.iter().find(|n| n.key == key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeDef {
    /// Unique across the campaign.
    pub key: String,
    /// Only read when the node is an entry node.
    #[serde(default)]
    pub when: Vec<Condition>,
    /// What the speaker says.
    pub line: String,
    /// Alternative lines a `line_variant` knob may pick.
    #[serde(default)]
    pub variants: BTreeMap<String, String>,
    #[serde(default, rename = "choice")]
    pub choices: Vec<ChoiceDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChoiceDef {
    /// What the player says.
    pub text: String,
    #[serde(default)]
    pub when: Vec<Condition>,
    #[serde(default)]
    pub effects: Vec<Effect>,
    /// Node to continue at; `None` ends the conversation.
    #[serde(default)]
    pub next: Option<String>,
    /// Offered at most once per campaign.
    #[serde(default)]
    pub once: bool,
    /// A negotiation check: the choice rolls, and the outcome's effects and
    /// next node apply instead of `effects` and `next` (which stay empty).
    #[serde(default)]
    pub check: Option<CheckDef>,
}

impl ChoiceDef {
    /// Every outcome this choice can have: its own effects and next node,
    /// or each outcome of its check.
    pub fn outcomes(&self) -> Vec<(&[Effect], Option<&str>)> {
        match &self.check {
            None => vec![(self.effects.as_slice(), self.next.as_deref())],
            Some(c) => [Some(&c.success), c.partial.as_ref(), Some(&c.fail)]
                .into_iter()
                .flatten()
                .map(|o| (o.effects.as_slice(), o.next.as_deref()))
                .collect(),
        }
    }

    /// The effects of the hoped-for outcome (the success of a check).
    pub fn intended_effects(&self) -> &[Effect] {
        self.check
            .as_ref()
            .map_or(self.effects.as_slice(), |c| c.success.effects.as_slice())
    }
}

/// A d20 roll plus the speaker's regard for the player (capped) plus the
/// modifiers whose conditions hold, against `difficulty`. At or above it
/// succeeds; within the partial band below it, partial (when authored);
/// otherwise it fails. The odds are shown before the player chooses.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDef {
    pub difficulty: u8,
    #[serde(default)]
    pub modifiers: Vec<ModifierDef>,
    pub success: OutcomeDef,
    #[serde(default)]
    pub partial: Option<OutcomeDef>,
    pub fail: OutcomeDef,
}

/// Leverage: `add` to the roll while `when` holds.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModifierDef {
    pub when: Condition,
    pub add: i8,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeDef {
    #[serde(default)]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub next: Option<String>,
}

/// A test over committed state. "Speaker" is the character being talked to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// The player talked to the speaker before this conversation.
    Met(bool),
    Flag(String),
    NotFlag(String),
    /// A memory the speaker holds about the player.
    Remembers(String),
    NotRemembers(String),
    QuestAvailable(String),
    QuestActive(String),
    QuestCompleted(String),
    QuestFailed(String),
    /// Left unfinished when its floor ended.
    QuestExpired(String),
    /// The player carries an item of this template.
    HasItem(String),
    LacksItem(String),
    /// A cast member or boss of this or an earlier floor, by key.
    Alive(String),
    Dead(String),
    /// The player knows this authored secret.
    Knows(String),
    NotKnows(String),
    /// The speaker's regard for the player is at least / below this.
    TrustAtLeast(i8),
    TrustBelow(i8),
    /// A knob of this floor has this value: `["knob", "value"]`.
    Knob(String, String),
    /// The player signed on as this class.
    Class(String),
    /// The speaker is hostile. A hostile character only talks through an
    /// entry node that requires `hostile = true`.
    Hostile(bool),
}

/// A typed consequence of a choice. Each runs as a domain operation.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    SetFlag(String),
    /// The speaker remembers this about the player.
    Remember(String),
    /// Change the speaker's regard for the player.
    Relationship(i8),
    /// Activate an available quest the speaker gives.
    StartQuest(String),
    /// Hand the speaker's active quest item over and complete the quest.
    CompleteQuest(String),
    /// Fail an available or active quest.
    FailQuest(String),
    /// The speaker hands the player a new item of this template.
    GiveItem(String),
    /// The speaker hands the player the item an `item` knob picks.
    GiveKnobItem(String),
    /// The player hands the speaker an item of this template.
    TakeItem(String),
    /// The player learns this authored secret.
    Reveal(String),
    /// The speaker becomes hostile; the conversation ends.
    TurnHostile,
    /// A hostile speaker stands down: it stops fighting (a boss stops
    /// guarding the exit). The conversation ends.
    StandDown,
    /// The speaker gets a status for some turns: `["exposed", 3]`.
    Status(StatusKind, u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct DialogueFile {
    pub tree: Vec<DialogueTree>,
}

/// Index of a floor's trees and nodes, built once with the catalogue.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DialogueIndex {
    /// Cast key → index into the trees.
    by_character: BTreeMap<String, usize>,
    /// Node key → (tree, node) indices.
    by_node: BTreeMap<String, (usize, usize)>,
}

impl DialogueIndex {
    pub(super) fn build(trees: &[DialogueTree]) -> Result<Self, ContentError> {
        let mut index = Self::default();
        for (t, tree) in trees.iter().enumerate() {
            if index
                .by_character
                .insert(tree.character.clone(), t)
                .is_some()
            {
                return Err(ContentError::Duplicate {
                    kind: "dialogue tree",
                    key: tree.character.clone(),
                });
            }
            for (n, node) in tree.nodes.iter().enumerate() {
                if node.key.is_empty() {
                    return Err(ContentError::Invalid("empty dialogue node key".into()));
                }
                if index.by_node.insert(node.key.clone(), (t, n)).is_some() {
                    return Err(ContentError::Duplicate {
                        kind: "dialogue node",
                        key: node.key.clone(),
                    });
                }
            }
        }
        Ok(index)
    }

    pub fn tree_index(&self, character: &str) -> Option<usize> {
        self.by_character.get(character).copied()
    }

    pub fn node_index(&self, key: &str) -> Option<(usize, usize)> {
        self.by_node.get(key).copied()
    }
}

/// Story keys set on the floors validated so far: what later floors may
/// read.
#[derive(Debug, Default)]
pub(super) struct StoryKeys {
    flags: BTreeSet<String>,
    /// Character key → memories some tree of theirs records.
    memories: BTreeMap<String, BTreeSet<String>>,
}

impl StoryKeys {
    pub(super) fn has_flag(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    /// A memory some dialogue gives `character`, or an automatic
    /// `received:<item>` one.
    pub(super) fn has_memory(&self, character: &str, memory: &str) -> bool {
        memory.starts_with("received:")
            || self
                .memories
                .get(character)
                .is_some_and(|m| m.contains(memory))
    }
}

/// Text shown to the player must fit and be printable.
pub(super) fn check_text(owner: &str, text: &str) -> Result<(), ContentError> {
    if text.trim().is_empty() || text.chars().count() > limits::MAX_LINE {
        return Err(ContentError::Invalid(format!(
            "{owner}: text must be 1..={} characters",
            limits::MAX_LINE
        )));
    }
    if text.chars().any(crate::world::is_forbidden_char) {
        return Err(ContentError::Invalid(format!(
            "{owner}: control characters in text"
        )));
    }
    Ok(())
}

impl Catalog {
    pub(super) fn validate_dialogue(
        &self,
        index: usize,
        story: &mut StoryKeys,
    ) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let f = &fc.def;
        let unknown = |owner: &str, kind: &'static str, key: &str| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind,
            key: key.to_owned(),
        };
        let bad = |msg: String| Err(ContentError::Invalid(msg));

        let mut flags_read = Vec::new();
        let mut started = BTreeSet::new();
        let mut negotiated = BTreeSet::new();
        let mut reported = BTreeSet::new();
        let mut memories_read = Vec::new();
        for tree in &fc.dialogue {
            let speaker = &tree.character;
            let owner = format!("dialogue {speaker}");
            if !f.has_character(speaker) && f.boss.key != *speaker {
                return Err(unknown(&owner, "cast member", speaker));
            }
            let in_tree = |key: &str| tree.node(key).is_some();
            let Some((last, rest)) = tree.start.split_last() else {
                return bad(format!("{owner}: no start nodes"));
            };
            for key in &tree.start {
                if !in_tree(key) {
                    return Err(unknown(&owner, "dialogue node", key));
                }
            }
            if tree.node(last).is_some_and(|n| !n.when.is_empty()) {
                return bad(format!(
                    "{owner}: the last start node {last} must have no conditions"
                ));
            }
            let entries: BTreeSet<&str> = tree.start.iter().map(String::as_str).collect();
            if entries.len() != rest.len() + 1 {
                return bad(format!("{owner}: duplicate start node"));
            }

            for node in &tree.nodes {
                let at = format!("{owner}/{}", node.key);
                check_text(&at, &node.line)?;
                for (name, variant) in &node.variants {
                    check_text(&format!("{at} variant {name}"), variant)?;
                }
                if !node.when.is_empty() && !entries.contains(node.key.as_str()) {
                    return bad(format!(
                        "{at}: conditions on a node that is not a start node"
                    ));
                }
                for (i, choice) in node.choices.iter().enumerate() {
                    let at = format!("{at}#{i}");
                    check_text(&at, &choice.text)?;
                    for c in node.when.iter().chain(&choice.when) {
                        self.check_condition(index, &at, c, &mut flags_read, &mut |m| {
                            memories_read.push((speaker.as_str(), m, owner.clone()));
                        })?;
                    }
                    if let Some(check) = &choice.check {
                        if !choice.effects.is_empty() || choice.next.is_some() {
                            return bad(format!(
                                "{at}: a check's outcomes carry its effects and next node"
                            ));
                        }
                        if !choice.once {
                            return bad(format!("{at}: a check is rolled once (once = true)"));
                        }
                        if !(limits::CHECK_DIFFICULTY).contains(&check.difficulty) {
                            return bad(format!("{at}: difficulty {}", check.difficulty));
                        }
                        if check.modifiers.len() > limits::MAX_CHECK_MODIFIERS {
                            return bad(format!("{at}: too many modifiers"));
                        }
                        for m in &check.modifiers {
                            if m.add == 0 || m.add.unsigned_abs() > limits::MAX_CHECK_MODIFIER {
                                return bad(format!("{at}: modifier {}", m.add));
                            }
                            self.check_condition(index, &at, &m.when, &mut flags_read, &mut |k| {
                                memories_read.push((speaker.as_str(), k, owner.clone()));
                            })?;
                        }
                    }
                    for (n, (effects, next)) in choice.outcomes().into_iter().enumerate() {
                        let succeeds = choice.check.is_some() && n == 0;
                        if let Some(next) = next
                            && !in_tree(next)
                        {
                            return Err(unknown(&at, "dialogue node", next));
                        }
                        let mut ends = false;
                        for e in effects {
                            match e {
                                Effect::SetFlag(k) => {
                                    story.flags.insert(k.clone());
                                }
                                Effect::Remember(k) => {
                                    story
                                        .memories
                                        .entry(speaker.clone())
                                        .or_default()
                                        .insert(k.clone());
                                }
                                Effect::Relationship(d) => {
                                    if *d == 0
                                        || d.unsigned_abs()
                                            > limits::MAX_RELATIONSHIP_DELTA.unsigned_abs()
                                    {
                                        return bad(format!("{at}: relationship delta {d}"));
                                    }
                                }
                                Effect::StartQuest(k)
                                | Effect::CompleteQuest(k)
                                | Effect::FailQuest(k) => {
                                    let q = f
                                        .quests
                                        .iter()
                                        .find(|q| &q.key == k)
                                        .ok_or_else(|| unknown(&at, "quest", k))?;
                                    match (e, &q.negotiate) {
                                        (Effect::StartQuest(_), _) if q.giver != *speaker => {
                                            return bad(format!(
                                                "{at}: only the giver {} can start {k}",
                                                q.giver
                                            ));
                                        }
                                        (Effect::StartQuest(_), _) => {
                                            started.insert(k.as_str());
                                        }
                                        (Effect::CompleteQuest(_), None) if q.giver != *speaker => {
                                            return bad(format!(
                                                "{at}: only the giver {} can complete {k}",
                                                q.giver
                                            ));
                                        }
                                        (Effect::CompleteQuest(_), Some(with)) => {
                                            if with != speaker || choice.check.is_none() {
                                                return bad(format!(
                                                    "{at}: {k} is completed by a check in {with}'s dialogue"
                                                ));
                                            }
                                            if succeeds {
                                                negotiated.insert(k.as_str());
                                            }
                                        }
                                        (Effect::CompleteQuest(_), None) => {
                                            reported.insert(k.as_str());
                                        }
                                        _ => {}
                                    }
                                }
                                Effect::GiveItem(t) => {
                                    let item = self.require_item(&at, t)?;
                                    if item.quest_target {
                                        return bad(format!("{at}: cannot give quest item {t}"));
                                    }
                                    if !choice.once {
                                        return bad(format!(
                                            "{at}: a choice that gives an item must be once"
                                        ));
                                    }
                                }
                                Effect::GiveKnobItem(k) => {
                                    if !matches!(fc.knob(k), Some(super::KnobDef::Item { .. })) {
                                        return Err(unknown(&at, "item knob", k));
                                    }
                                    if !choice.once {
                                        return bad(format!(
                                            "{at}: a choice that gives an item must be once"
                                        ));
                                    }
                                }
                                Effect::TakeItem(t) => {
                                    self.require_item(&at, t)?;
                                }
                                Effect::Reveal(k) => {
                                    if !self.secret_upto(index, k) {
                                        return Err(unknown(&at, "secret", k));
                                    }
                                }
                                Effect::TurnHostile | Effect::StandDown => ends = true,
                                Effect::Status(_, turns) => {
                                    if !(1..=limits::MAX_STATUS_TURNS).contains(turns) {
                                        return bad(format!("{at}: status for {turns} turns"));
                                    }
                                }
                            }
                        }
                        if ends && next.is_some() {
                            return bad(format!(
                                "{at}: turn_hostile and stand_down end the conversation"
                            ));
                        }
                    }
                }
            }
            // Every node can be reached from an entry (conditions ignored).
            let mut seen: BTreeSet<&str> = BTreeSet::new();
            let mut todo: Vec<&str> = tree.start.iter().map(String::as_str).collect();
            while let Some(key) = todo.pop() {
                if seen.insert(key)
                    && let Some(node) = tree.node(key)
                {
                    todo.extend(
                        node.choices
                            .iter()
                            .flat_map(ChoiceDef::outcomes)
                            .filter_map(|(_, next)| next),
                    );
                }
            }
            if let Some(n) = tree.nodes.iter().find(|n| !seen.contains(n.key.as_str())) {
                return bad(format!("{owner}: node {} is unreachable", n.key));
            }
        }
        for key in f
            .cast
            .iter()
            .map(|c| &c.key)
            .chain(f.returning.iter().map(|r| &r.key))
        {
            if fc.dialogue_index.tree_index(key).is_none() {
                return bad(format!("cast member {key} has no dialogue tree"));
            }
        }
        // Flags and memories are read on this floor or set on it or earlier.
        for flag in flags_read {
            if !story.flags.contains(flag) {
                return bad(format!("dialogue: flag {flag:?} is read but never set"));
            }
        }
        for (speaker, m, owner) in memories_read {
            // Memories the engine records itself on a hand-over.
            let set = story
                .memories
                .get(speaker)
                .is_some_and(|set| set.contains(m));
            if !set && !m.starts_with("received:") {
                return bad(format!("{owner}: memory {m:?} is read but never set"));
            }
        }
        // Solvability: every authored quest can be started in conversation.
        for q in &f.quests {
            if !started.contains(q.key.as_str()) {
                return bad(format!("quest {} is never started in dialogue", q.key));
            }
            if q.negotiate.is_some() && !negotiated.contains(q.key.as_str()) {
                return bad(format!(
                    "negotiate quest {} is never completed by a successful check",
                    q.key
                ));
            }
            // Nothing to hand over, so only the conversation can end it.
            if q.investigate.is_some() && !reported.contains(q.key.as_str()) {
                return bad(format!(
                    "investigate quest {} is never completed in its giver's dialogue",
                    q.key
                ));
            }
        }
        Ok(())
    }

    pub(super) fn check_condition<'c>(
        &self,
        index: usize,
        at: &str,
        c: &'c Condition,
        flags: &mut Vec<&'c str>,
        memories: &mut dyn FnMut(&'c str),
    ) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let unknown = |kind: &'static str, key: &str| ContentError::UnknownRef {
            owner: at.to_owned(),
            kind,
            key: key.to_owned(),
        };
        match c {
            Condition::Met(_)
            | Condition::TrustAtLeast(_)
            | Condition::TrustBelow(_)
            | Condition::Hostile(_) => {}
            Condition::Class(k) => {
                if self.class(k).is_none() {
                    return Err(unknown("class", k));
                }
            }
            Condition::Knob(key, value) => {
                let def = fc.knob(key).ok_or_else(|| unknown("knob", key))?;
                if !def.options().unwrap_or_default().contains(value) {
                    return Err(ContentError::Invalid(format!(
                        "{at}: {value:?} is not an option of knob {key}"
                    )));
                }
            }
            Condition::Flag(k) | Condition::NotFlag(k) => flags.push(k),
            Condition::Remembers(k) | Condition::NotRemembers(k) => memories(k),
            Condition::QuestAvailable(k)
            | Condition::QuestActive(k)
            | Condition::QuestCompleted(k)
            | Condition::QuestFailed(k)
            | Condition::QuestExpired(k) => {
                if !self.quest_upto(index, k) {
                    return Err(unknown("quest", k));
                }
            }
            Condition::HasItem(t) | Condition::LacksItem(t) => {
                self.require_item(at, t)?;
            }
            Condition::Alive(k) | Condition::Dead(k) => {
                if !self.character_upto(index, k) {
                    return Err(unknown("character", k));
                }
            }
            Condition::Knows(k) | Condition::NotKnows(k) => {
                if !self.secret_upto(index, k) {
                    return Err(unknown("secret", k));
                }
            }
        }
        Ok(())
    }
}
