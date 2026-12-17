//! Integration tests for the transaction protocol over the real SQLite store.

use std::path::PathBuf;

use dungeon404_application::NarrativeProvider;
use dungeon404_application::{
    AppError, BeatPolicy, GameSession, JournalStore, NarrativeOutcome, RequestStatus, StoreError,
};
use dungeon404_domain::{Direction, DomainError, DomainEvent, PlayerCommand, RequestId};
use dungeon404_infrastructure::{MockProvider, ScriptedProvider, SqliteJournal};
use dungeon404_narrative::{NarrativePurpose, ProviderError};

/// Commit the mock floor package, as every campaign must before play.
fn prepared(mut s: GameSession<SqliteJournal>) -> GameSession<SqliteJournal> {
    let out = s
        .run_beat(&MockProvider, NarrativePurpose::FloorPreparation)
        .expect("beat");
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
    s
}

fn fresh(seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign")
}

fn mem_session(seed: u64) -> GameSession<SqliteJournal> {
    prepared(fresh(seed))
}

fn temp_db(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dungeon404-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join(format!("{name}.sqlite3"));
    let _ = std::fs::remove_file(&path);
    path
}

fn status(s: &GameSession<SqliteJournal>, id: &RequestId) -> RequestStatus {
    s.store()
        .request(s.campaign().id, id)
        .expect("query")
        .expect("row")
        .status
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

/// Walk until adjacent to `target`.
fn approach(s: &mut GameSession<SqliteJournal>, target: dungeon404_domain::Pos) {
    for _ in 0..300 {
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

fn clerk_id(s: &GameSession<SqliteJournal>) -> dungeon404_domain::CharacterId {
    s.world()
        .characters()
        .find(|c| c.archetype.as_str() == "clerk")
        .expect("clerk")
        .id
}

#[test]
fn mock_opening_and_dialogue_commit_and_reload() {
    let path = temp_db("reload");
    let hash_before = {
        let mut s = prepared(
            GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 77)
                .expect("campaign"),
        );
        assert!(s.needs_opening());
        let out = s
            .run_beat(&MockProvider, NarrativePurpose::Opening)
            .expect("beat");
        assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
        let clerk = clerk_id(&s);
        let pos = s.world().character(clerk).expect("clerk").position;
        approach(&mut s, pos);
        for _ in 0..4 {
            let outcome = s
                .execute_player(PlayerCommand::Talk { target: clerk })
                .expect("talk");
            assert_eq!(
                outcome.triggers,
                vec![NarrativePurpose::Dialogue { speaker: clerk }]
            );
            let beat = s
                .run_beat(&MockProvider, outcome.triggers[0].clone())
                .expect("beat");
            assert!(matches!(beat, NarrativeOutcome::Accepted(_)), "{beat:?}");
        }
        // The mock's fourth conversation reveals the clerk's secret.
        let secret = s.world().facts().next().expect("secret").id;
        assert!(s.world().player_knows(secret));
        s.verify_journal().expect("journal replays");
        s.world().state_hash().expect("hash")
    };
    let reopened = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign exists");
    assert_eq!(reopened.world().state_hash().expect("hash"), hash_before);
    assert!(!reopened.needs_opening());
    // Accepted output is stored verbatim for audit.
    let outputs = reopened
        .store()
        .accepted_outputs(reopened.campaign().id)
        .expect("outputs");
    // Floor package, opening, four conversations.
    assert_eq!(outputs.len(), 6);
    assert!(outputs[0].1.contains("prepare_floor"));
}

#[test]
fn snapshots_are_used_and_consistent() {
    let path = temp_db("snapshots");
    let expected = {
        let mut s = prepared(
            GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 5)
                .expect("campaign"),
        );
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
fn stale_response_is_discarded() {
    let mut s = mem_session(1);
    let req = s.begin_narrative(NarrativePurpose::Opening).expect("req");
    // Mechanics continue while the provider is "thinking".
    s.execute_player(PlayerCommand::Wait).expect("wait");
    let before = s.world().state_hash().expect("hash");
    let response = dungeon404_application::NarrativeProvider::generate(&MockProvider, req.clone());
    let out = s.complete_narrative(&req, response).expect("complete");
    assert_eq!(out, NarrativeOutcome::Stale);
    assert_eq!(s.world().state_hash().expect("hash"), before);
    assert_eq!(status(&s, &req.request_id), RequestStatus::Stale);
}

#[test]
fn duplicate_response_is_idempotent() {
    let mut s = mem_session(1);
    let req = s.begin_narrative(NarrativePurpose::Opening).expect("req");
    let response = dungeon404_application::NarrativeProvider::generate(&MockProvider, req.clone());
    let first = s.complete_narrative(&req, response.clone()).expect("first");
    assert!(matches!(first, NarrativeOutcome::Accepted(_)));
    let hash = s.world().state_hash().expect("hash");
    let second = s.complete_narrative(&req, response).expect("second");
    assert_eq!(second, NarrativeOutcome::Duplicate);
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    assert_eq!(status(&s, &req.request_id), RequestStatus::Accepted);
    // The drone and the five-strong cast; the opening adds nobody.
    assert_eq!(s.world().characters().count(), 6);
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
        Ok(
            r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
              "presentation":"A dead drone speaks.",
              "intents":[{"type":"dialogue","speaker":"c99","line":"boo"}]}"#
                .to_owned(),
        ),
        Err(ProviderError::Refusal("no".into())),
        Err(ProviderError::Authentication),
    ]);
    for _ in 0..5 {
        let out = s
            .run_beat_with(&scripted, NarrativePurpose::Opening, BeatPolicy::SINGLE)
            .expect("beat");
        assert!(
            matches!(
                out,
                NarrativeOutcome::Rejected(_) | NarrativeOutcome::Failed(_)
            ),
            "{out:?}"
        );
        assert_eq!(s.world().state_hash().expect("hash"), base);
    }
    assert_eq!(scripted.remaining(), 0);
    assert!(s.needs_opening());
    // Every attempt is audited (plus the floor package).
    assert_eq!(s.store().request_count(s.campaign().id).expect("count"), 6);
}

