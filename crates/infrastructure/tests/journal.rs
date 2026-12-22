//! Integration tests for the transaction protocol over the real SQLite store.

use std::path::PathBuf;

use dungeon404_application::autopilot::Persona;
use dungeon404_application::{Adjuster, NarrativeProvider};
use dungeon404_application::{
    AppError, BeatPolicy, GameSession, JournalStore, NarrativeOutcome, StoreError,
};
use dungeon404_domain::{
    AdjustmentSource, CharacterId, Command, Direction, DomainEvent, PlayerCommand, QuestStatus,
    WorldRevision,
};
use dungeon404_infrastructure::{MockProvider, ScriptedProvider, SqliteJournal};
use dungeon404_narrative::ProviderError;

fn mem_session(seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign")
}

fn file_session(path: &std::path::Path, seed: u64) -> GameSession<SqliteJournal> {
    GameSession::new_campaign(SqliteJournal::open(path).expect("db"), seed).expect("campaign")
}

mod common;
use common::{adjustment, at_open_exit, between_floors};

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
        for _ in 0..105 {
            s.execute_player(PlayerCommand::Wait).ok();
        }
        assert!(s.world().revision().get() > 80);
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
    assert_eq!(snap.revision, s.world().revision(), "the head is stored");
    let kept: Vec<i64> = {
        let c = s.store().connection_for_tests();
        let mut q = c
            .prepare("SELECT revision FROM snapshots ORDER BY revision")
            .expect("query");
        q.query_map([], |r| r.get(0))
            .expect("rows")
            .map(|r| r.expect("row"))
            .collect()
    };
    // Genesis, three checkpoints and the head.
    let head = i64::try_from(snap.revision.get()).expect("small");
    let last = (head - 1) / 20 * 20;
    assert_eq!(kept, [0, last - 40, last - 20, last, head]);
    let checkpoint = s
        .store()
        .latest_checkpoint(s.campaign().id)
        .expect("query")
        .expect("checkpoint");
    assert_eq!(i64::try_from(checkpoint.revision.get()), Ok(last));
    assert_eq!(s.world().state_hash().expect("hash"), expected);
    s.verify_journal()
        .expect("full replay agrees with snapshot path");
}

