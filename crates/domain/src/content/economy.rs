//! Credits, achievements, the sponsor shop and loot boxes.
//!
//! A floor's `reward_budget` caps, in points, everything these can hand out
//! in the worst case: 1 XP, 1 credit and 1 point of item value (`value` in
//! `items.toml`) each count one. Loose items and authored gifts are part of
//! the floor's fixed design and stay outside it; an item a knob picks is
//! inside, so an adjustment cannot buy the player more than the author
//! allowed ([`FloorContent::rewards`], checked by `KnobSet::check`).

use std::collections::BTreeMap;

use serde::Deserialize;

use super::catalog::{Catalog, ContentError, FloorContent, unique};
use super::dialogue::{Effect, StoryKeys};
use super::knobs::{KnobDef, KnobSet};
use super::rules::ReportCondition;
use crate::character::ActionPolicy;
use crate::item::ItemKind;
use crate::quest::RewardTier;

/// Credits paid for a completed quest, by reward tier (`rules.toml`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreditRules {
    pub quest_minor: u32,
    pub quest_standard: u32,
    pub quest_major: u32,
}

impl CreditRules {
    pub fn quest(&self, tier: RewardTier) -> u32 {
        match tier {
            RewardTier::Minor => self.quest_minor,
            RewardTier::Standard => self.quest_standard,
            RewardTier::Major => self.quest_major,
        }
    }
}

/// Awarded on leaving the floor, when every condition holds on its report.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AchievementDef {
    pub key: String,
    pub name: String,
    pub caption: String,
    pub when: Vec<ReportCondition>,
    pub credits: u32,
}

/// The sponsor shop of the intermission before a floor. One of each offer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopDef {
    pub name: String,
    pub pitch: String,
    #[serde(rename = "offer")]
    pub offers: Vec<OfferDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfferDef {
    pub item: String,
    pub price: u32,
}

/// The free loot box of the intermission before a floor.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootBoxDef {
    pub name: String,
    pub pitch: String,
    #[serde(rename = "entry")]
    pub entries: Vec<LootEntry>,
}

/// One prize: an item or credits. Chances are whole percentages that add
/// up to 100, so the odds shown are exactly the odds rolled.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootEntry {
    pub chance: u8,
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub credits: u32,
}

impl LootBoxDef {
    /// The prize for a d100 roll.
    pub fn prize(&self, roll: u8) -> Option<&LootEntry> {
        let mut upto = 0u8;
        self.entries.iter().find(|e| {
            upto = upto.saturating_add(e.chance);
            roll <= upto
        })
    }
}

/// What a floor can pay out, computed once with the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RewardTable {
    /// Quests, bounties, achievements, shop stock and the best box prize.
    fixed: u32,
    /// Item knob → how many choices hand its item over.
    gifts: BTreeMap<String, u32>,
    /// Value of every item an item knob may pick.
    values: BTreeMap<String, u32>,
}

impl FloorContent {
    /// The most this floor can hand out with `knobs`, in budget points.
    pub fn rewards(&self, knobs: &KnobSet) -> u32 {
        self.rewards_with(|key| self.knob_value(knobs, key).map(|v| self.item_value(v)))
    }

    fn item_value(&self, item: &str) -> u32 {
        self.reward_table.values.get(item).copied().unwrap_or(0)
    }

    fn rewards_with(&self, value: impl Fn(&str) -> Option<u32>) -> u32 {
        self.reward_table
            .gifts
            .iter()
            .map(|(knob, n)| value(knob).unwrap_or(0).saturating_mul(*n))
            .fold(self.reward_table.fixed, u32::saturating_add)
    }
}

impl Catalog {
    /// Fill in every floor's [`RewardTable`]. Unknown references count
    /// nothing here; validation reports them.
    pub(super) fn tabulate_rewards(&mut self) {
        let tables: Vec<RewardTable> = self.floors.iter().map(|f| self.reward_table(f)).collect();
        for (f, t) in self.floors.iter_mut().zip(tables) {
            f.reward_table = t;
        }
    }

    fn reward_table(&self, fc: &FloorContent) -> RewardTable {
        let f = &fc.def;
        let value = |key: &str| self.item(key).map_or(0, |t| t.value);
        let bounty = |key: &str| self.archetype(key).map_or(0, |a| a.credits);
        let quests = f.quests.iter().map(|q| {
            q.reward
                .xp()
                .saturating_add(self.rules.credits.quest(q.reward))
        });
        let achievements = f.achievements.iter().map(|a| a.credits);
        let shop = f
            .shop
            .iter()
            .flat_map(|s| &s.offers)
            .map(|o| value(&o.item));
        let best_prize = f
            .loot_box
            .iter()
            .flat_map(|b| &b.entries)
            .map(|e| e.item.as_deref().map_or(e.credits, value))
            .max()
            .unwrap_or(0);
        let fixed = quests
            .chain(achievements)
            .chain(shop)
            .chain([bounty(&f.enemy), bounty(&f.boss.archetype), best_prize])
            .fold(0, u32::saturating_add);

        let mut gifts: BTreeMap<String, u32> = BTreeMap::new();
        let choices = fc
            .dialogue
            .iter()
            .flat_map(|t| &t.nodes)
            .flat_map(|n| &n.choices);
        for (effects, _) in choices.flat_map(|c| c.outcomes()) {
            for e in effects {
                if let Effect::GiveKnobItem(k) = e {
                    *gifts.entry(k.clone()).or_default() += 1;
                }
            }
        }
        let values = fc
            .knobs
            .iter()
            .filter(|k| matches!(k, KnobDef::Item { .. }))
            .flat_map(|k| k.options().unwrap_or_default())
            .map(|o| (o.clone(), value(o)))
            .collect();
        RewardTable {
            fixed,
            gifts,
            values,
        }
    }

