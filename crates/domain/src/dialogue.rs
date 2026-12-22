//! Conversations over authored dialogue trees: read-only evaluation of
//! conditions and effect preconditions. Effects themselves run inside the
//! world transaction (`world.rs`), so a choice commits atomically.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::character::Character;
use crate::content::{self, CheckDef, ChoiceDef, Condition, DialogueTree, Effect, NodeDef};
use crate::ids::CharacterId;
use crate::item::ItemLocation;
use crate::knowledge::Party;
use crate::quest::{QuestPrimitive, QuestStatus};
use crate::world::World;

/// The conversation in progress: who and which node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub with: CharacterId,
    pub node: String,
}

/// A choice the player can take now. `option` is its position in
/// [`World::dialogue_options`], the value `PlayerCommand::Choose` takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogueOption {
    pub option: u8,
    /// Index of the choice within its authored node.
    pub choice: u32,
    pub text: &'static str,
    /// For a negotiation check: the odds, shown before choosing.
    pub odds: Option<CheckOdds>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckOutcome {
    Success,
    Partial,
    Fail,
}

/// The exact odds of a check, in twentieths (one per face of the d20).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckOdds {
    /// Added to the roll: capped regard plus the modifiers that hold.
    pub bonus: i16,
    pub difficulty: u8,
    /// The lowest total that is a partial success, if the check has one.
    pub partial_from: Option<i16>,
    pub success: u8,
    pub partial: u8,
    pub fail: u8,
}

impl CheckOdds {
    pub fn outcome(&self, roll: u8) -> CheckOutcome {
        let total = i16::from(roll) + self.bonus;
        if total >= i16::from(self.difficulty) {
            CheckOutcome::Success
        } else if self.partial_from.is_some_and(|p| total >= p) {
            CheckOutcome::Partial
        } else {
            CheckOutcome::Fail
        }
    }

    pub fn percent(twentieths: u8) -> u8 {
        twentieths.saturating_mul(5)
    }
}

/// Journal key of an authored choice, for `once` bookkeeping.
pub fn choice_key(node: &str, choice: u32) -> String {
    format!("{node}#{choice}")
}

impl World {
    pub fn conversation(&self) -> Option<&Conversation> {
        self.conversation_state()
    }