#[test]
fn invalid_adjustments_never_change_canon() {
    let mut s = between_floors(Persona::Loyal);
    let base = s.world().state_hash().expect("hash");
    let purpose = s.floor_adjustment_purpose().expect("purpose");
    let scripted = ScriptedProvider::new([
        Ok("this is not json".to_owned()),
        Ok(adjustment("x", r#"[{"type":"grant_item","item":"crown"}]"#)),
        Ok(adjustment(
            "x",
            r#"[{"type":"set_knob","knob":"mascot_modifier","value":"radioactive"}]"#,
        )),
        Ok(adjustment(
            "x",
            r#"[{"type":"set_knob","knob":"host_greeting","value":"hi"}]"#,
        )),
        Ok(adjustment(
            "x",
            r#"[{"type":"write_slot","knob":"host_greeting","text":"hi"},{"type":"write_slot","knob":"host_greeting","text":"again"}]"#,
        )),
        Ok(adjustment(&"long ".repeat(200), "[]")),
        Ok(adjustment(
            "x",
            r#"[{"type":"set_knob","knob":"moon_phase","value":"full"}]"#,
        )),
        // A featured offer that is not in the sponsors' list.
        Ok(adjustment(
            "x",
            r#"[{"type":"set_knob","knob":"featured_offer","value":"branded_vest"}]"#,
        )),
        // Every option is allowed, but together they break the budget.
        Ok(adjustment(
            "x",
            r#"[{"type":"set_knob","knob":"loot_table","value":"backstage"},
                {"type":"set_knob","knob":"sponsor_care","value":"first_aid_kit"},
                {"type":"set_knob","knob":"featured_offer","value":"autographed_bat"}]"#,
        )),
        Err(ProviderError::Refusal("no".into())),
        Err(ProviderError::Authentication),
    ]);
    for _ in 0..11 {
        let out = s
            .run_beat_with(&scripted, purpose.clone(), BeatPolicy::SINGLE)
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
    assert!(s.world().is_floor_completed(), "still between floors");
}

#[test]
fn a_model_adjustment_commits_and_replays_without_the_model() {
    let path = temp_db("model-adjustment");
    let mut s = file_session(&path, common::SEED);
    common::finish_floor_one(&mut s, Persona::Loyal);
    let scripted = ScriptedProvider::new([Ok(adjustment(
        "Contestant kept a clerk's secret and walked out with a ledger-shaped halo.",
        r#"[{"type":"set_knob","knob":"mascot_modifier","value":"hyped"},
            {"type":"write_slot","knob":"host_greeting","text":"Darling! The discreet one. Discretion photographs beautifully."}]"#,
    ))]);
    let t = s.adjust_next_floor(&scripted).expect("transition");
    let Adjuster::Model { request } = &t.adjuster else {
        panic!("{:?}", t.adjuster)
    };
    // The context the model saw was the report, with the baseline.
    let sent = scripted.requests();
    assert_eq!(sent.len(), 1);
    // Readings that change while walking to the exit are left out.
    let report = &sent[0].context.0["finished_floor_report"];
    assert!(report.get("turns").is_none() && report.get("completed").is_none());
    assert!(report["habits"].is_object());
    assert!(sent[0].report_hash.is_some());
    let entry = s
        .store()
        .entries_after(s.campaign().id, WorldRevision::GENESIS)
        .expect("entries")
        .into_iter()
        .find_map(|e| match e.command {
            Command::EnterFloor(f) => Some(f),
            _ => None,
        })
        .expect("journaled");
    assert_eq!(
        entry.source,
        AdjustmentSource::Model {
            request: request.clone()
        }
    );
    assert_eq!(entry.knobs.explicit("mascot_modifier"), Some("hyped"));
    // Knobs the model left alone keep the fallback rules' values.
    assert_eq!(entry.knobs.explicit("clerk_disposition"), Some("friendly"));
    assert!(entry.recap.as_deref().is_some_and(|r| r.contains("halo")));
    assert!(s.world().is_request_committed(request));
    let hash = s.world().state_hash().expect("hash");
    drop(s);

    let s = GameSession::open_latest(SqliteJournal::open(&path).expect("db"))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    s.verify_journal().expect("replays without a provider");
    assert_eq!(s.world().floor_index(), 1);
    let host = s
        .world()
        .floor_content()
        .node_line(s.world().knobs(), "gloss_hello")
        .expect("line");
    // The remark, then the authored line.
    assert!(
        host.starts_with(
            "Darling! The discreet one. Discretion photographs beautifully. Welcome to the \
             Sponsor Showroom"
        ),
        "{host}"
    );
}

#[test]
fn an_adjustment_over_the_budget_is_told_why_and_repaired() {
    let mut s = between_floors(Persona::Loyal);
    let intents = |offer: &str| {
        format!(
            r#"[{{"type":"set_knob","knob":"loot_table","value":"backstage"}},
                {{"type":"set_knob","knob":"sponsor_care","value":"first_aid_kit"}},
                {{"type":"set_knob","knob":"featured_offer","value":"{offer}"}}]"#
        )
    };
    let scripted = ScriptedProvider::new([
        Ok(adjustment("Recap.", &intents("prop_breastplate"))),
        Ok(adjustment("Recap.", &intents("field_surgery_kit"))),
    ]);
    let t = s.adjust_next_floor(&scripted).expect("transition");
    assert!(
        matches!(t.adjuster, Adjuster::Model { .. }),
        "{:?}",
        t.adjuster
    );
    let sent = scripted.requests();
    assert!(
        sent[1].repair.iter().any(|n| n.contains("budget")),
        "{:?}",
        sent[1].repair
    );
    // The model was told what counts, so it can add the points up itself.
    let next = &sent[0].context.0["next_floor"];
    let cap = next["reward_budget"]["cap"].as_u64().expect("cap");
    let points: u64 = next["knobs"]
        .as_array()
        .expect("knobs")
        .iter()
        .filter_map(|k| k["reward_points"][k["baseline"].as_str()?].as_u64())
        .sum();
    assert!(points > 0);
    assert!(next["reward_budget"]["fixed"].as_u64().expect("fixed") + points <= cap);
    let w = s.world();
    assert_eq!(
        w.shop_offers().last().map(|o| o.item.as_str()),
        Some("field_surgery_kit")
    );
    s.verify_journal().expect("replays without a provider");
}