#[test]
fn outage_keeps_mechanics_and_save_intact() {
    let path = temp_db("outage");
    let mut s = prepared(
        GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 3).expect("campaign"),
    );
    let offline = ScriptedProvider::new([Err(ProviderError::Timeout), Err(ProviderError::Timeout)]);
    let out = s
        .run_beat(&offline, NarrativePurpose::Opening)
        .expect("beat");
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
    assert!(s.needs_opening(), "no fabricated story was committed");
}

#[test]
fn terminal_control_sequences_are_stripped() {
    let mut s = mem_session(4);
    let scripted = ScriptedProvider::new([Ok(r#"{"schema_version":1,
        "request_id":"{request_id}","base_revision":{base_revision},
        "presentation":"\u001b]0;owned\u0007\u001b[2JThe lights \u001b[5mblink\u001b[0m.",
        "intents":[]}"#
        .to_owned())]);
    let out = s
        .run_beat(&scripted, NarrativePurpose::Opening)
        .expect("beat");
    let NarrativeOutcome::Accepted(c) = out else {
        panic!("{out:?}")
    };
    let text = c
        .events
        .iter()
        .find_map(|e| match e {
            DomainEvent::NarrativePresented { text, .. } => Some(text.clone()),
            _ => None,
        })
        .expect("presented");
    assert_eq!(text, "The lights blink.");
}

#[test]
fn concurrent_writer_gets_a_conflict() {
    let path = temp_db("conflict");
    let s1 = prepared(
        GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 9).expect("campaign"),
    );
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
    let mut s = prepared(
        GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 6).expect("campaign"),
    );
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
fn unsupported_purposes_fail_without_mutation() {
    let mut s = mem_session(8);
    let before = s.world().state_hash().expect("hash");
    let out = s
        .run_beat(&MockProvider, NarrativePurpose::NpcIntentBatch)
        .expect("beat");
    assert!(matches!(out, NarrativeOutcome::Failed(_)), "{out:?}");
    assert_eq!(s.world().state_hash().expect("hash"), before);
}

#[test]
fn floor_preparation_gates_play_and_is_idempotent() {
    let mut s = fresh(11);
    assert!(s.needs_floor_preparation());
    assert!(!s.needs_opening());
    assert!(matches!(
        s.execute_player(PlayerCommand::Wait),
        Err(AppError::Rejected(DomainError::FloorNotPrepared))
    ));
    let s = prepared(s);
    assert!(!s.needs_floor_preparation());
    assert!(s.needs_opening());
    // Asking again is refused by the engine and changes nothing.
    let mut s = s;
    let hash = s.world().state_hash().expect("hash");
    let out = s
        .run_beat(&MockProvider, NarrativePurpose::FloorPreparation)
        .expect("beat");
    assert!(
        matches!(&out, NarrativeOutcome::Rejected(i) if i.iter().any(|m| m.contains("already prepared"))),
        "{out:?}"
    );
    assert_eq!(s.world().state_hash().expect("hash"), hash);
}

