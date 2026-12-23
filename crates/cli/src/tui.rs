//! Minimal Ratatui front end. Renders only committed state and events.

use dungeon404_application::presentation::{
    achievements_of, describe_all, finale_sections, floor_setup, item_label, sponsor_stand,
};
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use dungeon404_application::{
    Adjuster, AppError, Beat, BeatPolicy, FloorTransition, GameSession, NarrativeOutcome,
};
use dungeon404_domain::content;
use dungeon404_domain::{
    AdjustmentSource, Character, Direction, DomainEvent, PlayerCommand, Pos, Tier, World,
};
use dungeon404_infrastructure::{BudgetLedger, NarrativeWorker, SqliteJournal};
use dungeon404_narrative::{NarrativePurpose, ProviderError, ProviderResponse};
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

const MAX_LOG: usize = 200;
/// Input poll interval; deliveries are picked up between polls.
const POLL: Duration = Duration::from_millis(50);
const SPINNER: [char; 4] = ['|', '/', '-', '\\'];

pub fn outcome_note(outcome: &NarrativeOutcome) -> String {
    match outcome {
        NarrativeOutcome::Accepted(_) => "accepted".into(),
        NarrativeOutcome::Rejected(issues) => {
            format!(
                "proposal rejected ({} issue(s)); story unchanged",
                issues.len()
            )
        }
        NarrativeOutcome::Stale => "response arrived too late; story unchanged".into(),
        NarrativeOutcome::Duplicate => "already committed".into(),
        NarrativeOutcome::Failed(e) => {
            format!("provider unavailable ({e}); mechanics continue, the story waits")
        }
        NarrativeOutcome::Unsupported(p) => format!("{p} is not available yet"),
    }
}

/// An item action waiting for an inventory slot number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemAction {
    Use,
    /// Wear a piece of gear, or take it off if it is worn.
    Equip,
    Drop,
    Give,
}

/// The next floor's adjustment, requested when the exit opened. Its answer
/// waits here, unvalidated, until the player leaves: only then is it
/// checked against the final report.
struct Prefetch {
    beat: Beat,
    response: Option<Result<ProviderResponse, ProviderError>>,
}

/// The screen between floors: who set the floor up, the recap and what
/// changed.
struct Intermission {
    title: String,
    lines: Vec<String>,
}

struct App {
    session: GameSession<SqliteJournal>,
    worker: NarrativeWorker,
    policy: BeatPolicy,
    /// No model: the fallback rules set up every floor and the worker is
    /// never asked.
    offline: bool,
    log: Vec<String>,
    status: String,
    item_prompt: Option<ItemAction>,
    /// The beat being generated; player input waits for it.
    beat: Option<Beat>,
    queued: VecDeque<NarrativePurpose>,
    /// Local spending guard of a paid provider.
    budget: Option<Arc<BudgetLedger>>,
    /// A beat refused by the budget guard, waiting for the player's approval.
    approval: Option<NarrativePurpose>,
    prefetch: Option<Prefetch>,
    /// The floor whose adjustment was already prefetched (once per floor).
    prefetched_floor: Option<usize>,
    intermission: Option<Intermission>,
    /// The sponsor stand is on screen (while the world keeps it open).
    stand: bool,
    /// The finale page on screen, and how many there were when last drawn.
    finale_page: usize,
    finale_pages: usize,
    tick: usize,
    quit: bool,
}

pub fn run(
    session: GameSession<SqliteJournal>,
    worker: NarrativeWorker,
    policy: BeatPolicy,
    budget: Option<Arc<BudgetLedger>>,
    offline: bool,
    notice: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App {
        session,
        worker,
        policy,
        offline,
        log: Vec::new(),
        status: String::new(),
        item_prompt: None,
        beat: None,
        queued: VecDeque::new(),
        budget,
        approval: None,
        prefetch: None,
        prefetched_floor: None,
        intermission: None,
        stand: false,
        finale_page: 0,
        finale_pages: 0,
        tick: 0,
        quit: false,
    };
    // History from the journal, so a reloaded game shows the same story.
    let history = app.session.recent_events(40)?;
    let lines = describe_all(app.session.world(), &history);
    app.push(lines);
    app.push(notice);
    app.maybe_prefetch();
    app.stand = app.session.world().intermission().is_some();
    let result = ratatui::run(|terminal| app.event_loop(terminal));
    app.shutdown();
    result?;
    Ok(())
}

impl App {
    fn push(&mut self, lines: impl IntoIterator<Item = String>) {
        self.log.extend(lines);
        let excess = self.log.len().saturating_sub(MAX_LOG);
        self.log.drain(..excess);
    }

    fn start_beat(&mut self, purpose: NarrativePurpose) {
        if self.beat.is_some() {
            self.queued.push_back(purpose);
            return;
        }
        match self.session.start_beat(purpose, self.policy) {
            Ok(beat) => {
                self.worker.submit(beat.request().clone());
                self.beat = Some(beat);
            }
            Err(e) => self.status = format!("Error: {e}"),
        }
    }

    /// Complete whatever the worker has delivered. Runs on the UI thread,
    /// so every commit happens here, never on a worker thread.
    fn poll_worker(&mut self) {
        while let Some(delivery) = self.worker.try_recv() {
            if let Some(p) = &mut self.prefetch
                && p.beat.request().request_id == delivery.request_id
            {
                p.response = Some(delivery.response);
                continue;
            }
            let Some(mut beat) = self.beat.take() else {
                continue;
            };
            if beat.request().request_id != delivery.request_id {
                // A late answer to something already abandoned.
                self.beat = Some(beat);
                continue;
            }
            match self.session.advance_beat(&mut beat, delivery.response) {
                Ok(None) => {
                    self.worker.submit(beat.request().clone());
                    self.beat = Some(beat);
                }
                Ok(Some(outcome)) => self.finish_beat(beat.purpose().clone(), outcome),
                Err(e) => self.status = format!("Error: {e}"),
            }
        }
    }

