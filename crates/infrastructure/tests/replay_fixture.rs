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

use dungeon404_application::autopilot;
use dungeon404_application::replay::replay;
use dungeon404_application::{CampaignRecord, GameSession, JournalEntry, JournalStore};
use dungeon404_domain::{
    AdjustmentSource, Command, QuestPrimitive, QuestStatus, StateHash, WorldRevision,
};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};
use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Fixture {
    description: String,
    campaign: CampaignRecord,
    entries: Vec<JournalEntry>,
    final_hash: StateHash,
}

fn fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/replay_v4.json")
}

fn record_scenario() -> Fixture {
    let store = SqliteJournal::in_memory().expect("db");
    let mut s = GameSession::new_campaign(store, 414).expect("campaign");
    let end = autopilot::run(&mut s, &MockProvider, &mut |_| {}).expect("autopilot");
    assert_eq!(end, autopilot::AutopilotEnd::CampaignCompleted);
    let campaign = s.campaign().clone();
    let entries = s
        .store()
        .entries_after(campaign.id, WorldRevision::GENESIS)
        .expect("entries");
    Fixture {
        description: "Replay fixture (four authored floors, seeded layouts): on each floor \
                      one conversation with each character, the clue, the quests started and \
                      handed in through dialogue, supplies, combat and the boss; the floor \
                      transitions set up by the fallback rules, with returning characters. Seed 414. \
                      No provider is involved."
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
    assert!(fixture.entries.len() > 10);
    let (world, report) = replay(&fixture.campaign, &fixture.entries).expect("replay");
    assert_eq!(report.final_hash, fixture.final_hash);
    assert_eq!(report.entries, fixture.entries.len());
    // Authored dialogue left its marks: memories, flags and a gift. Her
    // secret kept, the clerk came back to floor 2 (fallback rule
    // `prisk_grateful`), remembering it.
    assert!(
        world
            .known_character_by_key("clerk")
            .is_some_and(|c| c.memories.contains("kept_secret"))
    );
    assert!(world.has_flag("glimmer_sponsored"));
    assert!(world.facts().any(|f| world.player_knows(f.id)));
    // Every floor played; Dani came along to floor 2 and remembers.
    assert!(world.is_campaign_completed());
    assert_eq!(
        world.floor_index() + 1,
        dungeon404_domain::content::FLOOR_COUNT
    );
    assert!(
        world
            .known_character_by_key("competitor")
            .is_some_and(|c| !c.memories.is_empty())
    );
    let transitions = fixture
        .entries
        .iter()
        .filter(|e| matches!(e.command, Command::EnterFloor(_)))
        .count();
    assert_eq!(transitions + 1, dungeon404_domain::content::FLOOR_COUNT);
    assert!(fixture.entries.iter().any(|e| matches!(
        &e.command,
        Command::EnterFloor(f) if f.source == AdjustmentSource::Fallback
    )));
    // A negotiation may fail on its roll; everything else was handed in.
    assert!(world.quests().all(|q| {
        q.status == QuestStatus::Completed
            || (q.status == QuestStatus::Failed
                && matches!(q.primitive, QuestPrimitive::Negotiate { .. }))
    }));
}