#[test]
fn a_rejected_adjustment_is_repaired_once() {
    let mut s = between_floors(Persona::Loyal);
    let scripted = ScriptedProvider::new([
        Ok(adjustment(
            "Recap.",
            r#"[{"type":"set_knob","knob":"mascot_modifier","value":"radioactive"}]"#,
        )),
        Ok(adjustment(
            "Recap.",
            r#"[{"type":"set_knob","knob":"mascot_modifier","value":"armored"}]"#,
        )),
    ]);
    let t = s.adjust_next_floor(&scripted).expect("transition");
    assert!(
        matches!(t.adjuster, Adjuster::Model { .. }),
        "{:?}",
        t.adjuster
    );
    let sent = scripted.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].repair.is_empty());
    assert!(
        sent[1].repair.iter().any(|n| n.contains("mascot_modifier")),
        "{:?}",
        sent[1].repair
    );
    assert_eq!(
        s.world().knobs().explicit("mascot_modifier"),
        Some("armored")
    );
}

#[test]
fn twice_rejected_or_unreachable_ends_in_the_fallback() {
    let bad = adjustment(
        "x",
        r#"[{"type":"set_knob","knob":"mascot_modifier","value":"radioactive"}]"#,
    );
    for script in [
        vec![Ok(bad.clone()), Ok(bad)],
        vec![Err(ProviderError::Timeout), Err(ProviderError::Timeout)],
    ] {
        let mut s = between_floors(Persona::Whistleblower);
        let expected = s.fallback_adjustment().expect("fallback").knobs;
        let scripted = ScriptedProvider::new(script);
        let t = s.adjust_next_floor(&scripted).expect("transition");
        let Adjuster::Fallback {
            reason: Some(why), ..
        } = &t.adjuster
        else {
            panic!("{:?}", t.adjuster)
        };
        assert!(!why.is_empty());
        assert_eq!(scripted.remaining(), 0);
        assert_eq!(s.world().floor_index(), 1);
        assert_eq!(s.world().knobs(), &expected);
        assert_eq!(
            s.world().committed_request_count(),
            0,
            "nothing passes for generated"
        );
        assert!(t.committed.events.iter().any(|e| matches!(
            e,
            DomainEvent::FloorEntered {
                source: AdjustmentSource::Fallback,
                recap: None,
                ..
            }
        )));
        s.verify_journal().expect("replays");
    }
}

#[test]
fn terminal_escapes_never_reach_the_screen() {
    let mut s = between_floors(Persona::Loyal);
    let scripted = ScriptedProvider::new([Ok(adjustment(
        "Recap\u{1b}[2J with a clear-screen.",
        r#"[{"type":"write_slot","knob":"host_greeting","text":"\u001b]0;pwned\u0007Hello\u001b[31m, darling\u202e!"}]"#,
    ))]);
    let t = s.adjust_next_floor(&scripted).expect("transition");
    assert!(
        matches!(t.adjuster, Adjuster::Model { .. }),
        "{:?}",
        t.adjuster
    );
    let slot = s
        .world()
        .knobs()
        .explicit("host_greeting")
        .expect("slot")
        .to_owned();
    assert_eq!(slot, "Hello, darling!");
    let recap = t
        .committed
        .events
        .iter()
        .find_map(|e| match e {
            DomainEvent::FloorEntered { recap, .. } => recap.clone(),
            _ => None,
        })
        .expect("recap");
    assert!(!recap.contains('\u{1b}'), "{recap:?}");
    assert!(recap.contains("clear-screen"));
}