    fn finish_beat(&mut self, purpose: NarrativePurpose, outcome: NarrativeOutcome) {
        let budget_refused = matches!(
            outcome,
            NarrativeOutcome::Failed(ProviderError::BudgetExceeded)
        ) && self.budget.is_some();
        if matches!(purpose, NarrativePurpose::FloorAdjustment { .. }) && !budget_refused {
            self.finish_transition(outcome);
            return;
        }
        match outcome {
            NarrativeOutcome::Accepted(c) => {
                let lines = describe_all(self.session.world(), &c.events);
                self.push(lines);
            }
            NarrativeOutcome::Failed(ProviderError::BudgetExceeded) if self.budget.is_some() => {
                self.queued.clear();
                self.approval = Some(purpose);
                return;
            }
            // Optional beats: a UI-only notice; nothing is committed.
            other => self.push([format!("[story unavailable: {}]", outcome_note(&other))]),
        }
        if let Some(next) = self.queued.pop_front() {
            self.start_beat(next);
        }
    }

    /// Stop waiting for the current beat. Canon is unchanged.
    fn skip_beat(&mut self, reason: &str) -> Option<NarrativePurpose> {
        let beat = self.beat.take()?;
        self.worker.abort(&beat.request().request_id);
        if let Err(e) = self.session.abandon_beat(&beat, reason) {
            self.status = format!("Error: {e}");
        }
        Some(beat.purpose().clone())
    }

    /// Request the next floor's adjustment as soon as the exit opens, so
    /// the transition rarely waits. Once per floor; mechanics never wait
    /// for it.
    fn maybe_prefetch(&mut self) {
        let floor = self.session.world().floor_index();
        if self.offline || self.prefetched_floor == Some(floor) {
            return;
        }
        let Some(purpose) = self.session.prefetch_purpose() else {
            return;
        };
        self.prefetched_floor = Some(floor);
        match self.session.start_beat(purpose, self.policy) {
            Ok(beat) => {
                self.worker.submit(beat.request().clone());
                self.prefetch = Some(Prefetch {
                    beat,
                    response: None,
                });
            }
            Err(e) => self.status = format!("Error: {e}"),
        }
    }

    fn drop_prefetch(&mut self, reason: &str) {
        if let Some(p) = self.prefetch.take() {
            self.worker.abort(&p.beat.request().request_id);
            if let Err(e) = self.session.abandon_beat(&p.beat, reason) {
                self.status = format!("Error: {e}");
            }
        }
    }

    fn shutdown(&mut self) {
        self.queued.clear();
        self.drop_prefetch("player quit");
        self.skip_beat("player quit");
        self.worker.abort_all();
    }