#[test]
fn floor_package_redelivery_and_staleness() {
    let mut s = fresh(12);
    let first = s
        .begin_narrative(NarrativePurpose::FloorPreparation)
        .expect("begin");
    let second = s
        .begin_narrative(NarrativePurpose::FloorPreparation)
        .expect("begin");
    let response = MockProvider.generate(first.clone());
    let out = s.complete_narrative(&first, response.clone()).expect("ok");
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
    let hash = s.world().state_hash().expect("hash");
    // The same response delivered twice commits once.
    assert_eq!(
        s.complete_narrative(&first, response).expect("ok"),
        NarrativeOutcome::Duplicate
    );
    // A package prepared against the old revision is stale, not applied.
    let late = MockProvider.generate(second.clone());
    assert_eq!(
        s.complete_narrative(&second, late).expect("ok"),
        NarrativeOutcome::Stale
    );
    assert_eq!(status(&s, &second.request_id), RequestStatus::Stale);
    assert_eq!(s.world().state_hash().expect("hash"), hash);
}

#[test]
fn invalid_package_leaves_state_intact_and_can_be_retried() {
    let path = temp_db("bad_package");
    let mut s =
        GameSession::new_campaign(SqliteJournal::open(&path).expect("db"), 13).expect("campaign");
    let base = s.world().state_hash().expect("hash");
    // Well-formed but against the rules: a package without a cast.
    let scripted = ScriptedProvider::new([Ok(r#"{"schema_version":1,
        "request_id":"{request_id}","base_revision":{base_revision},"presentation":"",
        "intents":[{"type":"prepare_floor","theme":"Empty halls"}]}"#
        .to_owned())]);
    let out = s
        .run_beat_with(
            &scripted,
            NarrativePurpose::FloorPreparation,
            BeatPolicy::SINGLE,
        )
        .expect("beat");
    assert!(
        matches!(&out, NarrativeOutcome::Rejected(i) if i.iter().any(|m| m.contains("slots"))),
        "{out:?}"
    );
    assert_eq!(s.world().state_hash().expect("hash"), base);
    assert!(s.needs_floor_preparation());
    // An outage at the gate also commits nothing.
    let offline = ScriptedProvider::new([Err(ProviderError::Timeout), Err(ProviderError::Timeout)]);
    let out = s
        .run_beat(&offline, NarrativePurpose::FloorPreparation)
        .expect("beat");
    assert_eq!(out, NarrativeOutcome::Failed(ProviderError::Timeout));
    drop(s);
    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), base);
    let s = prepared(s);
    let report = s.verify_journal().expect("replays without a provider");
    assert_eq!(report.entries, 1);
}

#[test]
fn rejected_proposal_gets_one_repair_with_reasons() {
    let mut s = mem_session(14);
    let bad = r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
        "presentation":"x","intents":[{"type":"dialogue","speaker":"c99","line":"boo"}]}"#;
    let good = r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
        "presentation":"The lights steady.","intents":[]}"#;
    let scripted = ScriptedProvider::new([Ok(bad.to_owned()), Ok(good.to_owned())]);
    let out = s
        .run_beat(&scripted, NarrativePurpose::Opening)
        .expect("beat");
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
    let requests = scripted.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].repair.is_empty());
    assert!(
        requests[1].repair.iter().any(|r| r.contains("c99")),
        "{:?}",
        requests[1].repair
    );
    assert_eq!(status(&s, &requests[0].request_id), RequestStatus::Rejected);
    assert_eq!(status(&s, &requests[1].request_id), RequestStatus::Accepted);

    // A second rejection is final: one repair only.
    let scripted =
        ScriptedProvider::new([Ok(bad.to_owned()), Ok(bad.to_owned()), Ok(good.to_owned())]);
    let before = s.world().state_hash().expect("hash");
    let out = s
        .run_beat(&scripted, NarrativePurpose::Opening)
        .expect("beat");
    assert!(matches!(out, NarrativeOutcome::Rejected(_)), "{out:?}");
    assert_eq!(scripted.remaining(), 1);
    assert_eq!(s.world().state_hash().expect("hash"), before);
}
