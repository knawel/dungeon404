//! Minimal Ratatui front end. Renders only committed state and events.

use dungeon404_application::presentation::describe_all;
use dungeon404_application::{GameSession, NarrativeOutcome, NarrativeProvider};
use dungeon404_domain::content;
use dungeon404_domain::{Character, Direction, PlayerCommand, Pos, Tier, World};
use dungeon404_infrastructure::SqliteJournal;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::layout::{Constraint, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

const MAX_LOG: usize = 200;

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
enum Pending {
    Use,
    Drop,
    Give,
}

struct App<'p> {
    session: GameSession<SqliteJournal>,
    provider: &'p dyn NarrativeProvider,
    log: Vec<String>,
    status: String,
    pending: Option<Pending>,
    quit: bool,
}

pub fn run(
    session: GameSession<SqliteJournal>,
    provider: &dyn NarrativeProvider,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App {
        session,
        provider,
        log: Vec::new(),
        status: String::new(),
        pending: None,
        quit: false,
    };
    // History from the journal, so a reloaded game shows the same story.
    let history = app.session.recent_events(40)?;
    let lines = describe_all(app.session.world(), &history);
    app.push(lines);
    app.enter_floor();
    ratatui::run(|terminal| app.event_loop(terminal))?;
    Ok(())
}

impl App<'_> {
    fn push(&mut self, lines: impl IntoIterator<Item = String>) {
        self.log.extend(lines);
        let excess = self.log.len().saturating_sub(MAX_LOG);
        self.log.drain(..excess);
    }

    /// Prepare the floor if needed, then play the opening scene. A failed
    /// preparation leaves the floor closed; `r` retries (slice 4 adds the
    /// full retry / keep playing / save-and-quit modal).
    fn enter_floor(&mut self) {
        use dungeon404_narrative::NarrativePurpose;
        if self.session.needs_floor_preparation() {
            self.beat(NarrativePurpose::FloorPreparation);
            if self.session.needs_floor_preparation() {
                self.status = format!(
                    "The floor could not be prepared ({}). r retries, q saves and quits.",
                    self.status.trim_start_matches("Narrative: ")
                );
                return;
            }
        }
        if self.session.needs_opening() {
            self.beat(NarrativePurpose::Opening);
        }
    }

    fn beat(&mut self, purpose: dungeon404_narrative::NarrativePurpose) {
        match self.session.run_beat(self.provider, purpose) {
            Ok(NarrativeOutcome::Accepted(c)) => {
                let lines = describe_all(self.session.world(), &c.events);
                self.push(lines);
            }
            Ok(other) => self.status = format!("Narrative: {}", outcome_note(&other)),
            Err(e) => self.status = format!("Error: {e}"),
        }
    }

    fn event_loop(&mut self, terminal: &mut DefaultTerminal) -> std::io::Result<()> {
        while !self.quit {
            terminal.draw(|f| self.draw(f))?;
            if let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                self.on_key(key.code);
            }
        }
        Ok(())
    }

    fn on_key(&mut self, code: KeyCode) {
        self.status.clear();
        if let Some(pending) = self.pending.take() {
            if let Some(command) = self.item_command(pending, code) {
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
            KeyCode::Char('r') if self.session.needs_floor_preparation() => {
                self.enter_floor();
                return;
            }
            KeyCode::Char('g') | KeyCode::Char(',') => PlayerCommand::PickUp,
            KeyCode::Char('>') => PlayerCommand::Descend,
            KeyCode::Char(c @ ('u' | 'd' | 'v')) => {
                let pending = match c {
                    'u' => Pending::Use,
                    'd' => Pending::Drop,
                    _ => Pending::Give,
                };
                self.status = format!("{pending:?} which item? (1-8, Esc cancels)");
                self.pending = Some(pending);
                return;
            }
            _ => return,
        };
        self.execute(command);
    }

    fn item_command(&mut self, pending: Pending, code: KeyCode) -> Option<PlayerCommand> {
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
        Some(match pending {
            Pending::Use => PlayerCommand::Use { item },
            Pending::Drop => PlayerCommand::Drop { item },
            Pending::Give => match self.talk_target() {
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
                    self.beat(trigger);
                }
            }
            Err(e) => self.status = e.to_string(),
        }
    }

    fn talk_target(&self) -> Option<dungeon404_domain::CharacterId> {
        let world = self.session.world();
        let me = world.player().position;
        world
            .characters()
            .find(|c| c.is_alive() && !c.is_hostile() && c.position.is_adjacent(me))
            .map(|c| c.id)
    }

    fn draw(&self, frame: &mut Frame) {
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
            Paragraph::new(map_lines(world)).block(Block::bordered().title(content::FLOOR_NAME)),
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
        } else if self.session.world().is_floor_completed() {
            "Floor complete. Press q to quit (the journal is saved).".to_owned()
        } else if self.session.world().player().is_defeated() {
            "You were defeated. Press q to quit.".to_owned()
        } else {
            "move hjkl/arrows · t talk · g pick up · u/d/v use/drop/give · > exit · . wait · q quit"
                .to_owned()
        };
        frame.render_widget(
            Paragraph::new(help).style(Style::new().fg(Color::Yellow)),
            footer,
        );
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
            Line::from(format!("XP {}", p.xp)),
            Line::from(location),
            Line::from(""),
        ];
        let inventory: Vec<_> = world.inventory().collect();
        if !inventory.is_empty() {
            lines.push(Line::styled(
                "Carrying",
                Style::new().add_modifier(Modifier::BOLD),
            ));
            for (n, item) in (1..).zip(inventory) {
                let name = content::item_template(&item.template).map_or("?", |t| t.name);
                lines.push(Line::from(format!("{n} {name}")));
            }
            lines.push(Line::from(""));
        }
        for q in world
            .quests()
            .filter(|q| q.status == dungeon404_domain::QuestStatus::Active)
        {
            let dungeon404_domain::QuestPrimitive::Retrieve { item, location } = q.primitive;
            let what = world
                .item(item)
                .and_then(|i| content::item_template(&i.template))
                .map_or("?", |t| t.name);
            let giver = world
                .character(q.giver)
                .map_or("?", |c| c.identity.name.as_str());
            let place = world
                .map()
                .location(location)
                .map_or("?", |l| l.name.as_str());
            lines.push(Line::from(format!("Task: {what} ({place}) -> {giver}")));
        }
        for c in world.characters().filter(|c| c.tier != Tier::Generic) {
            let status = if c.is_alive() { "" } else { " (dead)" };
            lines.push(Line::from(format!(
                "{} {}{}",
                glyph(c),
                c.identity.name,
                status
            )));
        }
        let threads: Vec<_> = world.threads().collect();
        if !threads.is_empty() {
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "Concerns",
                Style::new().add_modifier(Modifier::BOLD),
            ));
            for t in threads {
                lines.push(Line::from(format!("- {}", t.stakes)));
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::styled(
            format!("Narrative: {}", self.provider.name()),
            Style::new().fg(Color::DarkGray),
        ));
        lines.push(Line::styled(
            format!("Seed {}", world.seed()),
            Style::new().fg(Color::DarkGray),
        ));
        lines
    }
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
