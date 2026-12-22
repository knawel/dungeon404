//! A deterministic scripted player for demos, replay fixtures and recorded
//! test campaigns. It only issues ordinary player commands and narrative
//! beats through the session; it has no privileged access.

use std::collections::BTreeSet;

use dungeon404_domain::content::{self, Effect, KnobSet};
use dungeon404_domain::{
    AdjustmentSource, CharacterId, Direction, ItemId, ItemKind, ItemLocation, PlayerCommand, Pos,
    QuestId, QuestPrimitive, QuestStatus, Slot, StatusKind, World, map::Tile,
};
use dungeon404_narrative::NarrativePurpose;

use crate::error::AppError;
use crate::ports::{JournalStore, NarrativeProvider};
use crate::presentation::describe_all;
use crate::session::{Adjuster, GameSession, NarrativeOutcome};

const MAX_STEPS: usize = 800;
/// Heal in a fight when hit points drop to this or below.
const HEAL_AT: u16 = 9;
/// Choices per conversation before the pilot walks away.
const MAX_CHOICES: usize = 8;

/// How a run ended; the journal is valid in every case.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutopilotEnd {
    /// Every floor finished.
    CampaignCompleted,
    /// A floor finished and the run was asked to stop there
    /// ([`Transition::Stop`]).
    BetweenFloors,
    PlayerDefeated,
    /// Step budget exceeded on a floor, or a target was unreachable.
    Stuck(&'static str),
}

/// How the pilot plays its conversations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Persona {
    /// Hands every quest item to its giver; never betrays or provokes.
    #[default]
    Loyal,
    /// Before handing in a quest item, takes it to anyone whose dialogue
    /// lets the player turn the giver in (failing the quest).
    Whistleblower,
    /// Loyal, except that it takes every choice that sets a flag in `want`
    /// (even a betrayal) and never one that sets a flag in `avoid`: for
    /// showing that an ending can be reached.
    Aiming {
        want: &'static [&'static str],
        avoid: &'static [&'static str],
    },
}

impl Persona {
    /// How much the pilot is after a choice with these effects: never
    /// (`None`), as usual (`Some(false)`) or above all else.
    fn wants(self, effects: &[Effect]) -> Option<bool> {
        let sets = |flags: &[&str]| {
            effects
                .iter()
                .any(|e| matches!(e, Effect::SetFlag(f) if flags.contains(&f.as_str())))
        };
        let betrays = effects.iter().any(|e| matches!(e, Effect::FailQuest(_)));
        match self {
            Self::Loyal => (!betrays).then_some(false),
            Self::Whistleblower => Some(betrays),
            Self::Aiming { avoid, .. } if sets(avoid) => None,
            Self::Aiming { want, .. } if sets(want) => Some(true),
            Self::Aiming { .. } => (!betrays).then_some(false),
        }
    }
}

struct Pilot<'a, S: JournalStore> {
    session: &'a mut GameSession<S>,
    provider: &'a dyn NarrativeProvider,
    log: &'a mut dyn FnMut(String),
    persona: Persona,
    steps: usize,
}

/// Next-floor knobs from the deterministic fallback adjuster (what an
/// offline game does between floors).
pub fn fallback(world: &World) -> (KnobSet, AdjustmentSource) {
    let knobs = world.next_floor().map_or_else(KnobSet::defaults, |f| {
        f.fallback(&world.floor_report()).knobs
    });
    (knobs, AdjustmentSource::Fallback)
}

/// How the pilot moves between floors.
pub enum Transition<'a> {
    /// The deterministic fallback rules, as an offline game does.
    Fallback,
    /// Ask the run's provider for an adjustment; the fallback if none is
    /// accepted.
    Adjust,
    /// Knob values chosen by the caller (tests and tooling).
    Fixed(&'a mut dyn FnMut(&World) -> (KnobSet, AdjustmentSource)),
    /// Stop after the first floor, before the transition.
    Stop,
}

/// Every floor in turn, as a loyal player, with the fallback adjuster
/// between floors: one conversation with each authored character, the
/// floor's clues, the quests handed out in conversation, the floor's
/// consumables, the exit pass, the boss (healing when low), and the exit.
pub fn run<S: JournalStore>(
    session: &mut GameSession<S>,
    provider: &dyn NarrativeProvider,
    log: &mut dyn FnMut(String),
) -> Result<AutopilotEnd, AppError> {
    run_with(session, provider, Persona::Loyal, log, Transition::Fallback)
}