    /// `story` holds the flags and memories up to and including this floor.
    pub(super) fn validate_economy(
        &self,
        index: usize,
        story: &StoryKeys,
    ) -> Result<(), ContentError> {
        let fc = &self.floors[index];
        let f = &fc.def;
        let owner = format!("floors/{}", fc.key);
        let bad = |msg: String| Err(ContentError::Invalid(format!("{owner}: {msg}")));
        let text = |t: &str, max: usize| {
            !t.trim().is_empty()
                && t.chars().count() <= max
                && !t.contains('\n')
                && !t.chars().any(crate::world::is_forbidden_char)
        };

        for a in &f.achievements {
            let at = format!("{owner} achievement {}", a.key);
            if !text(&a.name, 40) || !text(&a.caption, 120) {
                return bad(format!("achievement {}: name or caption", a.key));
            }
            if a.when.is_empty() || a.credits == 0 {
                return bad(format!(
                    "achievement {} needs conditions and credits",
                    a.key
                ));
            }
            for c in &a.when {
                // An achievement is shown to the player, so it must not
                // hinge on anything the player cannot see.
                if matches!(
                    c,
                    ReportCondition::RegardAtLeast(..)
                        | ReportCondition::RegardBelow(..)
                        | ReportCondition::NotKnows(_)
                ) {
                    return bad(format!("achievement {} would reveal hidden facts", a.key));
                }
                self.validate_condition(&at, index, story, c)?;
            }
        }

        if index == 0 && (f.shop.is_some() || f.loot_box.is_some()) {
            return bad("no intermission precedes the first floor".into());
        }
        if let Some(s) = &f.shop {
            if !text(&s.name, 40) || !text(&s.pitch, 120) || !(1..=9).contains(&s.offers.len()) {
                return bad("the shop needs a name, a pitch and 1..9 offers".into());
            }
            unique("shop offer", s.offers.iter().map(|o| o.item.as_str()))?;
            for o in &s.offers {
                let value = self.require_reward_item(&owner, &o.item)?;
                if o.price < value || o.price > 999 {
                    return bad(format!("{} must cost {value}..999", o.item));
                }
            }
        }
        if let Some(b) = &f.loot_box {
            if !text(&b.name, 40) || !text(&b.pitch, 120) {
                return bad("the loot box needs a name and a pitch".into());
            }
            let total: u32 = b.entries.iter().map(|e| u32::from(e.chance)).sum();
            if total != 100 || b.entries.iter().any(|e| e.chance == 0) {
                return bad(format!("loot box chances add up to {total}, not 100"));
            }
            for e in &b.entries {
                match &e.item {
                    Some(item) if e.credits == 0 => {
                        self.require_reward_item(&owner, item)?;
                    }
                    None if e.credits > 0 => {}
                    _ => return bad("a loot box entry is either an item or credits".into()),
                }
            }
        }
        for k in &fc.knobs {
            if let KnobDef::Item { options, .. } = k {
                for o in options {
                    self.require_reward_item(&owner, o)?;
                }
            }
        }

        // The defaults and anything the fallback rules can set must fit;
        // other knob sets are checked when they are proposed.
        let worst = fc.rewards_with(|key| {
            let set = fc.rules.iter().filter_map(|r| r.set.get(key));
            fc.knob(key)
                .and_then(KnobDef::default_value)
                .into_iter()
                .chain(set.map(String::as_str))
                .map(|v| fc.item_value(v))
                .max()
        });
        if worst > f.reward_budget {
            return bad(format!(
                "rewards of up to {worst} exceed the budget of {}",
                f.reward_budget
            ));
        }
        Ok(())
    }

    /// An item that may be sold, won or granted by a knob; returns its value.
    fn require_reward_item(&self, owner: &str, key: &str) -> Result<u32, ContentError> {
        let t = self.require_item(owner, key)?;
        if t.value == 0 || t.quest_target || matches!(t.kind, ItemKind::Key | ItemKind::Note) {
            return Err(ContentError::Invalid(format!(
                "{owner}: {key} cannot be a reward (it needs a value and must not be a key, note or quest item)"
            )));
        }
        Ok(t.value)
    }

    /// Only hostile archetypes carry a bounty: killing cast never pays.
    pub(super) fn validate_bounties(&self) -> Result<(), ContentError> {
        match self
            .archetypes
            .iter()
            .find(|a| a.credits > 0 && a.policy == ActionPolicy::Passive)
        {
            Some(a) => Err(ContentError::Invalid(format!(
                "archetype {}: a passive archetype has no bounty",
                a.key
            ))),
            None => Ok(()),
        }
    }
}
