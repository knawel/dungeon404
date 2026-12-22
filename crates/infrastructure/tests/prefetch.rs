//! Prefetching the floor adjustment when the exit opens: the answer is
//! checked only after the player leaves, against the final report.

use dungeon404_application::autopilot::Persona;
use dungeon404_application::{
    Adjuster, BeatPolicy, GameSession, JournalStore, NarrativeProvider, RequestStatus,
};
use dungeon404_domain::{AdjustmentSource, DomainEvent, PlayerCommand};
use dungeon404_infrastructure::{MockProvider, ScriptedProvider, SqliteJournal};
use dungeon404_narrative::ProviderError;

mod common;
use common::{SEED, at_open_exit};

fn status(s: &GameSession<SqliteJournal>, id: &dungeon404_domain::RequestId) -> RequestStatus {
    s.store()
        .request(s.campaign().id, id)
        .expect("store")
        .expect("request row")
        .status
}

fn entered_by_model(t: &dungeon404_application::FloorTransition) -> bool {
    t.committed.events.iter().any(|e| {
        matches!(
            e,
            DomainEvent::FloorEntered {
                source: AdjustmentSource::Model { .. },
                ..
            }
        )
    })
}

#[test]
fn nothing_is_prefetched_before_the_exit_opens_or_after_leaving() {
    let s =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), SEED).expect("campaign");
    assert_eq!(s.prefetch_purpose(), None);
    let s = common::between_floors(Persona::Loyal);
    assert_eq!(s.prefetch_purpose(), None);
}

#[test]
fn walking_and_leaving_do_not_change_the_decision_hash() {
    let mut s = at_open_exit(Persona::Loyal);
    let before = s.world().floor_report();
    s.execute_player(PlayerCommand::Wait).expect("wait");
    s.execute_player(PlayerCommand::Descend).expect("descend");
    let after = s.world().floor_report();
    assert_ne!(before.hash(), after.hash(), "turns and completion moved");
    assert_eq!(before.decision_hash(), after.decision_hash());
    // Leaving paid achievements out, and the report already said so.
    assert!(!after.achievements.is_empty());
    assert_eq!(before.achievements, after.achievements);
    assert_eq!(before.player.credits, after.player.credits);
    assert_eq!(after.player.credits, s.world().player().credits);
    // The model's context carries none of the volatile readings.
    let view = after.decision_view();
    assert!(view.get("turns").is_none() && view.get("completed").is_none());
    assert!(view["player"].get("hp").is_none());
}

#[test]
fn a_prefetched_adjustment_is_used_after_the_player_leaves() {
    let mut s = at_open_exit(Persona::Loyal);
    let purpose = s.prefetch_purpose().expect("exit open");
    let beat = s.start_beat(purpose, BeatPolicy::default()).expect("beat");
    let response = MockProvider.generate(beat.request().clone());
    let prefetched = beat.request().request_id.clone();

    // The player dawdles before leaving; the answer stays good.
    s.execute_player(PlayerCommand::Wait).expect("wait");
    s.execute_player(PlayerCommand::Descend).expect("descend");
    let unused = ScriptedProvider::new([]);
    let t = s
        .adjust_next_floor_prefetched(&unused, beat, Some(response))
        .expect("transition");

    assert_eq!(
        t.adjuster,
        Adjuster::Model {
            request: prefetched
        }
    );
    assert!(entered_by_model(&t));
    assert!(unused.requests().is_empty(), "no second request was sent");
    assert_eq!(s.world().floor_index(), 1);
}

#[test]
fn a_prefetch_still_in_flight_is_sent_when_the_player_leaves() {
    let mut s = at_open_exit(Persona::Loyal);
    let purpose = s.prefetch_purpose().expect("exit open");
    let beat = s.start_beat(purpose, BeatPolicy::default()).expect("beat");
    let prefetched = beat.request().request_id.clone();
    s.execute_player(PlayerCommand::Descend).expect("descend");
    let t = s
        .adjust_next_floor_prefetched(&MockProvider, beat, None)
        .expect("transition");
    assert_eq!(
        t.adjuster,
        Adjuster::Model {
            request: prefetched
        }
    );
}

#[test]
fn a_prefetch_made_stale_is_asked_again_at_the_final_report() {
    let mut s = at_open_exit(Persona::Loyal);
    let purpose = s.prefetch_purpose().expect("exit open");
    let beat = s.start_beat(purpose, BeatPolicy::default()).expect("beat");
    let response = MockProvider.generate(beat.request().clone());
    let prefetched = beat.request().request_id.clone();

    // Something the adjuster reads changes: the pass is dropped and picked
    // up again, so the floor log counts one more pickup.
    let pass = s.world().floor_content().def.exit_pass.clone();
    let item = s
        .world()
        .inventory()
        .find(|i| i.template == pass)
        .expect("pass carried")
        .id;
    s.execute_player(PlayerCommand::Drop { item })
        .expect("drop");
    assert_eq!(s.prefetch_purpose(), None, "the exit closed");
    s.execute_player(PlayerCommand::PickUp).expect("pick up");
    s.execute_player(PlayerCommand::Descend).expect("descend");

    let t = s
        .adjust_next_floor_prefetched(&MockProvider, beat, Some(response))
        .expect("transition");
    assert_eq!(status(&s, &prefetched), RequestStatus::Stale);
    match &t.adjuster {
        Adjuster::Model { request } => assert_ne!(request, &prefetched),
        other => panic!("expected a fresh model adjustment, got {other:?}"),
    }
    assert!(entered_by_model(&t));
}

#[test]
fn a_failed_prefetch_ends_in_the_fallback() {
    let mut s = at_open_exit(Persona::Whistleblower);
    let purpose = s.prefetch_purpose().expect("exit open");
    let beat = s.start_beat(purpose, BeatPolicy::default()).expect("beat");
    s.execute_player(PlayerCommand::Descend).expect("descend");
    let unused = ScriptedProvider::new([]);
    let t = s
        .adjust_next_floor_prefetched(
            &unused,
            beat,
            Some(Err(ProviderError::Unavailable("network off".into()))),
        )
        .expect("transition");
    match &t.adjuster {
        Adjuster::Fallback {
            reason: Some(r), ..
        } => assert!(r.contains("network off"), "{r}"),
        other => panic!("expected the fallback, got {other:?}"),
    }
    assert!(!entered_by_model(&t));
    assert!(unused.requests().is_empty());
}

#[test]
fn the_intermission_says_what_changed_and_labels_only_model_text() {
    use dungeon404_application::presentation::floor_setup;

    let mut offline = common::between_floors(Persona::Whistleblower);
    offline.enter_floor_with_fallback().expect("fallback");
    let lines = floor_setup(offline.world());
    assert!(
        lines
            .iter()
            .any(|l| l == "Wendeline Prisk is on this floor."),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "Holloway Pike is on this floor."),
        "{lines:?}"
    );
    assert!(
        lines.iter().all(|l| !l.contains("model-written")),
        "{lines:?}"
    );
    // Attitudes are named, never their direction (regard is hidden).
    assert!(lines.iter().all(|l| !l.contains("wary")), "{lines:?}");

    let mut adjusted = common::between_floors(Persona::Whistleblower);
    let t = adjusted.adjust_next_floor(&MockProvider).expect("adjust");
    assert!(entered_by_model(&t));
    let lines = floor_setup(adjusted.world());
    assert!(
        lines.iter().any(|l| l.ends_with("[model-written].")),
        "{lines:?}"
    );
}
