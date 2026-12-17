//! A deterministic scripted player for demos, replay fixtures and recorded
//! test campaigns. It only issues ordinary player commands and narrative
//! beats through the session; it has no privileged access.

use dungeon404_domain::{
    CharacterId, Direction, ItemLocation, PlayerCommand, Pos, QuestPrimitive, QuestStatus, World,
    map::Tile,
};
use dungeon404_narrative::NarrativePurpose;

use crate::error::AppError;
use crate::ports::{JournalStore, NarrativeProvider};
use crate::presentation::describe_all;
use crate::session::{GameSession, NarrativeOutcome};

const MAX_STEPS: usize = 600;

/// Step budget exceeded or the player died; the journal is still valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutopilotEnd {
    FloorCompleted,
    PlayerDefeated,
    Stuck(&'static str),
}

struct Pilot<'a, S: JournalStore> {
    session: &'a mut GameSession<S>,
    provider: &'a dyn NarrativeProvider,
    log: &'a mut dyn FnMut(String),
    steps: usize,
}

/// Opening, four conversations with the first friendly character, the
/// offered retrieve quest, the exit pass, and the exit.
pub fn run<S: JournalStore>(
    session: &mut GameSession<S>,
    provider: &dyn NarrativeProvider,
    log: &mut dyn FnMut(String),
) -> Result<AutopilotEnd, AppError> {
    let mut p = Pilot {
        session,
        provider,
        log,
        steps: 0,
    };
    p.run()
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

    fn over(&self) -> Option<AutopilotEnd> {
        if self.world().player().is_defeated() {
            Some(AutopilotEnd::PlayerDefeated)
        } else if self.world().is_floor_completed() {
            Some(AutopilotEnd::FloorCompleted)
        } else if self.steps > MAX_STEPS {
            Some(AutopilotEnd::Stuck("step budget"))
        } else {
            None
        }
    }

    /// Attack an adjacent hostile, if any. Returns whether it acted.
    fn fight_adjacent(&mut self) -> Result<bool, AppError> {
        let me = self.world().player().position;
        let dir = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| self.world().living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        match dir {
            Some(dir) => self.act(PlayerCommand::Move { dir }).map(|()| true),
            None => Ok(false),
        }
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

    fn run(&mut self) -> Result<AutopilotEnd, AppError> {
        if self.session.needs_floor_preparation() {
            self.beat(NarrativePurpose::FloorPreparation)?;
            if self.session.needs_floor_preparation() {
                return Ok(AutopilotEnd::Stuck("floor preparation failed"));
            }
        }
        if self.session.needs_opening() {
            self.beat(NarrativePurpose::Opening)?;
        }
        let friend: Option<CharacterId> = self
            .world()
            .characters()
            .find(|c| c.is_alive() && !c.is_hostile())
            .map(|c| c.id);
        if let Some(friend) = friend {
            let pos = move |w: &World| w.character(friend).map(|c| c.position);
            if let Some(end) = self.go(pos, true)? {
                return Ok(end);
            }
            for _ in 0..4 {
                self.act(PlayerCommand::Talk { target: friend })?;
            }
        }
        // Active retrieve quests: fetch the item and deliver it.
        let quests: Vec<_> = self
            .world()
            .quests()
            .filter(|q| q.status == QuestStatus::Active)
            .map(|q| (q.giver, q.primitive.clone()))
            .collect();
        for (giver, QuestPrimitive::Retrieve { item, .. }) in quests {
            let item_pos = move |w: &World| match w.item(item)?.location {
                ItemLocation::Floor { at } => Some(at),
                _ => None,
            };
            if let Some(end) = self.go(item_pos, false)? {
                return Ok(end);
            }
            self.act(PlayerCommand::PickUp)?;
            let giver_pos = move |w: &World| w.character(giver).map(|c| c.position);
            if let Some(end) = self.go(giver_pos, true)? {
                return Ok(end);
            }
            self.act(PlayerCommand::Give { item, to: giver })?;
        }
        // The exit pass, then the exit.
        let pass = self
            .world()
            .items()
            .find(|i| i.template == self.world().exit_pass())
            .map(|i| i.id);
        if let Some(pass) = pass {
            let at = move |w: &World| match w.item(pass)?.location {
                ItemLocation::Floor { at } => Some(at),
                _ => None,
            };
            if at(self.world()).is_some() {
                if let Some(end) = self.go(at, false)? {
                    return Ok(end);
                }
                self.act(PlayerCommand::PickUp)?;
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
