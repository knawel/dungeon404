//! Paid smoke test against the real OpenAI API (docs/OPENAI.md).
//!
//! Ignored by default and skipped unless `DUNGEON404_PAID_TESTS=1`. Needs
//! the API key in the configured variable (default `OPENAI_API_KEY`). Uses
//! `config.toml` at the workspace root if present, else the defaults, so the
//! models and reasoning efforts checked are the ones the game would use.
//!
//! ```text
//! set -a; . ./.env; set +a
//! cargo test -p dungeon404-infrastructure --test openai_live -- --ignored --nocapture
//! ```
//!
//! Checks: the configured director and actor models exist for the key; the
//! configured reasoning efforts and the strict schemas are accepted; one
//! floor package and one dialogue validate and commit; the journal replays
//! without the provider. Spending is capped at $0.50 by a local ledger.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dungeon404_application::{Beat, BeatPolicy, GameSession, JournalStore, NarrativeOutcome};
use dungeon404_domain::Tier;
use dungeon404_infrastructure::openai::micros_to_usd;
use dungeon404_infrastructure::{
    ApiKey, BudgetLedger, Caps, Config, NarrativeWorker, OpenAiProvider, OpenAiSettings,
    SqliteJournal,
};
use dungeon404_narrative::NarrativePurpose;

fn drive(
    session: &mut GameSession<SqliteJournal>,
    worker: &mut NarrativeWorker,
    mut beat: Beat,
) -> (NarrativeOutcome, u32) {
    let mut calls = 0;
    loop {
        calls += 1;
        let id = beat.request().request_id.clone();
        worker.submit(beat.request().clone());
        let d = worker
            .recv_timeout(Duration::from_secs(300))
            .expect("provider answered within 5 minutes");
        let raw = d.response.as_ref().map(|r| r.output.clone()).ok();
        let outcome = session
            .advance_beat(&mut beat, d.response)
            .expect("advance");
        let record = session
            .store()
            .request(session.campaign().id, &id)
            .expect("store")
            .expect("record");
        eprintln!(
            "  attempt {calls}: {:?} {}",
            record.status,
            record.detail.unwrap_or_default()
        );
        // Model output of a rejected attempt, to diagnose prompts locally.
        if record.status == dungeon404_application::RequestStatus::Rejected
            && std::env::var_os("DUNGEON404_SHOW_REJECTED").is_some()
            && let Some(raw) = raw
        {
            eprintln!("  output: {raw}");
        }
        if let Some(outcome) = outcome {
            return (outcome, calls);
        }
    }
}

fn report(
    label: &str,
    outcome: &NarrativeOutcome,
    calls: u32,
    started: Instant,
    budget: &BudgetLedger,
) {
    let spend = budget.spend().expect("spend");
    let verdict = match outcome {
        NarrativeOutcome::Accepted(c) => format!("accepted at {}", c.revision),
        other => format!("{other:?}"),
    };
    eprintln!(
        "{label}: {verdict}; {calls} call(s), {:.1}s; spent so far ${:.4}",
        started.elapsed().as_secs_f64(),
        micros_to_usd(spend.session)
    );
}

#[test]
#[ignore = "paid: needs DUNGEON404_PAID_TESTS=1 and an API key; run with --ignored"]
fn live_floor_package_and_dialogue() {
    if std::env::var("DUNGEON404_PAID_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set DUNGEON404_PAID_TESTS=1 to run the paid smoke test");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config.toml");
    let config = Config::load(&root, false).expect("config");
    let var = &config.openai.api_key_env;
    let key = std::env::var(var)
        .ok()
        .and_then(ApiKey::new)
        .unwrap_or_else(|| panic!("{var} is not set"));

    let mut session =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), 404).expect("campaign");
    let budget = Arc::new(
        BudgetLedger::in_memory(session.campaign().id, Caps::from_usd(0.5, 0.5)).expect("ledger"),
    );
    let settings = OpenAiSettings::from_config(&config);
    let provider = Arc::new(
        OpenAiProvider::new(key, settings.clone(), config.pricing(), Arc::clone(&budget))
            .expect("provider"),
    );

    // Model availability (unbilled).
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    for model in [&settings.director.model, &settings.actor.model] {
        rt.block_on(provider.check_model(model))
            .unwrap_or_else(|e| panic!("model {model}: {e}"));
        eprintln!("model {model}: available");
    }
    drop(rt);

    let mut worker = NarrativeWorker::new(provider, config.worker()).expect("worker");
    let policy = BeatPolicy {
        repairs: config.openai.max_repair_attempts,
        ..BeatPolicy::default()
    };

    let started = Instant::now();
    let beat = session
        .start_beat(NarrativePurpose::FloorPreparation, policy)
        .expect("beat");
    let (outcome, calls) = drive(&mut session, &mut worker, beat);
    report(
        &format!(
            "floor package ({}, reasoning {})",
            settings.director.model,
            settings.director.reasoning.as_str()
        ),
        &outcome,
        calls,
        started,
        &budget,
    );
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );

    let world = session.world();
    eprintln!("theme: {}", world.floor_theme().unwrap_or("?"));
    for c in world.characters().filter(|c| c.tier != Tier::Generic) {
        eprintln!(
            "  {} {} ({:?}, {})",
            c.id, c.identity.name, c.tier, c.archetype
        );
    }
    let speaker = world
        .characters()
        .find(|c| c.tier == Tier::Major)
        .expect("a major character")
        .id;

    let started = Instant::now();
    let beat = session
        .start_beat(NarrativePurpose::Dialogue { speaker }, policy)
        .expect("beat");
    let (outcome, calls) = drive(&mut session, &mut worker, beat);
    report(
        &format!(
            "dialogue ({}, reasoning {})",
            settings.actor.model,
            settings.actor.reasoning.as_str()
        ),
        &outcome,
        calls,
        started,
        &budget,
    );
    assert!(
        matches!(outcome, NarrativeOutcome::Accepted(_)),
        "{outcome:?}"
    );
    if let NarrativeOutcome::Accepted(c) = &outcome {
        for line in dungeon404_application::presentation::describe_all(session.world(), &c.events) {
            eprintln!("  > {line}");
        }
    }

    let replay = session
        .verify_journal()
        .expect("journal replays without provider");
    eprintln!(
        "journal: {} entries replayed, hash {}",
        replay.entries, replay.final_hash
    );
    let spend = budget.spend().expect("spend");
    assert_eq!(spend.reserved, 0, "every call settled");
}