/// [`run`], as `persona`, moving between floors by `transition`.
pub fn run_with<S: JournalStore>(
    session: &mut GameSession<S>,
    provider: &dyn NarrativeProvider,
    persona: Persona,
    log: &mut dyn FnMut(String),
    mut transition: Transition<'_>,
) -> Result<AutopilotEnd, AppError> {
    loop {
        let mut p = Pilot {
            session: &mut *session,
            provider,
            log: &mut *log,
            persona,
            steps: 0,
        };
        let end = p.run()?;
        let w = session.world();
        if end != AutopilotEnd::CampaignCompleted || w.is_campaign_completed() {
            return Ok(end);
        }
        let committed = match &mut transition {
            Transition::Stop => return Ok(AutopilotEnd::BetweenFloors),
            Transition::Fallback => session.enter_floor_with_fallback()?.0,
            Transition::Fixed(choose) => {
                let (knobs, source) = choose(w);
                session.enter_floor(knobs, source)?
            }
            Transition::Adjust => {
                let t = session.adjust_next_floor(provider)?;
                if let Adjuster::Fallback {
                    reason: Some(why), ..
                } = &t.adjuster
                {
                    log(format!("[next floor set up offline: {why}]"));
                }
                t.committed
            }
        };
        for line in describe_all(session.world(), &committed.events) {
            log(line);
        }
        let mut p = Pilot {
            session: &mut *session,
            provider,
            log: &mut *log,
            persona,
            steps: 0,
        };
        p.visit_stand()?;
    }
}

