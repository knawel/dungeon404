//! Integration tests for the transaction protocol over the real SQLite store.

use std::path::PathBuf;

use dungeon404_application::{
    AppError, BeatPolicy, GameSession, JournalStore, NarrativeOutcome, StoreError,
};
use dungeon404_domain::{CharacterId, Direction, PlayerCommand, QuestStatus};
use dungeon404_infrastructure::{ScriptedProvider, SqliteJournal};
use dungeon404_narrative::{NarrativePurpose, ProviderError};

fn mem_session(seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign")
}

fn file_session(path: &std::path::Path, seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::open(path).expect("db"), seed).expect("campaign")
}

/// The one narrative purpose, reserved until M3: every request for it
/// fails as unsupported without changing state.
fn adjustment() -> NarrativePurpose {
    NarrativePurpose::FloorAdjustment
}

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dungeon404-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.sqlite3"));
    let _ = std::fs::remove_file(&path);
    path
}

/// Take `n` legal moves (first legal direction each time).
fn wander(s: &mut GameSession<SqliteJournal>, n: usize) {
    for _ in 0..n {
        let moved = Direction::ALL
            .into_iter()
            .any(|dir| s.execute_player(PlayerCommand::Move { dir }).is_ok());
        assert!(moved, "player is boxed in");
    }
}

/// Walk until adjacent to `target`, fighting adjacent hostiles first.
fn approach(s: &mut GameSession<SqliteJournal>, target: dungeon404_domain::Pos) {
    for _ in 0..300 {
        let me = s.world().player().position;
        let hostile = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| s.world().living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        if let Some(dir) = hostile {
            s.execute_player(PlayerCommand::Move { dir })
                .expect("attack");
            assert!(!s.world().player().is_defeated(), "player died");
            continue;
        }
        match s.world().step_toward_adjacent(target) {
            Some(dir) => {
                s.execute_player(PlayerCommand::Move { dir })
                    .expect("path step");
            }
            None => {
                assert!(
                    s.world().player().position.is_adjacent(target),
                    "unreachable"
                );
                return;
            }
        }
    }
    panic!("did not arrive");
}

fn clerk_id(s: &GameSession<SqliteJournal>) -> CharacterId {
    s.world().character_by_key("clerk").expect("clerk").id
}

/// Take the available dialogue choice whose text starts with `prefix`.
fn say(s: &mut GameSession<SqliteJournal>, prefix: &str) {
    let option = s
        .world()
        .dialogue_options()
        .into_iter()
        .find(|o| o.text.starts_with(prefix))
        .unwrap_or_else(|| panic!("no choice {prefix:?}"))
        .option;
    let out = s
        .execute_player(PlayerCommand::Choose { option })
        .expect("choose");
    assert!(out.triggers.is_empty(), "authored dialogue needs no model");
}

#[test]
fn authored_dialogue_commits_and_reloads_mid_conversation() {
    let path = temp_db("reload");
    let hash_before = {
        let mut s = file_session(&path, 77);
        let clerk = clerk_id(&s);
        let pos = s.world().character(clerk).expect("clerk").position;
        approach(&mut s, pos);
        let out = s
            .execute_player(PlayerCommand::Talk { target: clerk })
            .expect("talk");
        assert!(out.triggers.is_empty(), "authored dialogue needs no model");
        say(&mut s, "What kind of favour?");
        say(&mut s, "Fine.");
        assert_eq!(
            s.world().quest_by_key("ledger").map(|q| q.status),
            Some(QuestStatus::Active)
        );
        // Talk again and stop halfway: the save holds the open conversation.
        s.execute_player(PlayerCommand::Talk { target: clerk })
            .expect("talk");
        assert!(s.world().conversation().is_some());
        s.verify_journal().expect("journal replays");
        s.world().state_hash().expect("hash")
    };
    let mut reopened = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign exists");
    assert_eq!(reopened.world().state_hash().expect("hash"), hash_before);
    assert!(
        reopened
            .world()
            .current_node()
            .is_some_and(|n| n.line.starts_with("Any luck with my ledger?"))
    );
    say(&mut reopened, "Still looking.");
    assert!(reopened.world().conversation().is_none());
    // No model output was needed or stored.
    let outputs = reopened
        .store()
        .accepted_outputs(reopened.campaign().id)
        .expect("outputs");
    assert!(outputs.is_empty());
}

#[test]
fn snapshots_are_used_and_consistent() {
    let path = temp_db("snapshots");
    let expected = {
        let mut s = file_session(&path, 5);
        for _ in 0..45 {
            s.execute_player(PlayerCommand::Wait).ok();
        }
        assert!(s.world().revision().get() >= 40);
        s.world().state_hash().expect("hash")
    };
    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    let snap = s
        .store()
        .latest_snapshot(s.campaign().id)
        .expect("query")
        .expect("snapshot");
    assert!(snap.revision.get() >= 20);
    assert_eq!(s.world().state_hash().expect("hash"), expected);
    s.verify_journal()
        .expect("full replay agrees with snapshot path");
}