    fn event_loop(&mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        while !self.quit {
            self.poll_worker();
            let mut pages = 0;
            terminal.draw(|f| pages = self.draw(f))?;
            // A resize may have left fewer pages.
            self.finale_pages = pages;
            self.finale_page = self.finale_page.min(pages.saturating_sub(1));
            self.tick = self.tick.wrapping_add(1);
            if event::poll(POLL)?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                self.on_key(key.code);
            }
        }
        Ok(())
    }

    fn on_key(&mut self, code: KeyCode) {
        self.status.clear();
        if needs_class(self.session.world()) {
            match code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Char(c @ '1'..='9') => {
                    let n = c.to_digit(10).and_then(|d| usize::try_from(d).ok());
                    if let Some(class) = n
                        .and_then(|n| n.checked_sub(1))
                        .and_then(|i| content::catalog().classes.get(i))
                    {
                        self.execute(PlayerCommand::ChooseClass {
                            class: class.key.clone(),
                        });
                    }
                }
                _ => self.status = "Pick a class: 1-4.".into(),
            }
            return;
        }
        if self.intermission.is_some() {
            match code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Esc => self.intermission = None,
                _ => {}
            }
            return;
        }
        if self.stand_visible() {
            match code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Esc => self.stand = false,
                KeyCode::Char('o') => self.execute(PlayerCommand::OpenLootBox),
                KeyCode::Char(c @ '1'..='9') => {
                    let n = c.to_digit(10).and_then(|d| u8::try_from(d).ok());
                    if let Some(offer) = n.and_then(|n| n.checked_sub(1)) {
                        self.execute(PlayerCommand::Buy { offer });
                    }
                }
                _ => {}
            }
            return;
        }
        if let Some(purpose) = self.approval.clone() {
            match code {
                KeyCode::Char('a') => {
                    self.approval = None;
                    if let Some(b) = &self.budget {
                        b.approve_raise();
                    }
                    self.start_beat(purpose);
                }
                KeyCode::Char('n') | KeyCode::Esc => {
                    self.approval = None;
                    if matches!(purpose, NarrativePurpose::FloorAdjustment { .. }) {
                        self.finish_transition(NarrativeOutcome::Failed(
                            ProviderError::BudgetExceeded,
                        ));
                    } else {
                        self.push(["[story unavailable: spending cap reached]".to_owned()]);
                    }
                }
                _ => {}
            }
            return;
        }
        if self.beat.is_some() {
            match code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Esc => {
                    self.queued.clear();
                    // The only beat is the floor adjustment: skipping it
                    // sets the floor up offline.
                    if self.skip_beat("skipped by player").is_some() {
                        self.finish_transition(NarrativeOutcome::Failed(ProviderError::Cancelled));
                    }
                }
                _ => self.status = "The story is still being written. Esc skips it.".into(),
            }
            return;
        }
        if self.session.world().player().is_defeated() {
            match code {
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                KeyCode::Char('r') if self.session.world().can_restart_floor() => {
                    self.restart_floor();
                }
                _ => {}
            }
            return;
        }
        if self.session.world().is_campaign_completed() {
            let last = self.finale_pages.saturating_sub(1);
            match code {
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                KeyCode::Enter | KeyCode::Char(' ' | 'l') | KeyCode::Right | KeyCode::PageDown => {
                    self.finale_page = (self.finale_page + 1).min(last);
                }
                KeyCode::Backspace | KeyCode::Char('b' | 'h') | KeyCode::Left | KeyCode::PageUp => {
                    self.finale_page = self.finale_page.saturating_sub(1);
                }
                KeyCode::Char('s') | KeyCode::End => self.finale_page = last,
                KeyCode::Home => self.finale_page = 0,
                _ => {}
            }
            return;
        }
        if self.session.world().conversation().is_some() {
            match code {
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Esc | KeyCode::Char('0') => self.execute(PlayerCommand::Leave),
                KeyCode::Char(c @ '1'..='9') => {
                    let n = c.to_digit(10).and_then(|d| u8::try_from(d).ok());
                    if let Some(option) = n.and_then(|n| n.checked_sub(1)) {
                        self.execute(PlayerCommand::Choose { option });
                    }
                }
                _ => self.status = "Choose 1-9, or Esc to walk away.".into(),
            }
            return;
        }
        let w = self.session.world();
        if w.is_floor_completed() && !w.is_campaign_completed() {
            match code {
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                KeyCode::Enter | KeyCode::Char(' ') => self.enter_next_floor(),
                _ => {}
            }
            return;
        }
        if let Some(action) = self.item_prompt.take() {
            if let Some(command) = self.item_command(action, code) {
                self.execute(command);
            }
            return;
        }
        let command = match code {
            KeyCode::Char('q') | KeyCode::Esc => {
                self.quit = true;
                return;
            }
            KeyCode::Up | KeyCode::Char('k') => PlayerCommand::Move {
                dir: Direction::North,
            },
            KeyCode::Down | KeyCode::Char('j') => PlayerCommand::Move {
                dir: Direction::South,
            },
            KeyCode::Left | KeyCode::Char('h') => PlayerCommand::Move {
                dir: Direction::West,
            },
            KeyCode::Right | KeyCode::Char('l') => PlayerCommand::Move {
                dir: Direction::East,
            },
            KeyCode::Char('.') | KeyCode::Char(' ') => PlayerCommand::Wait,
            KeyCode::Char('t') => match self.talk_target() {
                Some(target) => PlayerCommand::Talk { target },
                None => {
                    self.status = "Nobody here wants to talk to you.".into();
                    return;
                }
            },
            KeyCode::Char('g') | KeyCode::Char(',') => PlayerCommand::PickUp,
            KeyCode::Char('s') => match self.skill_target() {
                Ok(target) => PlayerCommand::UseSkill { target },
                Err(why) => {
                    self.status = why;
                    return;
                }
            },
            KeyCode::Char('b') => {
                if self.session.world().intermission().is_some() {
                    self.stand = true;
                } else {
                    self.status = "There is no sponsor stand open.".into();
                }
                return;
            }
            KeyCode::Char('>') => PlayerCommand::Descend,
            KeyCode::Char(c @ ('u' | 'e' | 'd' | 'v')) => {
                let action = match c {
                    'u' => ItemAction::Use,
                    'e' => ItemAction::Equip,
                    'd' => ItemAction::Drop,
                    _ => ItemAction::Give,
                };
                self.status = format!("{action:?} which item? (1-8, Esc cancels)");
                self.item_prompt = Some(action);
                return;
            }
            _ => return,
        };
        self.execute(command);
    }

    fn item_command(&mut self, action: ItemAction, code: KeyCode) -> Option<PlayerCommand> {
        let KeyCode::Char(c) = code else {
            return None;
        };
        let slot = c.to_digit(10)?.checked_sub(1)?;
        let item = self
            .session
            .world()
            .inventory()
            .nth(usize::try_from(slot).ok()?)
            .map(|i| i.id);
        let Some(item) = item else {
            self.status = "No such item.".into();
            return None;
        };
        Some(match action {
            ItemAction::Use => PlayerCommand::Use { item },
            ItemAction::Equip => {
                if self.session.world().item(item).is_some_and(|i| i.equipped) {
                    PlayerCommand::Unequip { item }
                } else {
                    PlayerCommand::Equip { item }
                }
            }
            ItemAction::Drop => PlayerCommand::Drop { item },
            ItemAction::Give => match self.talk_target() {
                Some(to) => PlayerCommand::Give { item, to },
                None => {
                    self.status = "Nobody here to give it to.".into();
                    return None;
                }
            },
        })
    }

    fn execute(&mut self, command: PlayerCommand) {
        match self.session.execute_player(command) {
            Ok(outcome) => {
                let lines = describe_all(self.session.world(), &outcome.committed.events);
                self.push(lines);
                for trigger in outcome.triggers {
                    self.start_beat(trigger);
                }
                self.maybe_prefetch();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Start the floor again after a defeat. An adjustment prefetched for
    /// the next floor was based on what is now undone.
    fn restart_floor(&mut self) {
        self.drop_prefetch("floor restarted");
        match self.session.restart_floor() {
            Ok(committed) => {
                let lines = describe_all(self.session.world(), &committed.events);
                self.log.clear();
                self.push(lines);
                self.item_prompt = None;
                self.prefetched_floor = None;
                self.stand = self.session.world().intermission().is_some();
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    /// Ask the provider to adjust the next floor; the answer arrives
    /// through the worker and [`Self::finish_transition`] enters the floor.
    /// A prefetched answer is used if it arrived (and validated now, at the
    /// final report), awaited if it is still in flight, and replaced by a
    /// fresh request if the budget guard refused it, so the player is asked.
    fn enter_next_floor(&mut self) {
        if self.offline {
            let entered = self
                .session
                .enter_floor_with_fallback()
                .map(|(committed, fired)| FloorTransition {
                    committed,
                    adjuster: Adjuster::Fallback {
                        fired,
                        reason: None,
                    },
                });
            self.show_transition(entered);
            return;
        }
        if let Some(p) = self.prefetch.take() {
            let Prefetch { mut beat, response } = p;
            match response {
                None => {
                    self.beat = Some(beat);
                    return;
                }
                Some(Err(ProviderError::BudgetExceeded)) if self.budget.is_some() => {
                    if let Err(e) = self.session.abandon_beat(&beat, "refused by the budget") {
                        self.status = format!("Error: {e}");
                    }
                }
                Some(response) => {
                    match self.session.advance_beat(&mut beat, response) {
                        Ok(None) => {
                            self.worker.submit(beat.request().clone());
                            self.beat = Some(beat);
                        }
                        Ok(Some(outcome)) => self.finish_beat(beat.purpose().clone(), outcome),
                        Err(e) => self.status = format!("Error: {e}"),
                    }
                    return;
                }
            }
        }
        match self.session.floor_adjustment_purpose() {
            Some(purpose) => self.start_beat(purpose),
            None => self.status = "There is no next floor.".into(),
        }
    }

    /// Enter the next floor after its adjustment beat ended: the model's
    /// adjustment if it was accepted, otherwise the offline rules. Which
    /// one set the floor up is always said.
    fn finish_transition(&mut self, outcome: NarrativeOutcome) {
        let entered = self.session.after_adjustment(outcome);
        self.show_transition(entered);
    }

    fn show_transition(&mut self, entered: Result<FloorTransition, AppError>) {
        match entered {
            Ok(t) => {
                let note = match &t.adjuster {
                    Adjuster::Model { .. } => format!(
                        "[Next floor adjusted by the model ({}).]",
                        self.worker.provider_name()
                    ),
                    Adjuster::Fallback { fired, reason } => format!(
                        "[Next floor set up offline by the fallback rules ({} applied){}.]",
                        fired.len(),
                        reason
                            .as_deref()
                            .map(|r| format!(": {r}"))
                            .unwrap_or_default()
                    ),
                };
                let mut lines = vec![note.clone()];
                lines.extend(describe_all(self.session.world(), &t.committed.events));
                self.push(lines);
                self.intermission = Some(intermission(
                    self.session.world(),
                    &t.committed.events,
                    note,
                ));
                self.stand = true;
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn stand_visible(&self) -> bool {
        self.stand && self.intermission.is_none() && self.session.world().intermission().is_some()
    }

    /// The target for the class skill: an adjacent hostile for a skill
    /// aimed at a foe, nobody for a self-targeted one.
    fn skill_target(&self) -> Result<Option<dungeon404_domain::CharacterId>, String> {
        let world = self.session.world();
        let skill = world
            .player()
            .class
            .as_deref()
            .and_then(content::class)
            .and_then(|c| content::skill(&c.skill))
            .ok_or_else(|| "You have no skill.".to_owned())?;
        if skill.target == content::SkillTarget::User {
            return Ok(None);
        }
        let me = world.player().position;
        world
            .characters()
            .find(|c| c.is_alive() && c.is_hostile() && c.position.is_adjacent(me))
            .map(|c| Some(c.id))
            .ok_or_else(|| format!("{} needs an adjacent foe.", skill.name))
    }

    fn talk_target(&self) -> Option<dungeon404_domain::CharacterId> {
        let world = self.session.world();
        let me = world.player().position;
        world
            .characters()
            .filter(|c| c.is_alive() && c.position.is_adjacent(me))
            // Friendly first; a hostile only if it has something to say.
            .filter(|c| !c.is_hostile() || world.will_talk(c))
            .min_by_key(|c| (c.is_hostile(), c.id))
            .map(|c| c.id)
    }

    /// Draw everything; returns the number of finale pages (0 before it).
    fn draw(&self, frame: &mut Frame) -> usize {
        let world = self.session.world();
        let [top, log_area, footer] = Layout::vertical([
            Constraint::Length(world.map().height() + 2),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let [map_area, side] = Layout::horizontal([
            Constraint::Length(world.map().width() + 2),
            Constraint::Min(24),
        ])
        .areas(top);

        frame.render_widget(
            Paragraph::new(map_lines(world))
                .block(Block::bordered().title(world.floor_content().def.name.as_str())),
            map_area,
        );
        frame.render_widget(
            Paragraph::new(self.side_lines(world))
                .block(Block::bordered().title("Status"))
                .wrap(Wrap { trim: true }),
            side,
        );
        let visible = usize::from(log_area.height.saturating_sub(2));
        let start = self.log.len().saturating_sub(visible);
        let log: Vec<Line> = self.log[start..]
            .iter()
            .map(|l| Line::raw(l.as_str()))
            .collect();
        frame.render_widget(
            Paragraph::new(log)
                .block(Block::bordered().title("Log"))
                .wrap(Wrap { trim: false }),
            log_area,
        );
        let help = if !self.status.is_empty() {
            self.status.clone()
        } else if needs_class(world) {
            "1-4 pick a class · q quit".to_owned()
        } else if self.intermission.is_some() {
            "Enter continues · q quit".to_owned()
        } else if self.stand_visible() {
            "1-9 buy · o open the loot box · Enter starts the floor · q quit".to_owned()
        } else if self.beat.is_some() {
            let spin = SPINNER[self.tick / 4 % SPINNER.len()];
            format!("{spin} Preparing the next floor... (Esc: set it up offline instead)")
        } else if self.session.world().conversation().is_some() {
            "1-9 choose · Esc walk away · q quit".to_owned()
        } else if self.session.world().is_campaign_completed() {
            "Enter next page · b back · s skip to the end · q quit".to_owned()
        } else if self.session.world().is_floor_completed() {
            "Floor complete. Enter continues to the next floor · q quit".to_owned()
        } else if self.session.world().player().is_defeated() {
            if world.can_restart_floor() {
                "r start this floor again · q quit".to_owned()
            } else {
                "You were defeated. Press q to quit.".to_owned()
            }
        } else {
            "move hjkl/arrows · t talk · s skill · g pick up · u/e/d/v use/wear/drop/give · > exit · . wait · q quit"
                .to_owned()
        };
        frame.render_widget(
            Paragraph::new(help).style(Style::new().fg(Color::Yellow)),
            footer,
        );
        draw_conversation(frame, map_area, world);
        if world.is_campaign_completed() {
            return draw_finale(frame, world, self.finale_page);
        }
        if world.player().is_defeated() {
            draw_defeat(frame, world);
        }
        if needs_class(world) {
            draw_class_picker(frame);
        }
        if let Some(i) = &self.intermission {
            let mut lines: Vec<Line<'static>> = i.lines.iter().cloned().map(Line::from).collect();
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "Press Enter to continue.",
                Style::new().fg(Color::DarkGray),
            ));
            draw_dialog(frame, &i.title, lines);
        } else if self.stand_visible() {
            draw_stand(frame, world);
        }
        if self.approval.is_some()
            && let Some(budget) = &self.budget
        {
            draw_approval(frame, budget);
        }
        0
    }

    fn side_lines(&self, world: &World) -> Vec<Line<'static>> {
        let p = world.player();
        let location = world
            .map()
            .location_at(p.position)
            .map_or("Corridor", |l| l.name.as_str())
            .to_owned();
        let mut lines = vec![
            Line::from(format!("HP {}/{}", p.hp, p.max_hp)),
            Line::from(format!(
                "Turn {}  Rev {}",
                world.turn().get(),
                world.revision()
            )),
            Line::from(format!("XP {}  Credits {}", p.xp, p.credits)),
            {
                let s = world.player_stats();
                Line::from(format!(
                    "Attack +{}  Armor {}  Damage d{}",
                    s.attack_bonus, s.armor, s.damage_die
                ))
            },
            Line::from(skill_line(world)),
            Line::from(format!(
                "Floor {}/{}",
                world.floor_index() + 1,
                content::catalog().floors.len()
            )),
            Line::from(location),
            Line::from(exit_status(world)),
            Line::from(""),
        ];
        let inventory: Vec<_> = world.inventory().collect();
        if !inventory.is_empty() {
            lines.push(Line::styled(
                "Carrying",
                Style::new().add_modifier(Modifier::BOLD),
            ));
            for (n, item) in (1..).zip(inventory) {
                let name = content::item_template(&item.template).map_or("?", |t| t.name.as_str());
                let worn = if item.equipped { " (worn)" } else { "" };
                lines.push(Line::from(format!("{n} {name}{worn}")));
            }
            lines.push(Line::from(""));
        }
        for q in world
            .quests()
            .filter(|q| q.status == dungeon404_domain::QuestStatus::Active)
        {
            let giver = world
                .character(q.giver)
                .map_or("?", |c| c.identity.name.as_str());
            let task = match q.primitive {
                dungeon404_domain::QuestPrimitive::Retrieve { item, location } => {
                    let what = world
                        .item(item)
                        .and_then(|i| content::item_template(&i.template))
                        .map_or("?", |t| t.name.as_str());
                    let place = world
                        .map()
                        .location(location)
                        .map_or("?", |l| l.name.as_str());
                    format!("{what} ({place}) -> {giver}")
                }
                dungeon404_domain::QuestPrimitive::Negotiate { with } => {
                    let who = world
                        .character(with)
                        .map_or("?", |c| c.identity.name.as_str());
                    format!("talk {who} round, for {giver}")
                }
                dungeon404_domain::QuestPrimitive::Investigate { .. } => {
                    format!(
                        "{} -> {giver}",
                        dungeon404_application::presentation::task_summary(world, q)
                    )
                }
            };
            lines.push(Line::from(format!("Task: {task}")));
        }
        for c in world.characters().filter(|c| c.tier != Tier::Generic) {
            let status = if !c.is_alive() {
                " (dead)".to_owned()
            } else if c.is_hostile() {
                format!(
                    " {}/{}{}",
                    c.mechanics.hp,
                    c.mechanics.max_hp,
                    status_list(&c.mechanics.statuses)
                )
            } else {
                String::new()
            };
            lines.push(Line::from(format!(
                "{} {}{}",
                glyph(c),
                c.identity.name,
                status
            )));
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!(
                "Narrative: {}",
                if self.offline {
                    "offline rules"
                } else {
                    self.worker.provider_name()
                }
            ),
            Style::new().fg(Color::DarkGray),
        ));
        if let Some(spend) = self.budget.as_ref().and_then(|b| b.spend().ok()) {
            lines.push(Line::styled(
                format!(
                    "Spent ${:.2} of ${:.2}",
                    usd(spend.session),
                    usd(spend.caps.session_micros)
                ),
                Style::new().fg(Color::DarkGray),
            ));
            lines.push(Line::styled(
                format!(
                    "Campaign ${:.2} of ${:.2}",
                    usd(spend.campaign),
                    usd(spend.caps.campaign_micros)
                ),
                Style::new().fg(Color::DarkGray),
            ));
        }
        lines.push(Line::styled(
            format!("Seed {}", world.seed()),
            Style::new().fg(Color::DarkGray),
        ));
        lines
    }
}

/// What stands between the player and the exit.
fn exit_status(world: &World) -> String {
    if !world.exit_unlocked() {
        let pass = content::item_template(world.exit_pass()).map_or("a pass", |t| t.name.as_str());
        format!("Exit: needs {pass}")
    } else if let Some(boss) = world.guarding_boss() {
        format!("Exit: sealed by {}", boss.identity.name)
    } else {
        "Exit: open".to_owned()
    }
}

fn usd(micros: u64) -> f64 {
    dungeon404_infrastructure::openai::micros_to_usd(micros)
}

/// Ask before spending past a cap (ADR 0002 §7).
fn draw_approval(frame: &mut Frame, budget: &BudgetLedger) {
    let (session, campaign, caps) = budget
        .spend()
        .map_or((0, 0, budget.caps()), |s| (s.session, s.campaign, s.caps));
    let step = usd(caps.session_micros);
    let lines = vec![
        Line::from("The local spending cap was reached; nothing was sent."),
        Line::styled(
            format!(
                "This session ${:.2} of ${:.2}; campaign ${:.2} of ${:.2}.",
                usd(session),
                usd(caps.session_micros),
                usd(campaign),
                usd(caps.campaign_micros)
            ),
            Style::new().fg(Color::DarkGray),
        ),
        Line::from(""),
        Line::from(format!(
            "[a] Allow ${step:.2} more for this session and retry"
        )),
        Line::from("[n] Not now (the story waits; mechanics continue)"),
    ];
    draw_dialog(frame, "Spending cap", lines);
}

/// "  [check: 60% success, 20% partial]" for a negotiation, else nothing.
fn odds_label(odds: Option<dungeon404_domain::CheckOdds>) -> String {
    use dungeon404_domain::CheckOdds;
    match odds {
        None => String::new(),
        Some(o) if o.partial > 0 => format!(
            "  [check: {}% success, {}% partial]",
            CheckOdds::percent(o.success),
            CheckOdds::percent(o.partial)
        ),
        Some(o) => format!("  [check: {}% success]", CheckOdds::percent(o.success)),
    }
}

/// " (stunned 1, exposed 2)", or nothing.
fn status_list(statuses: &dungeon404_domain::Statuses) -> String {
    if statuses.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = statuses
        .iter()
        .map(|(s, t)| format!("{} {t}", s.label()))
        .collect();
    format!(" ({})", parts.join(", "))
}

/// The class skill and its cooldown, plus the player's statuses.
fn skill_line(world: &World) -> String {
    let skill = world
        .player()
        .class
        .as_deref()
        .and_then(content::class)
        .and_then(|c| content::skill(&c.skill));
    let mut line = match skill {
        Some(s) => match world.skill_cooldown() {
            0 => format!("Skill: {} (ready)", s.name),
            n => format!("Skill: {} ({n} turns)", s.name),
        },
        None => "Skill: none".to_owned(),
    };
    line.push_str(&status_list(&world.player().statuses));
    line
}

/// A fresh campaign waits for its class before the first move.
fn needs_class(world: &World) -> bool {
    // Also after floor 1 is started again.
    world.player().class.is_none()
        && world.floor_index() == 0
        && world.turn() == dungeon404_domain::Turn::default()
        && world.conversation().is_none()
}

fn draw_class_picker(frame: &mut Frame) {
    let mut lines = vec![
        Line::styled(
            "Welcome, contestant. Who are you tonight?",
            Style::new().fg(Color::Yellow),
        ),
        Line::from(""),
    ];
    for (n, c) in (1..).zip(&content::catalog().classes) {
        let s = c.stats;
        let kit: Vec<String> = c.kit.iter().map(|k| item_label(k)).collect();
        lines.push(Line::styled(
            format!("[{n}] {}: {}", c.name, c.pitch),
            Style::new().add_modifier(Modifier::BOLD),
        ));
        if let Some(skill) = content::skill(&c.skill) {
            lines.push(Line::from(format!(
                "Skill: {} ({} turns): {}",
                skill.name, skill.cooldown, skill.description
            )));
        }
        lines.push(Line::from(format!(
            "HP {}, attack +{}, armor {}, d{}. Kit: {}.",
            s.max_hp,
            s.attack_bonus,
            s.armor,
            s.damage_die,
            if kit.is_empty() {
                "nothing".to_owned()
            } else {
                kit.join(", ")
            }
        )));
    }
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "Press a number to sign on. q quits.",
        Style::new().fg(Color::DarkGray),
    ));
    draw_dialog(frame, "Sign-on", lines);
}

/// The sponsor stand: credits, pockets, the shop and the loot box.
fn draw_stand(frame: &mut Frame, world: &World) {
    let mut lines = vec![
        Line::styled(
            format!(
                "Credits: {}. Pockets: {} of {}.",
                world.player().credits,
                world.inventory().count(),
                content::rules().limits.inventory_capacity
            ),
            Style::new().fg(Color::Yellow),
        ),
        Line::from(""),
    ];
    lines.extend(sponsor_stand(world).into_iter().map(Line::from));
    lines.push(Line::from(""));
    lines.push(Line::styled(
        "Press Enter to start the floor. The stand closes with your first turn (b reopens it until then).",
        Style::new().fg(Color::DarkGray),
    ));
    draw_dialog(frame, "Sponsor stand", lines);
}

/// The intermission for the floor just entered by `events`: who set it up,
/// the model's recap (labelled), and what changed from the authored plan.
fn intermission(world: &World, events: &[DomainEvent], source_note: String) -> Intermission {
    let mut lines = vec![source_note.trim_matches(['[', ']']).to_owned()];
    for e in events {
        if let DomainEvent::FloorEntered { recap, source, .. } = e
            && let (Some(r), AdjustmentSource::Model { .. }) = (recap, source)
        {
            lines.push(String::new());
            lines.push(format!("Recap (model-written): {r}"));
        }
    }
    let earned = achievements_of(world, world.floor_index().saturating_sub(1));
    if !earned.is_empty() {
        lines.push(String::new());
        lines.push("Achievements:".to_owned());
        lines.extend(earned.into_iter().map(|l| format!("- {l}")));
    }
    lines.push(String::new());
    lines.push("What changed:".to_owned());
    lines.extend(floor_setup(world).into_iter().map(|l| format!("- {l}")));
    Intermission {
        title: format!(
            "Floor {}: {}",
            world.floor_index() + 1,
            world.floor_content().def.name
        ),
        lines,
    }
}

/// Widest finale text, and the rows and columns around it: a border, a blank
/// column each side, a blank row and the page number.
const FINALE_WIDTH: u16 = 72;

/// Break `text` into lines of at most `width` characters, at spaces.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split_whitespace() {
            let longer = line.chars().count() + 1 + word.chars().count();
            if !line.is_empty() && longer > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(word);
        }
        lines.push(line);
    }
    lines
}

/// Lay the finale's sections out on pages of `width` by `height`: every
/// section starts a page, and a paragraph is kept whole unless it is longer
/// than a page.
fn paginate(sections: &[Vec<String>], width: usize, height: usize) -> Vec<Vec<String>> {
    let height = height.max(1);
    let mut pages: Vec<Vec<String>> = Vec::new();
    for section in sections {
        let mut page: Vec<String> = Vec::new();
        for paragraph in section {
            let lines = wrap(paragraph, width.max(1));
            if !page.is_empty() {
                if page.len() + 1 + lines.len() <= height {
                    page.push(String::new());
                } else {
                    pages.push(std::mem::take(&mut page));
                }
            }
            for line in lines {
                if page.len() == height {
                    pages.push(std::mem::take(&mut page));
                }
                page.push(line);
            }
        }
        if !page.is_empty() {
            pages.push(page);
        }
    }
    pages
}

/// The finale over the whole screen (above the footer): page `page`, or the
/// last if there are fewer. Returns how many pages there are.
fn draw_finale(frame: &mut Frame, world: &World, page: usize) -> usize {
    let (Some(finale), Some(sections)) = (world.finale(), finale_sections(world)) else {
        return 0;
    };
    let screen = frame.area();
    let area = ratatui::layout::Rect {
        height: screen.height.saturating_sub(1),
        ..screen
    };
    let width = area.width.min(FINALE_WIDTH + 4);
    let pages = paginate(
        &sections,
        usize::from(width.saturating_sub(4)),
        usize::from(area.height.saturating_sub(4)),
    );
    let page = page.min(pages.len().saturating_sub(1));
    let mut lines: Vec<Line> = pages
        .get(page)
        .into_iter()
        .flatten()
        .map(|l| Line::raw(l.as_str()))
        .collect();
    let rows = usize::from(area.height.saturating_sub(3));
    lines.resize(rows.max(lines.len()), Line::from(""));
    lines.push(Line::styled(
        format!("Page {} of {}", page + 1, pages.len()),
        Style::new().fg(Color::DarkGray),
    ));
    let rect = ratatui::layout::Rect {
        x: area.x + (area.width - width) / 2,
        width,
        ..area
    };
    frame.render_widget(Clear, area);
    frame.render_widget(
        Paragraph::new(lines).block(
            Block::bordered()
                .padding(ratatui::widgets::Padding::horizontal(1))
                .border_style(Style::new().fg(Color::Yellow))
                .title(finale.title),
        ),
        rect,
    );
    pages.len()
}

/// Shown when the player is defeated: the way back, if there is one.
fn draw_defeat(frame: &mut Frame, world: &World) {
    let mut lines = vec![
        Line::styled(
            format!(
                "You were defeated on floor {}: {}.",
                world.floor_index() + 1,
                world.floor_content().def.name
            ),
            Style::new().fg(Color::Red),
        ),
        Line::from(""),
    ];
    if world.can_restart_floor() {
        lines.push(Line::from(
            "r  Start this floor again, just as you first entered it. What you \
             did on it is undone. The ending will mention it.",
        ));
    } else {
        lines.push(Line::from(
            "This save is from an older version that did not record how you \
             entered the floor, so it cannot be started again.",
        ));
    }
    lines.push(Line::from("q  Quit. You can come back to this later."));
    draw_dialog(frame, "Defeated", lines);
}

fn draw_dialog(frame: &mut Frame, title: &str, lines: Vec<Line<'static>>) {
    let area = frame.area();
    let width = area.width.min(64);
    // Room for the wrapped lines and the border.
    let inner = usize::from(width.saturating_sub(2)).max(1);
    let rows: usize = lines.iter().map(|l| l.width().div_ceil(inner).max(1)).sum();
    let wanted = u16::try_from(rows + 3).unwrap_or(u16::MAX).max(9);
    let height = wanted.min(area.height);
    let rect = ratatui::layout::Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(Block::bordered().title(title.to_owned())),
        rect,
    );
}