impl<S: JournalStore> Pilot<'_, S> {
    fn world(&self) -> &World {
        self.session.world()
    }

    fn beat(&mut self, purpose: NarrativePurpose) -> Result<(), AppError> {
        match self.session.run_beat(self.provider, purpose)? {
            NarrativeOutcome::Accepted(c) => {
                for line in describe_all(self.session.world(), &c.events) {
                    (self.log)(line);
                }
            }
            other => (self.log)(format!("[narrative: {other:?}]")),
        }
        Ok(())
    }

    fn act(&mut self, command: PlayerCommand) -> Result<(), AppError> {
        // A stunned contestant can only wait it out.
        while command != PlayerCommand::Wait
            && !self.world().player().is_defeated()
            && self
                .world()
                .player()
                .statuses
                .contains_key(&StatusKind::Stunned)
        {
            self.act(PlayerCommand::Wait)?;
        }
        if self.world().player().is_defeated() {
            return Ok(());
        }
        self.steps += 1;
        let out = self.session.execute_player(command)?;
        for line in describe_all(self.session.world(), &out.committed.events) {
            (self.log)(line);
        }
        for t in out.triggers {
            self.beat(t)?;
        }
        Ok(())
    }

    /// Why play on this floor is over. A finished floor reports
    /// `CampaignCompleted`; the caller checks whether another floor follows.
    fn over(&self) -> Option<AutopilotEnd> {
        let w = self.world();
        if w.player().is_defeated() {
            Some(AutopilotEnd::PlayerDefeated)
        } else if w.is_floor_completed() {
            Some(AutopilotEnd::CampaignCompleted)
        } else if self.steps > MAX_STEPS {
            Some(AutopilotEnd::Stuck("step budget"))
        } else {
            None
        }
    }

    /// Whether wearing an item of `template` beats what is worn in its slot.
    fn upgrade(&self, template: &str) -> bool {
        // Within a slot: a weapon by expected damage against armor 2
        // (hit chance in twentieths times the mean roll, doubled), other
        // gear by its bonus points.
        let base = u16::from(content::rules().player.attack_bonus);
        let weapon = |die: u8, attack: u8| {
            let hits = (9 + base + u16::from(attack)).min(19);
            hits * (u16::from(die) + 1)
        };
        let score = |kind: ItemKind| match kind {
            ItemKind::Weapon { die, attack } => weapon(die, attack),
            ItemKind::Armor { armor } => u16::from(armor),
            ItemKind::Trinket { attack, armor } => u16::from(attack) + u16::from(armor),
            _ => 0,
        };
        let Some(kind) = content::item_template(template).map(|t| t.kind) else {
            return false;
        };
        let Some(slot) = kind.slot() else {
            return false;
        };
        // Bare hands count as a weapon with the base die.
        let worn = self
            .world()
            .equipped(slot)
            .and_then(|i| content::item_template(&i.template))
            .map_or_else(
                || {
                    if slot == Slot::Weapon {
                        weapon(content::rules().player.damage_die, 0)
                    } else {
                        0
                    }
                },
                |t| score(t.kind),
            );
        score(kind) > worn
    }

    /// The carried consumable that heals best without waste, if any.
    fn best_heal(&self) -> Option<ItemId> {
        let p = self.world().player();
        let missing = p.max_hp.saturating_sub(p.hp);
        self.world()
            .inventory()
            .filter_map(|i| match content::item_template(&i.template)?.kind {
                ItemKind::Consumable { heal } => Some((heal, i.id)),
                _ => None,
            })
            // Smallest heal that covers the loss, else the largest.
            .min_by_key(|(heal, id)| (*heal < missing, heal.abs_diff(missing), *id))
            .map(|(_, id)| id)
    }

    /// Attack an adjacent hostile, if any, healing first when low.
    /// Returns whether it acted.
    fn fight_adjacent(&mut self) -> Result<bool, AppError> {
        let me = self.world().player().position;
        let dir = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| self.world().living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        let Some(dir) = dir else {
            return Ok(false);
        };
        let foe = me
            .step(dir)
            .and_then(|p| self.world().living_character_at(p))
            .map(|c| c.id);
        let skill = self
            .world()
            .player()
            .class
            .as_deref()
            .and_then(content::class)
            .and_then(|c| content::skill(&c.skill))
            .filter(|_| self.world().skill_cooldown() == 0);
        let heals = |s: &content::SkillDef| {
            s.effects
                .iter()
                .any(|e| matches!(e, content::SkillEffect::Heal { .. }))
        };
        if self.world().player().hp <= HEAL_AT {
            if skill.is_some_and(heals) {
                return self
                    .act(PlayerCommand::UseSkill { target: None })
                    .map(|()| true);
            }
            if let Some(item) = self.best_heal() {
                return self.act(PlayerCommand::Use { item }).map(|()| true);
            }
        }
        match skill {
            Some(s) if s.target == content::SkillTarget::Foe => {
                return self
                    .act(PlayerCommand::UseSkill { target: foe })
                    .map(|()| true);
            }
            Some(s) if !heals(s) => {
                return self
                    .act(PlayerCommand::UseSkill { target: None })
                    .map(|()| true);
            }
            _ => {}
        }
        self.act(PlayerCommand::Move { dir }).map(|()| true)
    }

    /// Walk onto (or next to) the position given by `target`.
    fn go(
        &mut self,
        target: impl Fn(&World) -> Option<Pos>,
        adjacent: bool,
    ) -> Result<Option<AutopilotEnd>, AppError> {
        loop {
            if let Some(end) = self.over() {
                return Ok(Some(end));
            }
            if self.fight_adjacent()? {
                continue;
            }
            let Some(t) = target(self.world()) else {
                return Ok(Some(AutopilotEnd::Stuck("target vanished")));
            };
            let w = self.world();
            let step = if adjacent {
                w.step_toward_adjacent(t)
            } else {
                w.step_toward(t)
            };
            match step {
                Some(dir) => self.act(PlayerCommand::Move { dir })?,
                None => {
                    let me = w.player().position;
                    let arrived = if adjacent { me.is_adjacent(t) } else { me == t };
                    return Ok((!arrived).then_some(AutopilotEnd::Stuck("unreachable")));
                }
            }
        }
    }

    /// Hold one conversation: prefer choices that start or complete a
    /// quest, then gifts, then unseen nodes; never provoke or betray.
    fn converse(&mut self, with: CharacterId) -> Result<(), AppError> {
        self.act(PlayerCommand::Talk { target: with })?;
        let mut seen = BTreeSet::new();
        for _ in 0..MAX_CHOICES {
            let Some(node) = self.world().current_node() else {
                return Ok(());
            };
            seen.insert(node.key.as_str());
            let best = self
                .world()
                .dialogue_options()
                .into_iter()
                .filter_map(|o| {
                    let def = node.choices.get(usize::try_from(o.choice).ok()?)?;
                    // A check is scored by what it hopes for.
                    let effects = def.intended_effects();
                    if effects.iter().any(|e| matches!(e, Effect::TurnHostile)) {
                        return None;
                    }
                    let score = if self.persona.wants(effects)? {
                        4
                    } else if effects
                        .iter()
                        .any(|e| matches!(e, Effect::StartQuest(_) | Effect::CompleteQuest(_)))
                    {
                        3
                    } else if effects
                        .iter()
                        .any(|e| matches!(e, Effect::GiveItem(_) | Effect::GiveKnobItem(_)))
                    {
                        2
                    } else if def
                        .outcomes()
                        .first()
                        .and_then(|(_, next)| *next)
                        .is_some_and(|n| !seen.contains(n))
                    {
                        1
                    } else {
                        0
                    };
                    Some((score, o.option))
                })
                // Highest score; the first such option on ties.
                .min_by_key(|(score, option)| (std::cmp::Reverse(*score), *option));
            match best {
                Some((score, option)) if score > 0 => {
                    self.act(PlayerCommand::Choose { option })?;
                }
                _ => return self.act(PlayerCommand::Leave),
            }
        }
        if self.world().conversation().is_some() {
            self.act(PlayerCommand::Leave)?;
        }
        Ok(())
    }

    /// Walk to an item on the floor and pick it up.
    fn fetch(&mut self, item: ItemId) -> Result<Option<AutopilotEnd>, AppError> {
        let at = move |w: &World| match w.item(item)?.location {
            ItemLocation::Floor { at } => Some(at),
            _ => None,
        };
        // `PickUp` takes the first item on a cell, so a pile may need
        // several; room is made off the target's cell, where a dropped item
        // would be picked up again.
        for _ in 0..content::rules().limits.inventory_capacity + 2 {
            let Some(target) = at(self.world()) else {
                return Ok(None);
            };
            if self.world().inventory().count() >= content::rules().limits.inventory_capacity {
                if target == self.world().player().position {
                    self.step_aside()?;
                }
                self.make_room()?;
            }
            if let Some(end) = self.go(at, false)? {
                return Ok(Some(end));
            }
            self.act(PlayerCommand::PickUp)?;
        }
        Ok(None)
    }

    /// Move one step in the first direction that allows it.
    fn step_aside(&mut self) -> Result<(), AppError> {
        for dir in Direction::ALL {
            let me = self.world().player().position;
            let free = me.step(dir).is_some_and(|to| {
                self.world().map().tile(to).is_walkable()
                    && self
                        .world()
                        .characters()
                        .all(|c| !c.is_alive() || c.position != to)
            });
            if free {
                return self.act(PlayerCommand::Move { dir });
            }
        }
        Ok(())
    }

    /// With a full inventory, drop the least useful thing: a note already
    /// read, a curio, gear that is not worn, or the smallest heal.
    fn make_room(&mut self) -> Result<(), AppError> {
        let w = self.world();
        if w.inventory().count() < content::rules().limits.inventory_capacity {
            return Ok(());
        }
        let rank = |i: &dungeon404_domain::Item| {
            let kind = content::item_template(&i.template).map(|t| t.kind);
            match kind {
                Some(ItemKind::Note)
                    if i.inscription
                        .as_ref()
                        .is_none_or(|c| w.player_knows(c.fact)) =>
                {
                    Some(0)
                }
                Some(ItemKind::Curio) => Some(1),
                Some(k) if k.slot().is_some() && !i.equipped => Some(2),
                // Last resort: the smallest heal goes first.
                Some(ItemKind::Consumable { heal }) => Some(3 + u32::from(heal)),
                _ => None,
            }
        };
        let spare = w
            .inventory()
            .filter(|i| i.template != w.exit_pass())
            .filter(|i| !w.quests().any(|q| matches!(q.primitive, QuestPrimitive::Retrieve { item, .. } if item == i.id)))
            .filter_map(|i| rank(i).map(|r| (r, i.id)))
            .min()
            .map(|(_, id)| id);
        if let Some(item) = spare {
            self.act(PlayerCommand::Drop { item })?;
        }
        Ok(())
    }

    /// Characters on the floor, other than the giver, whose dialogue can
    /// fail `quest`.
    fn informants(&self, quest: QuestId) -> Vec<CharacterId> {
        let w = self.world();
        let Some(q) = w.quest(quest) else {
            return Vec::new();
        };
        let Some(key) = q.key.clone() else {
            return Vec::new();
        };
        let fc = w.floor_content();
        w.characters()
            .filter(|c| c.id != q.giver && c.is_alive() && !c.is_hostile())
            .filter(|c| {
                c.key
                    .as_deref()
                    .and_then(|k| fc.dialogue_tree(k))
                    .is_some_and(|t| {
                        t.nodes.iter().flat_map(|n| &n.choices).any(|ch| {
                            self.persona.wants(&ch.effects) == Some(true)
                                && ch
                                    .effects
                                    .iter()
                                    .any(|e| matches!(e, Effect::FailQuest(q) if *q == key))
                        })
                    })
            })
            .map(|c| c.id)
            .collect()
    }

    /// The sponsor stand between floors: open the loot box, buy gear that
    /// beats what is worn, then the best healing that fits, and wear what
    /// is better.
    fn visit_stand(&mut self) -> Result<(), AppError> {
        let Some(stand) = self.world().intermission() else {
            return Ok(());
        };
        let def = &self.world().floor_content().def;
        if def.loot_box.is_some() && !stand.box_opened {
            self.act(PlayerCommand::OpenLootBox)?;
        }
        let capacity = content::rules().limits.inventory_capacity;
        loop {
            let w = self.world();
            // Room for the floor's quest items and pass.
            if w.inventory().count() + 3 > capacity {
                break;
            }
            let Some(stand) = w.intermission() else { break };
            let best = (0u8..)
                .zip(w.shop_offers())
                .filter(|(n, o)| !stand.sold.contains(n) && o.price <= w.player().credits)
                .filter_map(|(n, o)| {
                    let rank = match content::item_template(&o.item)?.kind {
                        ItemKind::Consumable { heal } => (0, u32::from(heal)),
                        // Not a second piece for a slot just bought for.
                        k if k.slot().is_some()
                            && self.upgrade(&o.item)
                            && !w.inventory().any(|i| i.template == o.item) =>
                        {
                            (1, o.price)
                        }
                        _ => return None,
                    };
                    Some((rank, std::cmp::Reverse(n)))
                })
                .max();
            let Some((_, std::cmp::Reverse(offer))) = best else {
                break;
            };
            self.act(PlayerCommand::Buy { offer })?;
        }
        let carried: Vec<(ItemId, String)> = self
            .world()
            .inventory()
            .filter(|i| !i.equipped)
            .map(|i| (i.id, i.template.clone()))
            .collect();
        for (item, template) in carried {
            if self.upgrade(&template) {
                self.act(PlayerCommand::Equip { item })?;
            }
        }
        Ok(())
    }

    fn visit(&mut self, who: CharacterId) -> Result<Option<AutopilotEnd>, AppError> {
        let pos = move |w: &World| {
            w.character(who)
                .filter(|c| c.is_alive() && !c.is_hostile())
                .map(|c| c.position)
        };
        if let Some(end) = self.go(pos, true)? {
            return Ok(Some(end));
        }
        self.converse(who)?;
        Ok(self.over())
    }

    fn run(&mut self) -> Result<AutopilotEnd, AppError> {
        // Talk to every authored character once.
        let cast: Vec<CharacterId> = self
            .world()
            .characters()
            .filter(|c| c.is_alive() && !c.is_hostile() && c.key.is_some())
            .map(|c| c.id)
            .collect();
        for who in &cast {
            if let Some(end) = self.visit(*who)? {
                return Ok(end);
            }
        }
        // Read the floor's clues.
        let clues: Vec<ItemId> = self
            .world()
            .items()
            .filter(|i| i.inscription.is_some() && matches!(i.location, ItemLocation::Floor { .. }))
            .map(|i| i.id)
            .collect();
        for clue in clues {
            if let Some(end) = self.fetch(clue)? {
                return Ok(end);
            }
            self.act(PlayerCommand::Use { item: clue })?;
        }
        // Active quests: do the task, then talk to whoever settles it.
        let quests: Vec<_> = self
            .world()
            .quests()
            .filter(|q| q.status == QuestStatus::Active)
            .map(|q| (q.id, q.giver, q.primitive.clone()))
            .collect();
        for (quest, giver, primitive) in quests {
            let item = match primitive {
                QuestPrimitive::Retrieve { item, .. } => item,
                QuestPrimitive::Investigate { .. } => {
                    // The clues are read; tell the giver.
                    if let Some(end) = self.visit(giver)? {
                        return Ok(end);
                    }
                    continue;
                }
                QuestPrimitive::Negotiate { with } => {
                    // Talk the other party round: the check is rolled there.
                    if let Some(end) = self.visit(with)? {
                        return Ok(end);
                    }
                    continue;
                }
            };
            if let Some(end) = self.fetch(item)? {
                return Ok(end);
            }
            for who in self.informants(quest) {
                if let Some(end) = self.visit(who)? {
                    return Ok(end);
                }
            }
            let settled = self
                .world()
                .quest(quest)
                .is_some_and(|q| q.status != QuestStatus::Active);
            if settled {
                continue;
            }
            // Twice if the giver had something else to say first.
            for _ in 0..2 {
                if self
                    .world()
                    .quest(quest)
                    .is_none_or(|q| q.status != QuestStatus::Active)
                {
                    break;
                }
                if let Some(end) = self.visit(giver)? {
                    return Ok(end);
                }
            }
        }
        // Gear lying on the floor that beats what is worn: wear it.
        let capacity = content::rules().limits.inventory_capacity;
        let gear: Vec<ItemId> = self
            .world()
            .items()
            .filter(|i| matches!(i.location, ItemLocation::Floor { .. }))
            .filter(|i| self.upgrade(&i.template))
            .map(|i| i.id)
            .collect();
        for item in gear {
            if self.world().inventory().count() + 1 >= capacity {
                break;
            }
            if let Some(end) = self.fetch(item)? {
                return Ok(end);
            }
            let template = self.world().item(item).map(|i| i.template.clone());
            if template.is_some_and(|t| self.upgrade(&t)) {
                self.act(PlayerCommand::Equip { item })?;
            }
        }
        // Consumables lying on the floor, while there is room.
        let supplies: Vec<ItemId> = self
            .world()
            .items()
            .filter(|i| matches!(i.location, ItemLocation::Floor { .. }))
            .filter(|i| {
                content::item_template(&i.template)
                    .is_some_and(|t| matches!(t.kind, ItemKind::Consumable { .. }))
            })
            .map(|i| i.id)
            .collect();
        for item in supplies {
            // Keep one slot for the exit pass.
            if self.world().inventory().count() + 1 >= capacity {
                break;
            }
            if let Some(end) = self.fetch(item)? {
                return Ok(end);
            }
        }
        // The exit pass, then the boss, then the exit.
        let pass = self
            .world()
            .items()
            .find(|i| i.template == self.world().exit_pass())
            .map(|i| i.id);
        if let Some(pass) = pass
            && let Some(end) = self.fetch(pass)?
        {
            return Ok(end);
        }
        if let Some(boss) = self.world().guarding_boss().map(|b| b.id) {
            let at = move |w: &World| {
                w.character(boss)
                    .filter(|c| c.is_alive())
                    .map(|c| c.position)
            };
            // `go` fights whatever is adjacent on the way; keep at it until
            // the boss is down.
            while at(self.world()).is_some() {
                match self.go(at, true)? {
                    // Killed on the way: `go` lost its target.
                    Some(AutopilotEnd::Stuck(_)) if at(self.world()).is_none() => break,
                    Some(end) => return Ok(end),
                    None => {}
                }
                if !self.fight_adjacent()? {
                    break;
                }
            }
        }
        let exit = |w: &World| {
            let m = w.map();
            (0..m.height())
                .flat_map(|y| (0..m.width()).map(move |x| Pos::new(x, y)))
                .find(|p| m.tile(*p) == Tile::Exit)
        };
        if let Some(end) = self.go(exit, false)? {
            return Ok(end);
        }
        self.act(PlayerCommand::Descend)?;
        Ok(self.over().unwrap_or(AutopilotEnd::Stuck("did not finish")))
    }
}
