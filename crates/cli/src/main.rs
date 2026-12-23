//! Dungeon404 executable: wires configuration, logging, the SQLite journal
//! and the narrative provider worker into the game session and runs the
//! terminal UI.

mod tui;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use dungeon404_application::{BeatPolicy, GameSession, JournalStore};
use dungeon404_infrastructure::{
    ApiKey, AsyncNarrativeProvider, BlockingProvider, BudgetLedger, Config, MockProvider,
    NarrativeWorker, OpenAiProvider, OpenAiSettings, ProviderKind, SqliteJournal,
};

const USAGE: &str = "\
Dungeon404 (milestone M5: four authored floors that adapt to your choices and build)

USAGE:
    dungeon404 [play] [--db PATH] [--seed N] [--new] [--config PATH]
    dungeon404 replay [--db PATH]
    dungeon404 demo [--seed N] [--class KEY]
    dungeon404 help

COMMANDS:
    play     Terminal UI. Continues the latest campaign in the journal, or
             starts a new one (--new forces a new campaign).
    replay   Re-execute the latest campaign's journal from genesis without
             any provider and verify every event and state hash.
    demo     Headless scripted session on an in-memory journal.

OPTIONS:
    --db PATH   Journal file (default: dungeon404.sqlite3)
    --seed N        Campaign seed for a new campaign (default: random). The seed
                    reproduces the map and mechanics, not AI-written story;
                    the journal is what reproduces a story.
    --class KEY     demo only: brawler, fixer, grifter or medic (default:
                    brawler). In play the class is picked on screen.
    --config PATH   Settings file (default: config.toml if present; see
                    config.example.toml)

ENVIRONMENT:
    DUNGEON404_LOG  Log filter, e.g. info or debug. `play` logs to the
                    journal's path with a .log extension; other commands log
                    to stderr only when this is set. Logs never contain story
                    text, prompts or keys.
    OPENAI_API_KEY  API key for provider = \"openai\" (the variable's name is
                    set by openai.api_key_env). Never stored or logged.

PROVIDERS:
    The default is \"offline\": no network, no credentials, no cost. Fixed
    rules adapt each floor to what you did. Set provider = \"openai\" under [openai] in config.toml for live
    story generation through the OpenAI Responses API. Spending is guarded
    locally by [budget] caps (default $2 per session, $10 per campaign);
    the game asks before going over them. `demo` always uses the mock.";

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
    config: Option<PathBuf>,
    class: Option<String>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        mode: Mode::Play,
        db: PathBuf::from("dungeon404.sqlite3"),
        seed: None,
        new: false,
        config: None,
        class: None,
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
            "--class" => parsed.class = Some(args.next().ok_or("--class needs a key")?),
            "--config" => parsed.config = Some(args.next().ok_or("--config needs a path")?.into()),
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
        Mode::Replay => {
            init_logging(None);
            replay(&args)
        }
        Mode::Demo => demo(args.seed.unwrap_or(404), args.class.as_deref()),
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

fn load_config(args: &Args) -> Result<Config, BoxError> {
    let explicit = args.config.is_some();
    let path = args
        .config
        .clone()
        .unwrap_or_else(|| PathBuf::from("config.toml"));
    Ok(Config::load(&path, explicit)?)
}

/// Install the log subscriber. Never fails the program: logging is optional.
fn init_logging(file: Option<&Path>) {
    use tracing_subscriber::EnvFilter;
    let filter = std::env::var("DUNGEON404_LOG").ok();
    let builder = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_target(false)
        .with_env_filter(EnvFilter::new(filter.as_deref().unwrap_or("info")));
    match file {
        Some(path) => {
            let opened = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path);
            if let Ok(f) = opened {
                let _ = builder.with_writer(std::sync::Mutex::new(f)).try_init();
            }
        }
        None if filter.is_some() => {
            let _ = builder.with_writer(std::io::stderr).try_init();
        }
        None => {}
    }
}

/// The API key, if the configured provider needs one. Checked before any
/// campaign is created, so a missing key changes nothing on disk.
fn api_key(config: &Config) -> Result<Option<ApiKey>, BoxError> {
    match config.openai.provider {
        ProviderKind::Offline | ProviderKind::Mock => Ok(None),
        ProviderKind::Openai => {
            let var = &config.openai.api_key_env;
            let key = std::env::var(var)
                .ok()
                .and_then(ApiKey::new)
                .ok_or_else(|| {
                    format!(
                        "provider \"openai\" needs the API key in the environment variable {var} \
                     (for example: set -a; . ./.env; set +a)"
                    )
                })?;
            Ok(Some(key))
        }
    }
}

type ProviderParts = (Arc<dyn AsyncNarrativeProvider>, Option<Arc<BudgetLedger>>);

