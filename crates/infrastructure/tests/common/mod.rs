//! Shared helpers for infrastructure integration tests.
#![allow(dead_code)]

use dungeon404_application::GameSession;
use dungeon404_application::autopilot::{self, AutopilotEnd, Persona, Transition};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

/// Seed whose floor 1 the autopilot finishes as either persona.
pub const SEED: u64 = 404;

/// Play floor 1 of `session` to the end as `persona`; stop before the
/// transition.
pub fn finish_floor_one(session: &mut GameSession<SqliteJournal>, persona: Persona) {
    let end = autopilot::run_with(
        session,
        &MockProvider,
        persona,
        &mut |_| {},
        Transition::Stop,
    )
    .expect("autopilot");
    assert_eq!(end, AutopilotEnd::BetweenFloors);
    assert!(session.world().is_floor_completed());
}

/// An in-memory campaign at the end of floor 1, between floors.
pub fn between_floors(persona: Persona) -> GameSession<SqliteJournal> {
    let mut s =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), SEED).expect("campaign");
    finish_floor_one(&mut s, persona);
    s
}

/// A floor adjustment body for the Sponsor Showroom, wrapped in the
/// envelope placeholders `ScriptedProvider` fills in.
pub fn adjustment(presentation: &str, intents: &str) -> String {
    format!(
        r#"{{"schema_version":{},"request_id":"{{request_id}}","base_revision":{{base_revision}},"presentation":{},"intents":{intents}}}"#,
        dungeon404_narrative::SCHEMA_VERSION,
        serde_json::to_string(presentation).expect("json"),
    )
}

/// An in-memory campaign at floor 1's open exit: the player stands on it
/// with the pass and the boss down, one `Descend` from leaving. Built by
/// replaying the autopilot's floor-1 commands without its last one.
pub fn at_open_exit(persona: Persona) -> GameSession<SqliteJournal> {
    use dungeon404_application::JournalStore;
    use dungeon404_domain::{Command, PlayerCommand, WorldRevision};
    let done = between_floors(persona);
    let mut commands: Vec<PlayerCommand> = done
        .store()
        .entries_after(done.campaign().id, WorldRevision::GENESIS)
        .expect("entries")
        .into_iter()
        .map(|e| match e.command {
            Command::Player(c) => c,
            other => panic!("floor 1 journaled {other:?}"),
        })
        .collect();
    assert_eq!(commands.pop(), Some(PlayerCommand::Descend));
    let mut s =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), SEED).expect("campaign");
    for c in commands {
        s.execute_player(c).expect("replayed command");
    }
    assert!(s.world().exit_open());
    s
}
