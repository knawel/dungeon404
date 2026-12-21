//! Shared helpers for domain integration tests.
#![allow(dead_code)]

use dungeon404_domain::*;

pub fn batch(world: &World, id: &str, commands: Vec<NarrativeCommand>) -> Command {
    Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse(id).expect("request id"),
        base_revision: world.revision(),
        presentation: String::new(),
        commands,
    })
}

/// A generated campaign with the authored floor in place.
pub fn campaign(seed: u64) -> World {
    World::new_campaign(seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"))
}

/// The authored character with this content key.
pub fn cast(w: &World, key: &str) -> CharacterId {
    w.character_by_key(key)
        .unwrap_or_else(|| panic!("no {key}"))
        .id
}

/// Step toward `target` (onto it, or next to it), attacking adjacent
/// hostiles first. Panics if the player dies or never arrives.
pub fn goto(w: &mut World, target: Pos, adjacent: bool) {
    for _ in 0..600 {
        let me = w.player().position;
        if let Some(dir) = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        }) {
            w.execute(&Command::Player(PlayerCommand::Move { dir }))
                .expect("attack");
            assert!(!w.player().is_defeated(), "player died on the way");
            continue;
        }
        let step = if adjacent {
            w.step_toward_adjacent(target)
        } else {
            w.step_toward(target)
        };
        let Some(dir) = step else { return };
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("step");
        assert!(!w.player().is_defeated(), "player died on the way");
    }
    panic!("never arrived");
}
