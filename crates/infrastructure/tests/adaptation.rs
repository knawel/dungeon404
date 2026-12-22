//! M3 gate: floor-1 choices visibly change floor 2, offline.
//!
//! Two autopilot runs on the same seed differ only in how the player
//! treats the clerk: the loyal run keeps her secret, the whistleblower
//! reports her to security. The fallback adjuster reads each floor report
//! and sets floor 2 up differently; both journals replay without any
//! adjuster.

use dungeon404_application::autopilot::{self, AutopilotEnd, Persona, Transition};
use dungeon404_application::{GameSession, JournalStore};
use dungeon404_domain::content::KnobSet;
use dungeon404_domain::{AdjustmentSource, Command, DomainEvent, FloorEntry, WorldRevision};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

const SEED: u64 = 404;

struct Run {
    end: AutopilotEnd,
    entry: FloorEntry,
    /// Dialogue nodes entered on floor 2, in order.
    floor_two_nodes: Vec<String>,
    session: GameSession<SqliteJournal>,
}

fn play(persona: Persona) -> Run {
    let store = SqliteJournal::in_memory().expect("db");
    let mut session = GameSession::new_campaign(store, SEED).expect("campaign");
    let end = autopilot::run_with(
        &mut session,
        &MockProvider,
        persona,
        &mut |_| {},
        Transition::Fallback,
    )
    .expect("autopilot");
    let entries = session
        .store()
        .entries_after(session.campaign().id, WorldRevision::GENESIS)
        .expect("entries");
    let at = entries
        .iter()
        .position(|e| matches!(e.command, Command::EnterFloor(_)))
        .unwrap_or_else(|| panic!("{persona:?} never left floor 1 ({end:?})"));
    let Command::EnterFloor(entry) = entries[at].command.clone() else {
        unreachable!()
    };
    let floor_two_nodes = entries[at..]
        .iter()
        .flat_map(|e| &e.events)
        .filter_map(|e| match e {
            DomainEvent::DialogueNodeEntered { node, .. } => Some(node.clone()),
            _ => None,
        })
        .collect();
    Run {
        end,
        entry,
        floor_two_nodes,
        session,
    }
}

#[test]
fn helping_or_reporting_the_clerk_changes_floor_two() {
    let loyal = play(Persona::Loyal);
    let whistle = play(Persona::Whistleblower);
    for run in [&loyal, &whistle] {
        assert_eq!(run.entry.source, AdjustmentSource::Fallback);
        assert_eq!(run.entry.floor, "showroom");
        run.session
            .verify_journal()
            .expect("replays without an adjuster");
    }
    let knob = |r: &Run, k: &str| r.entry.knobs.explicit(k).map(str::to_owned);

    // Loyal: Prisk's secret kept; she comes back grateful, Pike stays put.
    assert_eq!(knob(&loyal, "clerk_presence").as_deref(), Some("present"));
    assert_eq!(
        knob(&loyal, "clerk_disposition").as_deref(),
        Some("friendly")
    );
    assert_eq!(knob(&loyal, "guard_presence"), None);
    assert!(loyal.floor_two_nodes.iter().any(|n| n == "prisk2_grateful"));
    assert!(
        !loyal
            .floor_two_nodes
            .iter()
            .any(|n| n.starts_with("pike2_"))
    );

    // Whistleblower: Prisk reported, demoted and wary; Pike transferred.
    assert_eq!(knob(&whistle, "clerk_disposition").as_deref(), Some("wary"));
    assert_eq!(knob(&whistle, "guard_presence").as_deref(), Some("present"));
    assert!(
        whistle
            .floor_two_nodes
            .iter()
            .any(|n| n == "prisk2_demoted")
    );
    assert!(whistle.floor_two_nodes.iter().any(|n| n == "pike2_hero"));

    assert_ne!(loyal.entry.knobs, whistle.entry.knobs);
    eprintln!("loyal {:?}, whistleblower {:?}", loyal.end, whistle.end);
}

#[test]
fn the_fallback_is_a_pure_function_of_the_report() {
    let run = play(Persona::Whistleblower);
    // Rebuild the world at the end of floor 1 and ask again.
    let entries = run
        .session
        .store()
        .entries_after(run.session.campaign().id, WorldRevision::GENESIS)
        .expect("entries");
    let at = entries
        .iter()
        .position(|e| matches!(e.command, Command::EnterFloor(_)))
        .expect("transition");
    let mut world = dungeon404_domain::World::new_campaign(SEED).expect("genesis");
    for e in &entries[..at] {
        world.execute(&e.command).expect("replay");
    }
    let (knobs, source) = autopilot::fallback(&world);
    assert_eq!(source, AdjustmentSource::Fallback);
    assert_eq!(knobs, run.entry.knobs);
    let again = world
        .next_floor()
        .expect("floor 2")
        .fallback(&world.floor_report());
    assert_eq!(again.knobs, knobs);
    assert!(
        again.fired.contains(&"prisk_demoted".to_owned()),
        "{:?}",
        again.fired
    );
    assert_ne!(knobs, KnobSet::defaults());
}