/// The provider and, for a paid one, its budget ledger.
fn provider(
    config: &Config,
    key: Option<ApiKey>,
    db: &Path,
    campaign: dungeon404_application::CampaignId,
) -> Result<ProviderParts, BoxError> {
    match key {
        None => Ok((Arc::new(BlockingProvider::new(MockProvider)), None)),
        Some(key) => {
            let budget = Arc::new(BudgetLedger::open(db, campaign, config.caps())?);
            let provider = OpenAiProvider::new(
                key,
                OpenAiSettings::from_config(config),
                config.pricing(),
                Arc::clone(&budget),
            )?;
            Ok((Arc::new(provider), Some(budget)))
        }
    }
}

fn play(args: &Args) -> Result<(), BoxError> {
    if !std::io::stdout().is_terminal() {
        return Err("the terminal UI needs a TTY; try `dungeon404 demo`".into());
    }
    let config = load_config(args)?;
    let key = api_key(&config)?;
    init_logging(Some(&args.db.with_extension("log")));
    let policy = BeatPolicy {
        repairs: config.openai.max_repair_attempts,
        ..BeatPolicy::default()
    };
    let store = SqliteJournal::open(&args.db)?;
    let latest = if args.new {
        None
    } else {
        store.latest_campaign()?
    };
    let (session, upgrade) = match latest {
        Some(c) => GameSession::open_upgrading(store, c.id)?,
        None => (
            GameSession::new_campaign(store, args.seed.unwrap_or_else(fresh_seed))?,
            None,
        ),
    };
    let notice = upgrade.map(|u| {
        format!(
            "[Save upgraded from {} to {}. A backup is next to it.]",
            u.from, u.to
        )
    });
    let (provider, budget) = provider(&config, key, &args.db, session.campaign().id)?;
    let worker = NarrativeWorker::new(provider, config.worker())?;
    tracing::info!(campaign = %session.campaign().id, seed = session.campaign().seed, provider = ?config.openai.provider, "session started");
    let offline = config.openai.provider == ProviderKind::Offline;
    tui::run(session, worker, policy, budget, offline, notice)
}

fn replay(args: &Args) -> Result<(), BoxError> {
    if !args.db.exists() {
        return Err(format!("no journal at {}", args.db.display()).into());
    }
    let store = SqliteJournal::open(&args.db)?;
    let Some(campaign) = store.latest_campaign()? else {
        return Err("journal has no campaign".into());
    };
    // Verifying never changes a save: an older one is upgraded by `play`.
    let session = GameSession::open(store, campaign.id)?;
    let report = session.verify_journal()?;
    println!(
        "campaign {} (seed {}): {} entries replayed without provider; revision {}, state hash {}",
        campaign.id, campaign.seed, report.entries, report.final_revision, report.final_hash
    );
    Ok(())
}

fn demo(seed: u64, class: Option<&str>) -> Result<(), BoxError> {
    let mut s = GameSession::new_campaign(SqliteJournal::in_memory()?, seed)?;
    let class = class.unwrap_or("brawler");
    println!("Dungeon404 demo, seed {seed}, class {class}, provider: mock");
    let signed = s.execute_player(dungeon404_domain::PlayerCommand::ChooseClass {
        class: class.to_owned(),
    })?;
    for line in
        dungeon404_application::presentation::describe_all(s.world(), &signed.committed.events)
    {
        println!("  {line}");
    }
    // Floor transitions go through the mock's (labelled) adjustment, the
    // same validate-and-commit path a real model's would take.
    use dungeon404_application::autopilot::{self, Persona, Transition};
    let end = autopilot::run_with(
        &mut s,
        &MockProvider,
        Persona::Loyal,
        &mut |line| println!("  {line}"),
        Transition::Adjust,
    )?;
    use dungeon404_application::presentation::{campaign_summary, finale_sections};
    match (s.world().finale(), finale_sections(s.world())) {
        (Some(finale), Some(sections)) => {
            println!("\n  {}", finale.title);
            for block in sections.iter().flatten() {
                println!();
                for line in block.lines() {
                    println!("  {line}");
                }
            }
        }
        _ => {
            for line in campaign_summary(s.world()) {
                println!("  {line}");
            }
        }
    }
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
        let a = parse("play --seed 7 --new --config c.toml").expect("play");
        assert_eq!((a.seed, a.new), (Some(7), true));
        assert_eq!(a.config, Some(PathBuf::from("c.toml")));
        assert!(parse("--config").is_err());
        assert!(parse("--seed nope").is_err());
        assert!(parse("dance").is_err());
    }

    #[test]
    fn demo_runs_headless() {
        demo(404, None).expect("demo");
        assert!(demo(404, Some("wizard")).is_err());
    }
}