/// The open conversation, drawn over the map: the speaker's line and the
/// numbered choices on offer. The log keeps the transcript.
fn draw_conversation(frame: &mut Frame, area: ratatui::layout::Rect, world: &World) {
    let (Some(conv), Some(node)) = (world.conversation(), world.current_node()) else {
        return;
    };
    let speaker = world
        .character(conv.with)
        .map_or("Someone", |c| c.identity.name.as_str())
        .to_owned();
    let mut lines = vec![
        Line::from(world.node_line(node).into_owned()),
        Line::from(""),
    ];
    for o in world.dialogue_options() {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{}. ", u16::from(o.option) + 1),
                Style::new().fg(Color::Yellow),
            ),
            Span::raw(o.text),
            Span::styled(odds_label(o.odds), Style::default().fg(Color::Yellow)),
        ]));
    }
    lines.push(Line::styled(
        "Esc. (walk away)",
        Style::new().fg(Color::DarkGray),
    ));
    let rect = area.inner(ratatui::layout::Margin::new(2, 1));
    frame.render_widget(Clear, rect);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: true })
            .block(Block::bordered().title(speaker)),
        rect,
    );
}

fn glyph(c: &Character) -> char {
    if !c.is_alive() {
        return '%';
    }
    content::archetype(c.archetype.as_str()).map_or('?', |a| a.glyph)
}

