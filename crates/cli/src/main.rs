//! Dungeon404 executable: wires the SQLite journal and the mock narrative
//! provider into the game session and runs the terminal UI.

mod tui;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use dungeon404_application::presentation::describe_all;
use dungeon404_application::{GameSession, JournalStore, NarrativeOutcome};
use dungeon404_domain::{Direction, PlayerCommand};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};
use dungeon404_narrative::NarrativePurpose;

const USAGE: &str = "\
Dungeon404 (milestone M0: mechanics, journal and mock narrative provider)

USAGE:
    dungeon404 [play] [--db PATH] [--seed N] [--new]
    dungeon404 replay [--db PATH]
    dungeon404 demo [--seed N]
    dungeon404 help

COMMANDS:
    play     Terminal UI. Continues the latest campaign in the journal, or
             starts a new one (--new forces a new campaign).
    replay   Re-execute the latest campaign's journal from genesis without
             any provider and verify every event and state hash.
    demo     Headless scripted session on an in-memory journal.

OPTIONS:
    --db PATH   Journal file (default: dungeon404.sqlite3)
    --seed N    Campaign seed for a new campaign (default: random)

The narrative provider in M0 is a local mock: no network, no credentials.";

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Play,
    Replay,
    Demo,
    Help,
}

#[derive(Debug)]
struct Args {
    mode: Mode,
    db: PathBuf,
    seed: Option<u64>,
    new: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        mode: Mode::Play,
        db: PathBuf::from("dungeon404.sqlite3"),
        seed: None,
        new: false,
    };
    let mut first = true;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "play" if first => parsed.mode = Mode::Play,
            "replay" if first => parsed.mode = Mode::Replay,
            "demo" if first => parsed.mode = Mode::Demo,
            "help" | "-h" | "--help" => parsed.mode = Mode::Help,
            "--db" => parsed.db = args.next().ok_or("--db needs a path")?.into(),
            "--seed" => {
                let v = args.next().ok_or("--seed needs a number")?;
                parsed.seed = Some(v.parse().map_err(|_| format!("invalid seed {v:?}"))?);
            }
            "--new" => parsed.new = true,
            other => return Err(format!("unknown argument {other:?}")),
        }
        first = false;
    }
    Ok(parsed)
}

/// Seed for a new campaign. Uses the process's random hasher keys; the seed
/// is recorded with the campaign, so rules never depend on it being random.
fn fresh_seed() -> u64 {
    let mut h = RandomState::new().build_hasher();
    h.write_u8(0);
    h.finish()
}

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match args.mode {
        Mode::Help => {
            println!("{USAGE}");
            Ok(())
        }
        Mode::Play => play(&args),
        Mode::Replay => replay(&args),
        Mode::Demo => demo(args.seed.unwrap_or(404)),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

type BoxError = Box<dyn std::error::Error>;

fn play(args: &Args) -> Result<(), BoxError> {
    if !std::io::stdout().is_terminal() {
        return Err("the terminal UI needs a TTY; try `dungeon404 demo`".into());
    }
    let store = SqliteJournal::open(&args.db)?;
    let session = if args.new {
        None
    } else {
        GameSession::open_latest(store)?
    };
    let session = match session {
        Some(s) => s,
        None => GameSession::new_campaign(
            SqliteJournal::open(&args.db)?,
            args.seed.unwrap_or_else(fresh_seed),
        )?,
    };
    tui::run(session, &MockProvider)
}

fn replay(args: &Args) -> Result<(), BoxError> {
    if !args.db.exists() {
        return Err(format!("no journal at {}", args.db.display()).into());
    }
    let store = SqliteJournal::open(&args.db)?;
    let Some(campaign) = store.latest_campaign()? else {
        return Err("journal has no campaign".into());
    };
    let session = GameSession::open(store, campaign.id)?;
    let report = session.verify_journal()?;
    println!(
        "campaign {} (seed {}): {} entries replayed without provider; revision {}, state hash {}",
        campaign.id, campaign.seed, report.entries, report.final_revision, report.final_hash
    );
    Ok(())
}

fn print_outcome(session: &GameSession<SqliteJournal>, outcome: &NarrativeOutcome) {
    match outcome {
        NarrativeOutcome::Accepted(c) => {
            for line in describe_all(session.world(), &c.events) {
                println!("  {line}");
            }
        }
        other => println!("  [narrative: {}]", tui::outcome_note(other)),
    }
}

fn run_and_print(
    s: &mut GameSession<SqliteJournal>,
    command: PlayerCommand,
) -> Result<dungeon404_application::PlayerOutcome, BoxError> {
    let out = s.execute_player(command)?;
    for line in describe_all(s.world(), &out.committed.events) {
        println!("  {line}");
    }
    Ok(out)
}

fn demo(seed: u64) -> Result<(), BoxError> {
    let mut s = GameSession::new_campaign(SqliteJournal::in_memory()?, seed)?;
    let provider = MockProvider;
    println!("Dungeon404 demo, seed {seed}, provider: mock");
    let out = s.run_beat(&provider, NarrativePurpose::Opening)?;
    print_outcome(&s, &out);
    let clerk = s
        .world()
        .characters()
        .find(|c| c.archetype.as_str() == "clerk")
        .map(|c| c.id);
    if let Some(clerk) = clerk {
        // Walk over to the clerk.
        while let Some(dir) = s
            .world()
            .character(clerk)
            .and_then(|c| s.world().step_toward_adjacent(c.position))
        {
            run_and_print(&mut s, PlayerCommand::Move { dir })?;
        }
        for _ in 0..4 {
            let out = run_and_print(&mut s, PlayerCommand::Talk { target: clerk })?;
            for t in out.triggers {
                let beat = s.run_beat(&provider, t)?;
                print_outcome(&s, &beat);
            }
        }
    }
    // Hunt the floor's hostile drone.
    let drone = s
        .world()
        .characters()
        .find(|c| c.is_hostile())
        .map(|c| c.id);
    for _ in 0..80 {
        let w = s.world();
        let Some(d) = drone
            .and_then(|id| w.character(id))
            .filter(|d| d.is_alive())
        else {
            break;
        };
        if w.player().is_defeated() {
            break;
        }
        let me = w.player().position;
        let dir = Direction::ALL
            .into_iter()
            .find(|dir| me.step(*dir) == Some(d.position))
            .or_else(|| w.step_toward_adjacent(d.position));
        let cmd = dir.map_or(PlayerCommand::Wait, |dir| PlayerCommand::Move { dir });
        run_and_print(&mut s, cmd)?;
    }
    let report = s.verify_journal()?;
    println!(
        "journal verified: {} entries, revision {}, state hash {}",
        report.entries, report.final_revision, report.final_hash
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Args, String> {
        parse_args(s.split_whitespace().map(str::to_owned))
    }

    #[test]
    fn parses_commands_and_options() {
        let a = parse("").expect("default");
        assert_eq!(a.mode, Mode::Play);
        let a = parse("replay --db x.db").expect("replay");
        assert_eq!(a.mode, Mode::Replay);
        assert_eq!(a.db, PathBuf::from("x.db"));
        let a = parse("play --seed 7 --new").expect("play");
        assert_eq!((a.seed, a.new), (Some(7), true));
        assert!(parse("--seed nope").is_err());
        assert!(parse("dance").is_err());
    }

    #[test]
    fn demo_runs_headless() {
        demo(404).expect("demo");
    }
}