    /// The speaker's tree, if the character is authored and has one.
    pub fn dialogue_tree(&self, id: CharacterId) -> Option<&'static DialogueTree> {
        let key = self.character(id)?.key.as_deref()?;
        self.floor_content().dialogue_tree(key)
    }

    /// The node the conversation is at.
    pub fn current_node(&self) -> Option<&'static NodeDef> {
        let c = self.conversation()?;
        self.floor_content().dialogue_node(&c.node).map(|(_, n)| n)
    }

    /// What `node` says on this floor: the authored line or a
    /// knob-picked variant, after the text slot's remark if there is one.
    pub fn node_line(&self, node: &'static NodeDef) -> Cow<'_, str> {
        self.floor_content()
            .node_line(self.knobs(), &node.key)
            .unwrap_or(Cow::Borrowed(&node.line))
    }

    /// The first entry node of `speaker`'s tree whose conditions hold.
    pub fn entry_node(&self, speaker: &Character) -> Option<&'static NodeDef> {
        let tree = self
            .floor_content()
            .dialogue_tree(speaker.key.as_deref()?)?;
        tree.start
            .iter()
            .filter_map(|k| tree.node(k))
            .find(|n| n.when.iter().all(|c| self.condition_holds(speaker, c)))
    }

    /// Whether `c` will talk now: a friendly character with a tree, or a
    /// hostile one whose entry node asks for `hostile = true`.
    pub fn will_talk(&self, c: &Character) -> bool {
        self.entry_node(c)
            .is_some_and(|n| !c.is_hostile() || n.when.contains(&Condition::Hostile(true)))
    }

    /// Choices available at the current node, in authored order.
    pub fn dialogue_options(&self) -> Vec<DialogueOption> {
        let (Some(conv), Some(node)) = (self.conversation(), self.current_node()) else {
            return Vec::new();
        };
        let Some(speaker) = self.character(conv.with) else {
            return Vec::new();
        };
        self.available_choices(speaker, node)
            .into_iter()
            .zip(0u8..)
            .map(|((choice, def), option)| DialogueOption {
                option,
                choice,
                text: def.text.as_str(),
                odds: def.check.as_ref().map(|c| self.check_odds(speaker, c)),
            })
            .collect()
    }

    pub(crate) fn available_choices(
        &self,
        speaker: &Character,
        node: &'static NodeDef,
    ) -> Vec<(u32, &'static ChoiceDef)> {
        node.choices
            .iter()
            .zip(0u32..)
            .filter(|(c, i)| self.choice_available(speaker, &node.key, *i, c))
            .map(|(c, i)| (i, c))
            .take(usize::from(u8::MAX))
            .collect()
    }

    /// The odds of `check` against `speaker` as things stand.
    pub fn check_odds(&self, speaker: &Character, check: &CheckDef) -> CheckOdds {
        let rules = content::rules().negotiation;
        let cap = i16::from(rules.regard_cap);
        let regard = i16::from(self.relationship(Party::Character(speaker.id), Party::Player))
            .clamp(-cap, cap);
        let bonus = regard
            + check
                .modifiers
                .iter()
                .filter(|m| self.condition_holds(speaker, &m.when))
                .map(|m| i16::from(m.add))
                .sum::<i16>();
        let mut odds = CheckOdds {
            bonus,
            difficulty: check.difficulty,
            partial_from: check
                .partial
                .as_ref()
                .map(|_| i16::from(check.difficulty) - i16::from(rules.partial_band)),
            success: 0,
            partial: 0,
            fail: 0,
        };
        for roll in 1..=20 {
            match odds.outcome(roll) {
                CheckOutcome::Success => odds.success += 1,
                CheckOutcome::Partial => odds.partial += 1,
                CheckOutcome::Fail => odds.fail += 1,
            }
        }
        odds
    }

    fn choice_available(
        &self,
        speaker: &Character,
        node: &str,
        index: u32,
        choice: &ChoiceDef,
    ) -> bool {
        (!choice.once || !self.choice_taken(&choice_key(node, index)))
            && choice.when.iter().all(|c| self.condition_holds(speaker, c))
            && choice
                .outcomes()
                .iter()
                .flat_map(|(effects, _)| effects.iter())
                .all(|e| self.effect_applicable(speaker, e))
    }

    pub fn condition_holds(&self, speaker: &Character, condition: &Condition) -> bool {
        let quest_is = |key: &str, status: QuestStatus| {
            self.quest_by_key(key).is_some_and(|q| q.status == status)
        };
        let carries = |template: &str| self.inventory().any(|i| i.template == template);
        let alive = |key: &str| {
            self.known_character_by_key(key)
                .is_some_and(Character::is_alive)
        };
        let knows = |key: &str| {
            self.facts()
                .find(|f| f.key.as_deref() == Some(key))
                .is_some_and(|f| self.player_knows(f.id))
        };
        let trust = self.relationship(Party::Character(speaker.id), Party::Player);
        match condition {
            Condition::Met(met) => {
                let current = u32::from(self.conversation().is_some_and(|c| c.with == speaker.id));
                (speaker.interactions.saturating_sub(current) > 0) == *met
            }
            Condition::Flag(f) => self.has_flag(f),
            Condition::NotFlag(f) => !self.has_flag(f),
            Condition::Remembers(m) => speaker.memories.contains(m),
            Condition::NotRemembers(m) => !speaker.memories.contains(m),
            Condition::QuestAvailable(k) => quest_is(k, QuestStatus::Available),
            Condition::QuestActive(k) => quest_is(k, QuestStatus::Active),
            Condition::QuestCompleted(k) => quest_is(k, QuestStatus::Completed),
            Condition::QuestFailed(k) => quest_is(k, QuestStatus::Failed),
            Condition::QuestExpired(k) => quest_is(k, QuestStatus::Expired),
            Condition::HasItem(t) => carries(t),
            Condition::LacksItem(t) => !carries(t),
            Condition::Alive(k) => alive(k),
            Condition::Dead(k) => !alive(k),
            Condition::Knows(k) => knows(k),
            Condition::NotKnows(k) => !knows(k),
            Condition::TrustAtLeast(n) => trust >= *n,
            Condition::TrustBelow(n) => trust < *n,
            Condition::Knob(key, value) => {
                self.floor_content().knob_value(self.knobs(), key) == Some(value.as_str())
            }
            Condition::Class(class) => self.player().class.as_deref() == Some(class.as_str()),
            Condition::Hostile(h) => speaker.is_hostile() == *h,
        }
    }

    /// Whether `effect` could apply now. A choice is only offered when all
    /// of its effects can, so a committed choice never half-applies.
    pub fn effect_applicable(&self, speaker: &Character, effect: &Effect) -> bool {
        let quest = |key: &str| self.quest_by_key(key);
        match effect {
            Effect::StartQuest(k) => quest(k).is_some_and(|q| {
                let active: Vec<_> = self
                    .quests()
                    .filter(|q| q.status == QuestStatus::Active)
                    .collect();
                q.status == QuestStatus::Available
                    && q.giver == speaker.id
                    && active.len() < content::rules().limits.max_active_quests
                    && !active.iter().any(|a| a.giver == speaker.id)
            }),
            Effect::CompleteQuest(k) => quest(k).is_some_and(|q| {
                q.status == QuestStatus::Active
                    && match q.primitive {
                        QuestPrimitive::Retrieve { item, .. } => {
                            q.giver == speaker.id
                                && self
                                    .item(item)
                                    .is_some_and(|i| i.location == ItemLocation::Player)
                        }
                        QuestPrimitive::Negotiate { with } => with == speaker.id,
                        QuestPrimitive::Investigate { fact } => {
                            q.giver == speaker.id && self.player_knows(fact)
                        }
                    }
            }),
            Effect::FailQuest(k) => quest(k)
                .is_some_and(|q| matches!(q.status, QuestStatus::Available | QuestStatus::Active)),
            Effect::TakeItem(t) => self.inventory().any(|i| i.template == *t),
            Effect::SetFlag(_)
            | Effect::Remember(_)
            | Effect::Relationship(_)
            | Effect::Reveal(_)
            | Effect::TurnHostile
            | Effect::Status(..)
            // With full pockets it is put at the player's feet: the choice
            // must not disappear without a word.
            | Effect::GiveItem(_)
            | Effect::GiveKnobItem(_) => true,
            Effect::StandDown => speaker.is_hostile(),
        }
    }
}