fn map_lines(world: &World) -> Vec<Line<'static>> {
    let map = world.map();
    (0..map.height())
        .map(|y| {
            let spans: Vec<Span> = (0..map.width())
                .map(|x| {
                    let p = Pos::new(x, y);
                    if world.player().position == p {
                        return Span::styled(
                            "@",
                            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
                        );
                    }
                    let living = world.living_character_at(p);
                    let dead = world
                        .characters()
                        .find(|c| !c.is_alive() && c.position == p);
                    if let Some(c) = living.or(dead) {
                        let color = if !c.is_alive() {
                            Color::DarkGray
                        } else if c.is_hostile() {
                            Color::Red
                        } else {
                            Color::Cyan
                        };
                        return Span::styled(glyph(c).to_string(), Style::new().fg(color));
                    }
                    if let Some(item) = world.items_at(p).next() {
                        let g = content::item_template(&item.template).map_or('*', |t| t.glyph);
                        return Span::styled(g.to_string(), Style::new().fg(Color::LightBlue));
                    }
                    let tile = map.tile(p);
                    let color = match tile {
                        dungeon404_domain::map::Tile::Wall => Color::DarkGray,
                        dungeon404_domain::map::Tile::Exit => Color::Green,
                        dungeon404_domain::map::Tile::Hazard => Color::Magenta,
                        _ => Color::Gray,
                    };
                    Span::styled(tile.glyph().to_string(), Style::new().fg(color))
                })
                .collect();
            Line::from(spans)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dungeon404_domain::Command;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn screen(world: &World) -> String {
        let mut terminal = Terminal::new(TestBackend::new(70, 20)).expect("terminal");
        terminal
            .draw(|f| draw_conversation(f, f.area(), world))
            .expect("draw");
        let buffer = terminal.backend().buffer();
        (0..buffer.area.height)
            .map(|y| {
                (0..buffer.area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The longest remark, the authored line after it and every choice fit
    /// the panel, whose size is the map's on any terminal.
    #[test]
    fn the_longest_remark_leaves_room_for_every_choice() {
        let map = World::new_campaign(31).expect("campaign");
        let map = map.map();
        // Inside the margin and the border.
        let width = usize::from(map.width()) + 2 - 4 - 2;
        let height = usize::from(map.height()) + 2 - 2 - 2;
        for f in &content::catalog().floors {
            for k in &f.knobs {
                let content::KnobDef::TextSlot {
                    key,
                    node,
                    max_chars,
                } = k
                else {
                    continue;
                };
                let (_, def) = f.dialogue_node(node).expect("node");
                let remark = "remarks ".repeat(max_chars / 8);
                let said = wrap(&format!("{remark}{}", def.line), width).len();
                let choices: usize = def
                    .choices
                    .iter()
                    .map(|c| wrap(&format!("1. {}", c.text), width).len())
                    .sum();
                let rows = said + 1 + choices + 1;
                assert!(rows <= height, "{}: {key}: {rows} > {height}", f.key);
            }
        }
    }

    #[test]
    fn conversation_panel_shows_line_and_numbered_choices() {
        let mut world = World::new_campaign(31).expect("campaign");
        assert!(
            screen(&world).trim().is_empty(),
            "nothing drawn outside talk"
        );
        let clerk = world.character_by_key("clerk").expect("clerk").id;
        for _ in 0..300 {
            let at = world.character(clerk).expect("clerk").position;
            let me = world.player().position;
            let hostile = Direction::ALL.into_iter().find(|d| {
                me.step(*d)
                    .and_then(|p| world.living_character_at(p))
                    .is_some_and(Character::is_hostile)
            });
            let Some(dir) = hostile.or_else(|| world.step_toward_adjacent(at)) else {
                break;
            };
            world
                .execute(&Command::Player(PlayerCommand::Move { dir }))
                .expect("step");
        }
        world
            .execute(&Command::Player(PlayerCommand::Talk { target: clerk }))
            .expect("talk");
        let text = screen(&world);
        assert!(text.contains("Wendeline Prisk"), "{text}");
        assert!(text.contains("Welcome to Intake!"), "{text}");
        assert!(text.contains("1. What kind of favour?"), "{text}");
        assert!(text.contains("2. I don't do favours"), "{text}");
        assert!(text.contains("Esc. (walk away)"), "{text}");
    }

    fn walk_to(world: &mut World, target: dungeon404_domain::CharacterId) {
        for _ in 0..300 {
            let at = world.character(target).expect("target").position;
            let me = world.player().position;
            let hostile = Direction::ALL.into_iter().find(|d| {
                me.step(*d)
                    .and_then(|p| world.living_character_at(p))
                    .is_some_and(Character::is_hostile)
            });
            let Some(dir) = hostile.or_else(|| world.step_toward_adjacent(at)) else {
                return;
            };
            world
                .execute(&Command::Player(PlayerCommand::Move { dir }))
                .expect("step");
        }
    }

    fn say(world: &mut World, prefix: &str) {
        let option = world
            .dialogue_options()
            .into_iter()
            .find(|o| o.text.starts_with(prefix))
            .unwrap_or_else(|| panic!("no choice {prefix:?}"))
            .option;
        world
            .execute(&Command::Player(PlayerCommand::Choose { option }))
            .expect("choose");
    }

    #[test]
    fn the_stand_shows_prices_and_exact_odds() {
        // The stand opens on entering floor 2; a scratch floor 1 finish is
        // the application tests' job, so edit a serialised world.
        let world = World::new_campaign(31).expect("campaign");
        let mut v = serde_json::to_value(&world).expect("json");
        v["floor"] = 1.into();
        v["intermission"] = serde_json::json!({ "sold": [1], "box_opened": false });
        v["player"]["credits"] = 60.into();
        let mut knobs = dungeon404_domain::content::KnobSet::defaults();
        knobs.set("featured_offer", "prop_breastplate");
        knobs.set("loot_table", "medical");
        v["knobs"] = serde_json::to_value(&knobs).expect("knobs");
        let world: World = serde_json::from_value(v).expect("world");
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
        terminal.draw(|f| draw_stand(f, &world)).expect("draw");
        let text = terminal.backend().to_string();
        for part in [
            "Credits: 60.",
            "[1] First-aid kit (heals 8): 15 credits",
            "[2] Glimmer Cola (heals 6): sold out",
            "Prop breastplate",
            "picked for you",
            "Packed by the first-aid tent.",
            "40% Glimmer Cola",
            "Press Enter to start the floor.",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
    }

    /// A finished campaign in which everybody was met.
    fn finished() -> World {
        let state = include_str!("../../infrastructure/tests/fixtures/finished_r10_m5.2.json");
        let mut v: serde_json::Value = serde_json::from_str(state).expect("json");
        v["restarts"] = 3.into();
        serde_json::from_value(v).expect("world")
    }

    #[test]
    fn the_finale_can_be_paged_through_and_loses_nothing() {
        let world = finished();
        let finale = world.finale().expect("a finale");
        for (width, height) in [(80, 24), (120, 50), (50, 16)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("terminal");
            let mut show = |page| {
                let mut pages = 0;
                terminal
                    .draw(|f| pages = draw_finale(f, &world, page))
                    .expect("draw");
                let buffer = terminal.backend().buffer();
                let text = (0..height)
                    .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
                    .collect::<Vec<String>>()
                    .join("\n");
                (pages, text)
            };
            let (pages, first) = show(0);
            assert!(pages > 3, "{width}x{height}: {pages}");
            assert!(first.contains(finale.title), "{first}");
            let mut all = String::new();
            for page in 0..pages {
                let (_, text) = show(page);
                assert!(
                    text.contains(&format!("Page {} of {pages}", page + 1)),
                    "{text}"
                );
                all.push_str(&text);
            }
            let words = |t: &str| {
                t.split(|c: char| c.is_whitespace() || c == '│')
                    .filter(|w| !w.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let all = words(&all);
            for t in finale_sections(&world).expect("sections")[2].iter() {
                assert!(all.contains(&words(t)), "{width}x{height}: {t}");
            }
            for (who, t) in &finale.people {
                let start: Vec<&str> = t.split(' ').take(5).collect();
                assert!(all.contains(&start.join(" ")), "{width}x{height}: {who}");
            }
            // Past the end shows the last page, with the summary.
            assert!(words(&show(99).1).contains("starting a floor again 3 times"));
        }
    }

    #[test]
    fn defeat_offers_the_floor_again_only_if_its_start_is_known() {
        let mut v = serde_json::to_value(World::new_campaign(31).expect("campaign")).expect("json");
        v["player"]["hp"] = 0.into();
        let show = |v: &serde_json::Value| {
            let world: World = serde_json::from_value(v.clone()).expect("world");
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
            terminal.draw(|f| draw_defeat(f, &world)).expect("draw");
            terminal.backend().to_string()
        };
        assert!(show(&v).contains("r  Start this floor again"));
        v["checkpoint"] = serde_json::Value::Null;
        let text = show(&v);
        assert!(
            !text.contains("r  Start") && text.contains("older version"),
            "{text}"
        );
    }

    #[test]
    fn a_check_shows_its_odds() {
        let mut world = World::new_campaign(31).expect("campaign");
        for (who, lines) in [
            ("guard", vec!["You look like a man waiting on paperwork."]),
            ("clerk", vec!["What kind of favour?", "Not today."]),
            ("clerk", vec!["About Officer Pike's transfer request"]),
        ] {
            let id = world.character_by_key(who).expect(who).id;
            walk_to(&mut world, id);
            world
                .execute(&Command::Player(PlayerCommand::Talk { target: id }))
                .expect("talk");
            for l in lines {
                say(&mut world, l);
            }
            if who == "guard" {
                world.execute(&Command::Player(PlayerCommand::Leave)).ok();
            }
        }
        let text = screen(&world);
        assert!(
            text.contains("He's earned it. Stamp it.  [check: 35% success, 20% partial]"),
            "{text}"
        );
    }
}
