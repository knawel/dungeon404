//! Replay fixture: a recorded journal committed to the repository.
//!
//! `fixture_replays_without_provider` re-executes the recorded commands with
//! no provider at all and must reproduce every event and state hash.
//! `scenario_reproduces_fixture` re-records the same scripted session and
//! must produce an identical journal; it fails if rules, content or RNG
//! change. After an *intentional* change (with a ruleset/content version
//! bump), regenerate with:
//!
//! ```text
//! DUNGEON404_UPDATE_FIXTURES=1 cargo test -p dungeon404-infrastructure --test replay_fixture
//! ```

use std::path::PathBuf;

use dungeon404_application::replay::replay;
use dungeon404_application::{
    CampaignRecord, GameSession, JournalEntry, JournalStore, NarrativeOutcome,
};
use dungeon404_domain::{Direction, PlayerCommand, StateHash, WorldRevision};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};
use dungeon404_narrative::NarrativePurpose;
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Fixture {
    description: String,
    campaign: CampaignRecord,
    entries: Vec<JournalEntry>,
    final_hash: StateHash,
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay_v1.json")
}

fn record_scenario() -> Fixture {
    let store = SqliteJournal::in_memory().expect("db");
    let mut s = GameSession::new_campaign(store, 404).expect("campaign");
    let accepted =
        |o: NarrativeOutcome| assert!(matches!(o, NarrativeOutcome::Accepted(_)), "{o:?}");
    accepted(
        s.run_beat(&MockProvider, NarrativePurpose::Opening)
            .expect("opening"),
    );
    let clerk = s
        .world()
        .characters()
        .find(|c| c.archetype.as_str() == "clerk")
        .expect("clerk")
        .id;
    s.execute_player(PlayerCommand::Move {
        dir: Direction::North,
    })
    .expect("move");
    for _ in 0..4 {
        let out = s
            .execute_player(PlayerCommand::Talk { target: clerk })
            .expect("talk");
        for t in out.triggers {
            accepted(s.run_beat(&MockProvider, t).expect("dialogue"));
        }
    }
    // Head for the archive and let combat happen (RNG-driven).
    for dir in [
        Direction::South,
        Direction::East,
        Direction::East,
        Direction::East,
    ] {
        s.execute_player(PlayerCommand::Move { dir }).expect("move");
    }
    for _ in 0..20 {
        let _ = s.execute_player(PlayerCommand::Move {
            dir: Direction::East,
        });
    }
    for _ in 0..10 {
        let _ = s.execute_player(PlayerCommand::Wait);
    }
    let campaign = s.campaign().clone();
    let entries = s
        .store()
        .entries_after(campaign.id, WorldRevision::GENESIS)
        .expect("entries");
    Fixture {
        description: "M0 replay fixture: mock opening, four conversations, movement and combat \
                      with seed 404. Replayed without any provider."
            .into(),
        campaign,
        final_hash: s.world().state_hash().expect("hash"),
        entries,
    }
}

#[test]
fn scenario_reproduces_fixture() {
    let recorded = record_scenario();
    let path = fixture_path();
    if std::env::var_os("DUNGEON404_UPDATE_FIXTURES").is_some() {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("dir");
        let json = serde_json::to_string_pretty(&recorded).expect("json");
        std::fs::write(&path, json + "\n").expect("write fixture");
    }
    let text = std::fs::read_to_string(&path).expect("fixture exists");
    let fixture: Fixture = serde_json::from_str(&text).expect("fixture parses");
    assert_eq!(
        recorded, fixture,
        "same seed and commands must reproduce the journal"
    );
}

#[test]
fn fixture_replays_without_provider() {
    let text = std::fs::read_to_string(fixture_path()).expect("fixture exists");
    let fixture: Fixture = serde_json::from_str(&text).expect("fixture parses");
    assert!(fixture.entries.len() > 20);
    let (world, report) = replay(&fixture.campaign, &fixture.entries).expect("replay");
    assert_eq!(report.final_hash, fixture.final_hash);
    assert_eq!(report.entries, fixture.entries.len());
    // Generated identity persisted through replay.
    assert!(world.characters().any(|c| c.archetype.as_str() == "clerk"));
    assert!(world.facts().any(|f| world.player_knows(f.id)));
}
