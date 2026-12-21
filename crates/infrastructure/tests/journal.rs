//! Integration tests for the transaction protocol over the real SQLite store.

use std::path::PathBuf;

use dungeon404_application::{
    AppError, BeatPolicy, GameSession, JournalStore, NarrativeOutcome, RequestStatus, StoreError,
};
use dungeon404_domain::{
    CharacterId, Direction, DomainEvent, PlayerCommand, QuestStatus, RequestId,
};
use dungeon404_infrastructure::{MockProvider, ScriptedProvider, SqliteJournal};
use dungeon404_narrative::{NarrativePurpose, ProviderError};

fn mem_session(seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign")
}

fn file_session(path: &std::path::Path, seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::open(path).expect("db"), seed).expect("campaign")
}

/// A dialogue with the authored clerk: the only model beat left until
/// authored dialogue trees replace it.
fn talk_to_clerk(s: &GameSession<SqliteJournal>) -> NarrativePurpose {
    NarrativePurpose::Dialogue {
        speaker: clerk_id(s),
    }
}

/// A scripted proposal in which the clerk says `line`.
fn clerk_says(s: &GameSession<SqliteJournal>, presentation: &str, line: &str) -> String {
    format!(
        r#"{{"schema_version":1,"request_id":"{{request_id}}","base_revision":{{base_revision}},
           "presentation":{},"intents":[{{"type":"dialogue","speaker":"{}","line":{}}}]}}"#,
        serde_json::to_string(presentation).expect("json"),
        clerk_id(s),
        serde_json::to_string(line).expect("json"),
    )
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
fn stale_response_is_discarded() {
    let mut s = mem_session(1);
    let req = s.begin_narrative(talk_to_clerk(&s)).expect("req");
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
    let req = s.begin_narrative(talk_to_clerk(&s)).expect("req");
    let response = dungeon404_application::NarrativeProvider::generate(&MockProvider, req.clone());
    let first = s.complete_narrative(&req, response.clone()).expect("first");
    assert!(matches!(first, NarrativeOutcome::Accepted(_)));
    let hash = s.world().state_hash().expect("hash");
    let second = s.complete_narrative(&req, response).expect("second");
    assert_eq!(second, NarrativeOutcome::Duplicate);
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    assert_eq!(status(&s, &req.request_id), RequestStatus::Accepted);
    // The drone, the boss and the five-strong cast; dialogue adds nobody.
    assert_eq!(s.world().characters().count(), 7);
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
              "presentation":"A ghost speaks.",
              "intents":[{"type":"dialogue","speaker":"c99","line":"boo"}]}"#
                .to_owned(),
        ),
        Err(ProviderError::Refusal("no".into())),
        Err(ProviderError::Authentication),
    ]);
    for _ in 0..5 {
        let out = s
            .run_beat_with(&scripted, talk_to_clerk(&s), BeatPolicy::SINGLE)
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
    assert_eq!(s.world().committed_request_count(), 0);
    // Every attempt is audited.
    assert_eq!(s.store().request_count(s.campaign().id).expect("count"), 5);
}

#[test]
fn outage_keeps_mechanics_and_save_intact() {
    let path = temp_db("outage");
    let mut s = file_session(&path, 3);
    let offline = ScriptedProvider::new([Err(ProviderError::Timeout), Err(ProviderError::Timeout)]);
    let out = s.run_beat(&offline, talk_to_clerk(&s)).expect("beat");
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
fn terminal_control_sequences_are_stripped() {
    let mut s = mem_session(4);
    let scripted = ScriptedProvider::new([Ok(clerk_says(
        &s,
        "\u{1b}]0;owned\u{7}\u{1b}[2JThe lights \u{1b}[5mblink\u{1b}[0m.",
        "Next.",
    ))]);
    let out = s.run_beat(&scripted, talk_to_clerk(&s)).expect("beat");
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
fn rejected_proposal_gets_one_repair_with_reasons() {
    let mut s = mem_session(14);
    let bad = r#"{"schema_version":1,"request_id":"{request_id}","base_revision":{base_revision},
        "presentation":"x","intents":[{"type":"dialogue","speaker":"c99","line":"boo"}]}"#;
    let good = clerk_says(&s, "The lights steady.", "Next.");
    let scripted = ScriptedProvider::new([Ok(bad.to_owned()), Ok(good.clone())]);
    let out = s.run_beat(&scripted, talk_to_clerk(&s)).expect("beat");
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
    let scripted = ScriptedProvider::new([Ok(bad.to_owned()), Ok(bad.to_owned()), Ok(good)]);
    let before = s.world().state_hash().expect("hash");
    let out = s.run_beat(&scripted, talk_to_clerk(&s)).expect("beat");
    assert!(matches!(out, NarrativeOutcome::Rejected(_)), "{out:?}");
    assert_eq!(scripted.remaining(), 1);
    assert_eq!(s.world().state_hash().expect("hash"), before);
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
