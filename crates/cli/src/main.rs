//! Dungeon404 executable: wires the SQLite journal and the mock narrative
//! provider into the game session and runs the terminal UI.

mod tui;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use dungeon404_application::{GameSession, JournalStore};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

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

fn demo(seed: u64) -> Result<(), BoxError> {
    let mut s = GameSession::new_campaign(SqliteJournal::in_memory()?, seed)?;
    println!("Dungeon404 demo, seed {seed}, provider: mock");
    let end = dungeon404_application::autopilot::run(&mut s, &MockProvider, &mut |line| {
        println!("  {line}");
    })?;
    let report = s.verify_journal()?;
    println!(
        "{end:?}; journal verified: {} entries, revision {}, state hash {}",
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
