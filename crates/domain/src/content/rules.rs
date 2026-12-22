//! Fallback adjustment rules (`[[rule]]` in a floor's `knobs.toml`).
//!
//! The deterministic fallback adjuster reads the report on the floor just
//! finished and sets the next floor's knobs: start from the defaults, then
//! apply every rule whose conditions all hold, in file order (a later rule
//! overrides an earlier one on the same knob). Validation guarantees every
//! value is in its knob's domain, so the result is always a valid
//! `KnobSet`. Text slots are never set by rules: they keep their authored
//! lines unless the model writes them.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::catalog::{Catalog, ContentError, FloorContent};
use super::dialogue::StoryKeys;
use super::knobs::{KnobDef, KnobSet};
use crate::item::Slot;
use crate::quest::QuestStatus;
use crate::report::{CharacterState, FloorReport, HabitTag};

/// One rule: when every condition holds, set these knobs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleDef {
    /// Short name, shown with the adjustment ("why floor 2 looks like this").
    pub key: String,
    #[serde(default)]
    pub when: Vec<ReportCondition>,
    pub set: BTreeMap<String, String>,
}

/// A condition on the report of the floor just finished. Characters,
/// flags, memories, secrets and tags are campaign-wide; quests are the
/// finished floor's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReportCondition {
    Flag(String),
    NotFlag(String),
    /// `[character, memory]`
    Remembers(String, String),
    NotRemembers(String, String),
    /// The player completed a quest of theirs.
    Helped(String),
    /// The player failed a quest of theirs.
    LetDown(String),
    Talked(String),
    Alive(String),
    Hostile(String),
    Dead(String),
    /// `[character, regard]`
    RegardAtLeast(String, i8),
    RegardBelow(String, i8),
    QuestCompleted(String),
    QuestFailed(String),
    /// Placed but neither completed nor failed.
    QuestUnfinished(String),
    Knows(String),
    NotKnows(String),
    Tag(HabitTag),
    NotTag(HabitTag),
    /// Carries an item of this template.
    Carries(String),
    /// Signed on as this class.
    Class(String),
    /// Wears something in this slot.
    Wearing(Slot),
    NotWearing(Slot),
    /// Earned this achievement (on any floor).
    Achievement(String),
}

impl ReportCondition {
    pub fn holds(&self, r: &FloorReport) -> bool {
        let who = |k: &str| r.characters.iter().find(|c| c.key == k);
        let quest = |k: &str| r.quests.iter().find(|q| q.key == k).and_then(|q| q.status);
        let knows = |k: &str| r.secrets.iter().any(|s| s.key == k && s.player_knows);
        let remembers =
            |c: &str, m: &str| who(c).is_some_and(|c| c.memories.iter().any(|x| x == m));
        let state = |c: &str, s: CharacterState| who(c).is_some_and(|c| c.state == s);
        let wears = |s: Slot| r.inventory.iter().any(|i| i.worn == Some(s));
        match self {
            Self::Flag(f) => r.flags.contains(f),
            Self::NotFlag(f) => !r.flags.contains(f),
            Self::Remembers(c, m) => remembers(c, m),
            Self::NotRemembers(c, m) => !remembers(c, m),
            Self::Helped(c) => who(c).is_some_and(|c| c.helped),
            Self::LetDown(c) => who(c).is_some_and(|c| c.let_down),
            Self::Talked(c) => who(c).is_some_and(|c| c.talked),
            Self::Alive(c) => state(c, CharacterState::Alive),
            Self::Hostile(c) => state(c, CharacterState::Hostile),
            Self::Dead(c) => state(c, CharacterState::Dead),
            Self::RegardAtLeast(c, n) => who(c).is_some_and(|c| c.regard >= *n),
            Self::RegardBelow(c, n) => who(c).is_some_and(|c| c.regard < *n),
            Self::QuestCompleted(q) => quest(q) == Some(QuestStatus::Completed),
            Self::QuestFailed(q) => quest(q) == Some(QuestStatus::Failed),
            Self::QuestUnfinished(q) => matches!(
                quest(q),
                Some(QuestStatus::Available | QuestStatus::Active | QuestStatus::Expired)
            ),
            Self::Knows(s) => knows(s),
            Self::NotKnows(s) => !knows(s),
            Self::Tag(t) => r.tags.contains(t),
            Self::NotTag(t) => !r.tags.contains(t),
            Self::Class(c) => r.player.class.as_deref() == Some(c),
            Self::Wearing(s) => wears(*s),
            Self::NotWearing(s) => !wears(*s),
            Self::Achievement(a) => r.achievements.contains(a),
            Self::Carries(t) => r.inventory.iter().any(|i| &i.template == t),
        }
    }
}

/// What the fallback adjuster decided, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackAdjustment {
    pub knobs: KnobSet,
    /// Keys of the rules that fired, in order.
    pub fired: Vec<String>,
}

