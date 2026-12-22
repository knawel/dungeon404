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
    /// Offers a `sponsor_offer` knob picks one of; it is sold last.
    #[serde(default)]
    pub featured: Vec<OfferDef>,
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
    /// Alternative tables a `loot_bias` knob may pick instead.
    #[serde(default, rename = "bias")]
    pub biases: Vec<LootBias>,
}

/// An authored loot table that leans one way.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LootBias {
    pub key: String,
    /// Shown to the player when it is picked.
    pub description: String,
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

impl LootEntry {
    /// The prize in `table` for a d100 roll.
    pub fn pick(table: &[Self], roll: u8) -> Option<&Self> {
        let mut upto = 0u8;
        table.iter().find(|e| {
            upto = upto.saturating_add(e.chance);
            roll <= upto
        })
    }
}

/// What a floor can pay out, computed once with the catalogue.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct RewardTable {
    /// Quests, bounties, achievements and the shop's fixed stock (and the
    /// best box prize when no knob picks the table).
    fixed: u32,
    /// Knob → option → points, for the knobs that hand out rewards.
    knobs: BTreeMap<String, BTreeMap<String, u32>>,
}

impl FloorContent {
    /// The most this floor can hand out with `knobs`, in budget points.
    pub fn rewards(&self, knobs: &KnobSet) -> u32 {
        self.rewards_with(|key, points| {
            self.knob_value(knobs, key)
                .and_then(|v| points.get(v))
                .copied()
        })
    }

    /// The part of the budget no knob changes.
    pub fn fixed_rewards(&self) -> u32 {
        self.reward_table.fixed
    }

    /// Budget points of each option of a reward knob; `None` for a knob
    /// that hands nothing out.
    pub fn reward_points(&self, knob: &str) -> Option<&BTreeMap<String, u32>> {
        self.reward_table.knobs.get(knob)
    }

    fn rewards_with(&self, pick: impl Fn(&str, &BTreeMap<String, u32>) -> Option<u32>) -> u32 {
        self.reward_table
            .knobs
            .iter()
            .map(|(knob, points)| pick(knob, points).unwrap_or(0))
            .fold(self.reward_table.fixed, u32::saturating_add)
    }

    /// What the shop before this floor sells under `knobs`: its fixed
    /// stock, then the featured offer.
    pub fn shop_offers(&self, knobs: &KnobSet) -> Vec<&OfferDef> {
        let Some(shop) = &self.def.shop else {
            return Vec::new();
        };
        let featured = self.featured_offer(knobs);
        shop.offers.iter().chain(featured).collect()
    }

    /// The offer the `sponsor_offer` knob picks.
    pub fn featured_offer(&self, knobs: &KnobSet) -> Option<&OfferDef> {
        let item = self.knobs.iter().find_map(|k| match k {
            KnobDef::SponsorOffer { key, .. } => self.knob_value(knobs, key),
            _ => None,
        })?;
        let shop = self.def.shop.as_ref()?;
        shop.featured.iter().find(|o| o.item == item)
    }

    /// The loot bias picked by the knobs, if any.
    pub fn loot_bias(&self, knobs: &KnobSet) -> Option<&LootBias> {
        let value = self.knobs.iter().find_map(|k| match k {
            KnobDef::LootBias { key, .. } => self.knob_value(knobs, key),
            _ => None,
        })?;
        let b = self.def.loot_box.as_ref()?;
        b.biases.iter().find(|b| b.key == value)
    }

