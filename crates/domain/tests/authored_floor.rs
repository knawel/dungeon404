//! M2 slice 2: the authored floor is placed at genesis (ADR 0005).

use dungeon404_domain::content;
use dungeon404_domain::map::Affordance;
use dungeon404_domain::*;
use proptest::prelude::*;

mod common;
use common::{campaign, cast};

#[test]
fn genesis_places_the_authored_cast_and_boss() {
    let w = campaign(7);
    let floor = &content::first_floor().def;
    for def in &floor.cast {
        let c = w.character_by_key(&def.key).expect("cast member");
        assert_eq!(c.identity.name, def.identity.name);
        assert_eq!(c.tier, def.tier);
        assert!(c.is_alive() && !c.is_hostile());
        assert_eq!(c.psychology.as_ref(), Some(&def.psychology));
        let room = w.map().location_at(c.position).map(|l| l.affordance);
        assert_eq!(room, Some(def.room), "{}", def.key);
    }
    let boss = w.character_by_key(&floor.boss.key).expect("boss");
    assert!(boss.is_hostile());
    assert_eq!(boss.identity.name, floor.boss.name);
    assert_eq!(
        w.map().location_at(boss.position).map(|l| l.affordance),
        Some(Affordance::Checkpoint)
    );
    // Factions: archetype defaults apply.
    let clerk = w.character(cast(&w, "clerk")).expect("clerk");
    assert_eq!(
        clerk.faction,
        w.faction_by_key("broadcast_office").map(|f| f.id)
    );
    // Nothing is journaled at genesis.
    assert_eq!(w.revision(), WorldRevision::GENESIS);
    assert_eq!(w.committed_request_count(), 0);
}

#[test]
fn genesis_commits_secrets_clues_and_quests() {
    let w = campaign(8);
    let secret = w
        .facts()
        .find(|f| f.key.as_deref() == Some("prisk_quota"))
        .expect("secret");
    assert_eq!(secret.visibility, Visibility::Hidden);
    assert_eq!(secret.subject, Some(cast(&w, "clerk")));
    assert!(!w.player_knows(secret.id));

    let clue = w
        .items()
        .find(|i| i.inscription.as_ref().is_some_and(|t| t.fact == secret.id))
        .expect("clue");
    let ItemLocation::Floor { at } = clue.location else {
        panic!("clue on the floor")
    };
    assert_eq!(
        w.map().location_at(at).map(|l| l.affordance),
        Some(Affordance::Archive)
    );

    let ledger = w.quest_by_key("ledger").expect("main quest");
    assert_eq!(ledger.giver, cast(&w, "clerk"));
    // Authored quests wait for their giver to hand them out in conversation.
    assert_eq!(ledger.status, QuestStatus::Available);
    let keycard = w.quest_by_key("keycard").expect("side quest");
    assert_eq!(keycard.giver, cast(&w, "technician"));
}

#[test]
fn play_starts_immediately() {
    let mut w = campaign(9);
    w.execute(&Command::Player(PlayerCommand::Wait))
        .expect("no preparation gate");
}

#[test]
fn reading_a_clue_reveals_its_secret_once() {
    let mut w = campaign(4);
    let clue = w
        .items()
        .find(|i| i.inscription.is_some())
        .expect("clue")
        .clone();
    let fact = clue.inscription.as_ref().expect("text").fact;
    let ItemLocation::Floor { at } = clue.location else {
        panic!("on floor")
    };
    common::goto(&mut w, at, false);
    w.execute(&Command::Player(PlayerCommand::PickUp))
        .expect("pick up");
    let read = Command::Player(PlayerCommand::Use { item: clue.id });
    let c = w.execute(&read).expect("read");
    assert!(c.events.contains(&DomainEvent::ClueRead { item: clue.id }));
    assert!(
        c.events
            .contains(&DomainEvent::FactRevealedToPlayer { fact })
    );
    assert!(w.player_knows(fact));
    let c = w.execute(&read).expect("read again");
    assert!(
        !c.events
            .contains(&DomainEvent::FactRevealedToPlayer { fact })
    );
}