#[test]
fn stale_and_duplicate_responses_change_nothing() {
    // Stale: the report moved on while the model was thinking (the pass
    // was dropped after the request went out).
    let mut s = at_open_exit(Persona::Loyal);
    let purpose = s.floor_adjustment_purpose().expect("purpose");
    let request = s.begin_narrative(purpose).expect("request");
    let pass = s.world().floor_content().def.exit_pass.clone();
    let item = s
        .world()
        .inventory()
        .find(|i| i.template == pass)
        .expect("pass")
        .id;
    s.execute_player(PlayerCommand::Drop { item })
        .expect("drop");
    let hash = s.world().state_hash().expect("hash");
    let response = MockProvider.generate(request.clone());
    let out = s.complete_narrative(&request, response).expect("complete");
    assert_eq!(out, NarrativeOutcome::Stale);
    assert_eq!(s.world().state_hash().expect("hash"), hash);

    // Duplicate: a redelivered response after the commit.
    let mut s = between_floors(Persona::Loyal);
    let purpose = s.floor_adjustment_purpose().expect("purpose");
    let request = s.begin_narrative(purpose).expect("request");
    let response = MockProvider.generate(request.clone());
    let out = s
        .complete_narrative(&request, response.clone())
        .expect("complete");
    assert!(matches!(out, NarrativeOutcome::Accepted(_)), "{out:?}");
    let hash = s.world().state_hash().expect("hash");
    let again = s.complete_narrative(&request, response).expect("again");
    assert_eq!(again, NarrativeOutcome::Duplicate);
    assert_eq!(s.world().state_hash().expect("hash"), hash);
}

#[test]
fn the_mock_adjustment_is_labelled_and_valid() {
    let mut s = between_floors(Persona::Whistleblower);
    let t = s.adjust_next_floor(&MockProvider).expect("transition");
    assert!(
        matches!(t.adjuster, Adjuster::Model { .. }),
        "{:?}",
        t.adjuster
    );
    let w = s.world();
    assert!(
        w.knobs()
            .explicit("host_greeting")
            .is_some_and(|g| g.starts_with("[mock]"))
    );
    let recap = t.committed.events.iter().find_map(|e| match e {
        DomainEvent::FloorEntered { recap, .. } => recap.clone(),
        _ => None,
    });
    assert!(recap.is_some_and(|r| r.starts_with("[mock recap]")));
    // The mock keeps the rules' baseline.
    assert_eq!(w.knobs().explicit("clerk_disposition"), Some("wary"));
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
        autopilot::Transition::Fixed(&mut |w| {
            // These are floor 2's knobs; floor 3 is entered on defaults.
            let knobs = if w.floor_index() == 0 {
                chosen.clone()
            } else {
                KnobSet::defaults()
            };
            (knobs, AdjustmentSource::Fallback)
        }),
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
    if s.world().floor_index() == 1 {
        assert_eq!(s.world().knobs(), &knobs);
    }
    assert!(s.world().quest_by_key("voucher").is_none());
}

#[test]
fn generated_text_cannot_name_an_unlearned_secret() {
    // On floor 1 before the memo is read, Prisk's quota is still secret.
    let mut s = mem_session(6);
    let purpose = s.floor_adjustment_purpose().expect("purpose");
    let request = s.begin_narrative(purpose).expect("request");
    let leak = ScriptedProvider::new([Ok(adjustment("All about prisk_quota.", "[]"))]);
    let response = leak.generate(request.clone());
    let out = s.complete_narrative(&request, response).expect("complete");
    let NarrativeOutcome::Rejected(issues) = out else {
        panic!("{out:?}")
    };
    assert!(
        issues.iter().any(|i| i.contains("hidden secret")),
        "{issues:?}"
    );
    // The context sent with the request left the secret out entirely.
    let report = &request.context.0["finished_floor_report"];
    assert_eq!(report["secrets"], serde_json::json!([]));
}