impl FloorContent {
    /// The fallback adjustment for this floor after `report` (the report on
    /// the floor before it). Pure and total.
    pub fn fallback(&self, report: &FloorReport) -> FallbackAdjustment {
        let mut knobs = KnobSet::defaults();
        let mut fired = Vec::new();
        for rule in &self.rules {
            if rule.when.iter().all(|c| c.holds(report)) {
                for (k, v) in &rule.set {
                    knobs.set(k.clone(), v.clone());
                }
                fired.push(rule.key.clone());
            }
        }
        // Validation makes this unreachable; never hand on an invalid set.
        if knobs.check(self).is_err() {
            return FallbackAdjustment {
                knobs: KnobSet::defaults(),
                fired: Vec::new(),
            };
        }
        FallbackAdjustment { knobs, fired }
    }
}

impl Catalog {
    /// Rules of floor `index` read the report on floor `index - 1`, so
    /// every reference must exist by then; `story` holds the flags and
    /// memories of the floors before `index`.
    pub(super) fn validate_rules(
        &self,
        index: usize,
        story: &StoryKeys,
    ) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let owner = |rule: &str| format!("floors/{}/knobs rule {rule}", fc.key);
        let bad =
            |rule: &str, msg: String| Err(ContentError::Invalid(format!("{}: {msg}", owner(rule))));
        let unknown = |rule: &str, kind: &'static str, key: &str| ContentError::UnknownRef {
            owner: owner(rule),
            kind,
            key: key.to_owned(),
        };
        if index == 0 {
            if let Some(r) = fc.rules.first() {
                return bad(&r.key, "the first floor has no report to read".into());
            }
            return Ok(());
        }
        let prev = index - 1;
        super::catalog::unique("rule", fc.rules.iter().map(|r| r.key.as_str()))?;
        for rule in &fc.rules {
            let r = rule.key.as_str();
            if rule.set.is_empty() {
                return bad(r, "sets nothing".into());
            }
            for (k, v) in &rule.set {
                let Some(knob) = fc.knobs.iter().find(|d| d.key() == k) else {
                    return Err(unknown(r, "knob", k));
                };
                if matches!(knob, KnobDef::TextSlot { .. }) {
                    return bad(r, format!("{k} is a text slot; rules keep authored text"));
                }
                if !knob.options().is_some_and(|o| o.contains(v)) {
                    return bad(r, format!("{v:?} is not an option of {k}"));
                }
            }
            for c in &rule.when {
                self.validate_condition(&owner(r), prev, story, c)?;
            }
        }
        Ok(())
    }

    /// Every reference of `c` must exist by the end of floor `finished`,
    /// whose report it reads.
    pub(super) fn validate_condition(
        &self,
        owner: &str,
        finished: usize,
        story: &StoryKeys,
        c: &ReportCondition,
    ) -> Result<(), ContentError> {
        let unknown = |kind: &'static str, key: &str| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind,
            key: key.to_owned(),
        };
        let character = |c: &str| {
            self.character_upto(finished, c)
                .then_some(())
                .ok_or_else(|| unknown("character", c))
        };
        match c {
            ReportCondition::Flag(f) | ReportCondition::NotFlag(f) => {
                if !story.has_flag(f) {
                    return Err(unknown("flag", f));
                }
            }
            ReportCondition::Remembers(ch, m) | ReportCondition::NotRemembers(ch, m) => {
                character(ch)?;
                if !story.has_memory(ch, m) {
                    return Err(unknown("memory", m));
                }
            }
            ReportCondition::Helped(ch)
            | ReportCondition::LetDown(ch)
            | ReportCondition::Talked(ch)
            | ReportCondition::Alive(ch)
            | ReportCondition::Hostile(ch)
            | ReportCondition::Dead(ch)
            | ReportCondition::RegardAtLeast(ch, _)
            | ReportCondition::RegardBelow(ch, _) => character(ch)?,
            ReportCondition::QuestCompleted(q)
            | ReportCondition::QuestFailed(q)
            | ReportCondition::QuestUnfinished(q) => {
                if !self.floors[finished].def.quests.iter().any(|d| &d.key == q) {
                    return Err(unknown("quest of the previous floor", q));
                }
            }
            ReportCondition::Knows(s) | ReportCondition::NotKnows(s) => {
                if !self.secret_upto(finished, s) {
                    return Err(unknown("secret", s));
                }
            }
            ReportCondition::Carries(t) => {
                if !self.items.iter().any(|i| &i.key == t) {
                    return Err(unknown("item", t));
                }
            }
            ReportCondition::Class(k) => {
                if self.class(k).is_none() {
                    return Err(unknown("class", k));
                }
            }
            ReportCondition::Achievement(k) => {
                let known = self
                    .upto(finished)
                    .any(|f| f.def.achievements.iter().any(|a| &a.key == k));
                if !known {
                    return Err(unknown("achievement", k));
                }
            }
            ReportCondition::Tag(_)
            | ReportCondition::NotTag(_)
            | ReportCondition::Wearing(_)
            | ReportCondition::NotWearing(_) => {}
        }
        Ok(())
    }
}