#[test]
fn layouts_rarely_need_regenerating() {
    // Measured at 7 single retries in 3000 seeds when the floor was authored.
    let discarded: u32 = (0..300)
        .map(|seed| World::discarded_layouts(seed).expect("genesis"))
        .sum();
    assert!(discarded <= 5, "{discarded} layouts discarded in 300 seeds");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Every seed yields the full authored floor, with the exit, every item
    /// and a cell next to every friendly character reachable.
    #[test]
    fn every_seed_builds_a_solvable_authored_floor(seed in any::<u64>()) {
        let w = World::new_campaign(seed).map_err(|e| TestCaseError::fail(e.to_string()))?;
        let floor = &content::first_floor().def;
        prop_assert_eq!(w.quests().count(), floor.quests.len());
        prop_assert!(w.character_by_key(&floor.boss.key).is_some());
        for def in &floor.cast {
            let c = w.character_by_key(&def.key);
            prop_assert!(c.is_some(), "{}", def.key);
            let at = c.map(|c| c.position).unwrap_or(w.player().position);
            prop_assert!(w.step_toward_adjacent(at).is_some() || w.player().position.is_adjacent(at));
        }
        for item in w.items() {
            if let ItemLocation::Floor { at } = item.location {
                prop_assert!(w.step_toward(at).is_some(), "{} unreachable", item.template);
            }
        }
        let same = World::new_campaign(seed).map_err(|e| TestCaseError::fail(e.to_string()))?;
        prop_assert_eq!(w.state_hash().ok(), same.state_hash().ok());
    }
}

/// Step toward `target`, attacking adjacent hostiles first. Returns false if
/// the player dies on the way.
fn walk(w: &mut World, target: Pos) -> bool {
    for _ in 0..600 {
        if w.player().is_defeated() {
            return false;
        }
        let me = w.player().position;
        let dir = Direction::ALL
            .into_iter()
            .find(|d| {
                me.step(*d)
                    .and_then(|p| w.living_character_at(p))
                    .is_some_and(|c| c.is_hostile())
            })
            .or_else(|| w.step_toward(target));
        let Some(dir) = dir else {
            return true;
        };
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("move");
    }
    panic!("never arrived");
}

fn exit_of(w: &World) -> Pos {
    let m = w.map();
    (0..m.height())
        .flat_map(|y| (0..m.width()).map(move |x| Pos::new(x, y)))
        .find(|p| m.tile(*p) == map::Tile::Exit)
        .expect("exit")
}

#[test]
fn the_boss_seals_the_exit_until_it_is_down() {
    let boss_key = &content::first_floor().def.boss.key;
    let mut finished = 0;
    for seed in 0..12 {
        let mut w = campaign(seed);
        let pass = w
            .items()
            .find(|i| i.template == content::first_floor().def.exit_pass)
            .and_then(|i| match i.location {
                ItemLocation::Floor { at } => Some(at),
                _ => None,
            })
            .expect("pass");
        if !walk(&mut w, pass) {
            continue;
        }
        w.execute(&Command::Player(PlayerCommand::PickUp))
            .expect("pick up pass");
        let exit = exit_of(&w);
        if !walk(&mut w, exit) {
            continue;
        }
        let boss = w.character_by_key(boss_key).expect("boss");
        if boss.is_alive() {
            // Slipped past: the pass alone is not enough.
            assert_eq!(w.guarding_boss().map(|b| b.id), Some(boss.id));
            let name = boss.identity.name.clone();
            let refused = w.execute(&Command::Player(PlayerCommand::Descend));
            assert!(
                matches!(&refused, Err(DomainError::ExitLocked(m)) if m.contains(&name)),
                "seed {seed}: {refused:?}"
            );
            continue;
        }
        assert!(w.guarding_boss().is_none());
        let done = w
            .execute(&Command::Player(PlayerCommand::Descend))
            .expect("descend");
        assert!(done.events.contains(&DomainEvent::FloorCompleted));
        finished += 1;
    }
    assert!(finished > 0, "no seed got past the boss");
}