    /// The table the loot box before this floor rolls on under `knobs`.
    pub fn loot_table(&self, knobs: &KnobSet) -> &[LootEntry] {
        match (self.loot_bias(knobs), &self.def.loot_box) {
            (Some(b), _) => &b.entries,
            (None, Some(b)) => &b.entries,
            (None, None) => &[],
        }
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
        let best = |table: &[LootEntry]| {
            table
                .iter()
                .map(|e| e.item.as_deref().map_or(e.credits, value))
                .max()
                .unwrap_or(0)
        };
        let base_prize = f.loot_box.as_ref().map_or(0, |b| best(&b.entries));
        let biased = fc
            .knobs
            .iter()
            .any(|k| matches!(k, KnobDef::LootBias { .. }));
        let fixed = quests
            .chain(achievements)
            .chain(shop)
            .chain([bounty(&f.enemy), bounty(&f.boss.archetype)])
            .chain((!biased).then_some(base_prize))
            .fold(0, u32::saturating_add);

        // How many choices hand over the item of `knob`.
        let gifts = |knob: &str| {
            let n = fc
                .dialogue
                .iter()
                .flat_map(|t| &t.nodes)
                .flat_map(|n| &n.choices)
                .flat_map(|c| c.outcomes())
                .flat_map(|(effects, _)| effects)
                .filter(|e| matches!(e, Effect::GiveKnobItem(k) if k == knob))
                .count();
            u32::try_from(n).unwrap_or(u32::MAX)
        };
        let knobs = fc
            .knobs
            .iter()
            .filter_map(|k| {
                let points = |o: &str| match k {
                    KnobDef::Item { key, .. } => Some(value(o).saturating_mul(gifts(key))),
                    KnobDef::SponsorOffer { .. } => Some(value(o)),
                    KnobDef::LootBias { .. } => Some(
                        f.loot_box
                            .iter()
                            .flat_map(|b| &b.biases)
                            .find(|b| b.key == o)
                            .map_or(base_prize, |b| best(&b.entries)),
                    ),
                    _ => None,
                };
                let options = k.options()?;
                let table: Option<BTreeMap<String, u32>> = options
                    .iter()
                    .map(|o| Some((o.clone(), points(o)?)))
                    .collect();
                Some((k.key().to_owned(), table?))
            })
            .collect();
        RewardTable { fixed, knobs }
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
                // Achievements are worked out together, from everything else.
                if matches!(c, ReportCondition::Achievement(_)) {
                    return bad(format!("achievement {} reads another one", a.key));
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
            let all = || s.offers.iter().chain(&s.featured);
            unique("shop offer", all().map(|o| o.item.as_str()))?;
            for o in all() {
                let value = self.require_reward_item(&owner, &o.item)?;
                if o.price < value || o.price > 999 {
                    return bad(format!("{} must cost {value}..999", o.item));
                }
            }
            let picked = fc
                .knobs
                .iter()
                .any(|k| matches!(k, KnobDef::SponsorOffer { .. }));
            if !s.featured.is_empty() && (!picked || s.offers.len() > 8) {
                return bad("featured offers need a sponsor_offer knob and a free slot".into());
            }
        }
        if let Some(b) = &f.loot_box {
            if !text(&b.name, 40) || !text(&b.pitch, 120) {
                return bad("the loot box needs a name and a pitch".into());
            }
            unique("loot bias", b.biases.iter().map(|b| b.key.as_str()))?;
            if b.biases
                .iter()
                .any(|b| b.key == "none" || !text(&b.description, 120))
            {
                return bad("a loot bias needs a description and a key other than none".into());
            }
            let picked = fc
                .knobs
                .iter()
                .any(|k| matches!(k, KnobDef::LootBias { .. }));
            if !b.biases.is_empty() && !picked {
                return bad("loot biases need a loot_bias knob".into());
            }
            let tables = b.biases.iter().map(|b| &b.entries);
            for table in std::iter::once(&b.entries).chain(tables) {
                let total: u32 = table.iter().map(|e| u32::from(e.chance)).sum();
                if total != 100 || table.iter().any(|e| e.chance == 0) {
                    return bad(format!("loot box chances add up to {total}, not 100"));
                }
                for e in table {
                    match &e.item {
                        Some(item) if e.credits == 0 => {
                            self.require_reward_item(&owner, item)?;
                        }
                        None if e.credits > 0 => {}
                        _ => return bad("a loot box entry is either an item or credits".into()),
                    }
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
        let worst = fc.rewards_with(|key, points| {
            let set = fc.rules.iter().filter_map(|r| r.set.get(key));
            fc.knob(key)
                .and_then(KnobDef::default_value)
                .into_iter()
                .chain(set.map(String::as_str))
                .filter_map(|v| points.get(v).copied())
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