#[test]
fn invalid_outputs_never_change_canon() {
    let mut s = mem_session(2);
    let base = s.world().state_hash().expect("hash");
    let scripted = ScriptedProvider::new([
        Ok("this is not json".to_owned()),
        Ok(
            r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
              "presentation":"x","intents":[{"type":"grant_item","item":"crown"}]}"#
                .to_owned(),
        ),
        // Well-formed, but no purpose is supported until M3.
        Ok(
            r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
              "presentation":"A ghost speaks.","intents":[]}"#
                .to_owned(),
        ),
        Err(ProviderError::Refusal("no".into())),
        Err(ProviderError::Authentication),
    ]);
    for _ in 0..5 {
        let out = s
            .run_beat_with(&scripted, adjustment(), BeatPolicy::SINGLE)
            .expect("beat");
        assert!(
            matches!(
                out,
                NarrativeOutcome::Rejected(_)
                    | NarrativeOutcome::Failed(_)
                    | NarrativeOutcome::Unsupported(_)
            ),
            "{out:?}"
        );
        assert_eq!(s.world().state_hash().expect("hash"), base);
    }
    assert_eq!(scripted.remaining(), 0);
    assert_eq!(s.world().committed_request_count(), 0);
    // Every attempt is audited.
    assert_eq!(s.store().request_count(s.campaign().id).expect("count"), 5);
}

#[test]
fn outage_keeps_mechanics_and_save_intact() {
    let path = temp_db("outage");
    let mut s = file_session(&path, 3);
    let offline = ScriptedProvider::new([Err(ProviderError::Timeout), Err(ProviderError::Timeout)]);
    let out = s.run_beat(&offline, adjustment()).expect("beat");
    assert_eq!(out, NarrativeOutcome::Failed(ProviderError::Timeout));
    assert_eq!(
        offline.remaining(),
        0,
        "one bounded retry for transient errors"
    );
    // Ordinary mechanics still work without the provider.
    wander(&mut s, 2);
    let hash = s.world().state_hash().expect("hash");
    drop(s);
    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    assert_eq!(
        s.world().committed_request_count(),
        0,
        "no fabricated story was committed"
    );
}

#[test]
fn concurrent_writer_gets_a_conflict() {
    let path = temp_db("conflict");
    let s1 = file_session(&path, 9);
    let id = s1.campaign().id;
    drop(s1);
    let mut a = GameSession::open(SqliteJournal::open(&path).expect("db"), id).expect("a");
    let mut b = GameSession::open(SqliteJournal::open(&path).expect("db"), id).expect("b");
    a.execute_player(PlayerCommand::Wait).expect("a commits");
    let before = b.world().state_hash().expect("hash");
    let err = b
        .execute_player(PlayerCommand::Wait)
        .expect_err("b is stale");
    assert!(
        matches!(err, AppError::Store(StoreError::Conflict { .. })),
        "{err}"
    );
    assert_eq!(b.world().state_hash().expect("hash"), before);
}

#[test]
fn tampered_journal_is_detected() {
    let path = temp_db("tamper");
    let mut s = file_session(&path, 6);
    wander(&mut s, 3);
    drop(s);
    let db = SqliteJournal::open(&path).expect("db");
    db.connection_for_tests()
        .execute(
            "UPDATE events SET payload = replace(payload, '\"to\":{\"x\":', '\"to\":{\"x\":1')
             WHERE type = 'player_moved'",
            [],
        )
        .expect("tamper");
    let err = GameSession::open_latest(db).err().expect("must fail");
    assert!(matches!(err, AppError::Replay(_)), "{err}");
}

#[test]
fn newer_database_schema_is_refused() {
    let path = temp_db("future");
    {
        let db = SqliteJournal::open(&path).expect("db");
        db.connection_for_tests()
            .pragma_update(None, "user_version", 99)
            .expect("bump");
    }
    assert!(matches!(
        SqliteJournal::open(&path),
        Err(StoreError::Corrupt(_))
    ));
}

#[test]
fn authored_campaign_replays_without_a_provider() {
    let path = temp_db("authored");
    let mut s = file_session(&path, 13);
    wander(&mut s, 3);
    let hash = s.world().state_hash().expect("hash");
    drop(s);
    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    let report = s.verify_journal().expect("replays without a provider");
    assert_eq!(report.entries, 3);
    assert!(s.world().character_by_key("clerk").is_some());
}

#[test]
fn a_floor_built_from_adjusted_knobs_replays_and_reloads() {
    use dungeon404_application::autopilot;
    use dungeon404_domain::content::KnobSet;
    use dungeon404_domain::{AdjustmentSource, Command};
    use dungeon404_infrastructure::MockProvider;

    let path = temp_db("floors");
    let mut s = file_session(&path, 404);
    let mut knobs = KnobSet::defaults();
    knobs.set("unboxer_quest", "withheld").set(
        "host_greeting",
        "Back again? The odds just got interesting.",
    );
    let chosen = knobs.clone();
    let end = autopilot::run_with(
        &mut s,
        &MockProvider,
        autopilot::Persona::Loyal,
        &mut |_| {},
        &mut |_| (chosen.clone(), AdjustmentSource::Fallback),
    )
    .expect("autopilot");
    assert_ne!(s.world().floor_index(), 0, "floor 2 was entered ({end:?})");
    let hash = s.world().state_hash().expect("hash");
    let id = s.campaign().id;
    let entry = s
        .store()
        .entries_after(id, dungeon404_domain::WorldRevision::GENESIS)
        .expect("entries")
        .into_iter()
        .find_map(|e| match e.command {
            Command::EnterFloor(f) => Some(f),
            _ => None,
        })
        .expect("the transition is journaled");
    assert_eq!(entry.knobs, knobs);
    assert_eq!(entry.source, AdjustmentSource::Fallback);
    drop(s);

    // Reloaded and replayed from genesis: no adjuster, same floor.
    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    s.verify_journal().expect("replays without an adjuster");
    assert_eq!(s.world().knobs(), &knobs);
    assert!(s.world().quest_by_key("voucher").is_none());
}
