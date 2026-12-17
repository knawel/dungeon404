//! Floor package rules (M1 slice 3).

mod common;

use common::{batch, package_commands, person, prepared_campaign};
use dungeon404_domain::map::Affordance;
use dungeon404_domain::*;

fn rejected(w: &mut World, commands: Vec<NarrativeCommand>) -> DomainError {
    let before = w.clone();
    let cmd = batch(w, "bad", commands);
    let err = w.execute(&cmd).expect_err("package must be rejected");
    assert_eq!(*w, before, "a rejected package changes nothing");
    err
}

#[test]
fn nothing_happens_before_preparation() {
    let mut w = World::new_campaign(1).expect("floor");
    assert!(!w.is_floor_prepared());
    assert_eq!(
        w.execute(&Command::Player(PlayerCommand::Wait)),
        Err(DomainError::FloorNotPrepared)
    );
    let opening = batch(
        &w,
        "open",
        vec![person("@a", "clerk", Tier::Minor, "Early Bird", "lobby")],
    );
    assert_eq!(w.execute(&opening), Err(DomainError::FloorNotPrepared));
}

#[test]
fn a_valid_package_commits_everything_at_once() {
    for seed in 0..40 {
        let w = prepared_campaign(seed);
        assert!(w.is_floor_prepared());
        assert_eq!(w.floor_theme(), Some("Paperwork that files itself"));
        let cast: Vec<_> = w.characters().filter(|c| c.tier != Tier::Generic).collect();
        assert_eq!(cast.len(), 5);
        assert_eq!(cast.iter().filter(|c| c.tier == Tier::Major).count(), 1);
        let vault = w
            .map()
            .location_by_affordance(Affordance::Vault)
            .expect("vault requested");
        assert_eq!(vault.key, "vault");
        // The clue lies in the vault and points at the hidden secret.
        let clue = w.items().find(|i| i.inscription.is_some()).expect("clue");
        let ItemLocation::Floor { at } = clue.location else {
            panic!("clue on floor")
        };
        assert!(vault.contains(at), "seed {seed}");
        let fact = clue.inscription.as_ref().expect("text").fact;
        assert!(!w.player_knows(fact));
        // Nobody stands on an item; the quest is active.
        for c in w.characters() {
            assert_eq!(w.items_at(c.position).count(), 0, "seed {seed}");
        }
        assert_eq!(w.quests().count(), 1);
        assert!(w.execute_clone_ok(PlayerCommand::Wait));
    }
}

trait CloneOk {
    fn execute_clone_ok(&self, c: PlayerCommand) -> bool;
}
impl CloneOk for World {
    fn execute_clone_ok(&self, c: PlayerCommand) -> bool {
        self.clone().execute(&Command::Player(c)).is_ok()
    }
}

#[test]
fn package_rules_are_enforced_atomically() {
    let mut w = World::new_campaign(2).expect("floor");
    let base = package_commands();

    // Two majors.
    let mut two_majors = base.clone();
    two_majors[3] = person("@tech", "technician", Tier::Major, "Rook Malley", "office");
    assert!(matches!(
        rejected(&mut w, two_majors),
        DomainError::InvalidNarrative(m) if m.contains("major")
    ));

    // A slot filled twice, another missing.
    let mut slots = base.clone();
    slots[6] = person("@broker", "guard", Tier::Minor, "Lio Strand", "office");
    assert!(matches!(
        rejected(&mut w, slots),
        DomainError::InvalidNarrative(m) if m.contains("slots")
    ));

    // No quest; no clue.
    let no_quest: Vec<_> = base[..base.len() - 1].to_vec();
    assert!(matches!(
        rejected(&mut w, no_quest),
        DomainError::InvalidNarrative(m) if m.contains("quest")
    ));
    let no_clue: Vec<_> = base
        .iter()
        .filter(|c| !matches!(c, NarrativeCommand::PlaceClue { .. }))
        .cloned()
        .collect();
    assert!(matches!(
        rejected(&mut w, no_clue),
        DomainError::InvalidNarrative(m) if m.contains("clue")
    ));

    // Clue before its secret: the temp reference is unknown yet.
    let mut order = base.clone();
    order.swap(7, 8);
    rejected(&mut w, order);

    // Clue in a room that was never requested.
    let no_vault: Vec<_> = base
        .iter()
        .filter(|c| !matches!(c, NarrativeCommand::RequestAffordance { .. }))
        .cloned()
        .collect();
    rejected(&mut w, no_vault);

    // prepare_floor must lead.
    let mut late = base.clone();
    late.swap(0, 1);
    rejected(&mut w, late);

    // Lobby and checkpoint cannot be requested.
    let mut lobby = base.clone();
    lobby[1] = NarrativeCommand::RequestAffordance {
        affordance: Affordance::Checkpoint,
    };
    rejected(&mut w, lobby);

    assert!(!w.is_floor_prepared());
    let ok = batch(&w, "good", base.clone());
    w.execute(&ok).expect("the valid package still commits");

    // A second package is refused.
    let again = batch(&w, "again", base);
    assert!(matches!(
        w.execute(&again),
        Err(DomainError::InvalidNarrative(m)) if m.contains("already prepared")
    ));
}

#[test]
fn package_only_commands_are_refused_later() {
    let mut w = prepared_campaign(3);
    rejected(
        &mut w,
        vec![person("@m", "clerk", Tier::Major, "Late Major", "lobby")],
    );
    rejected(
        &mut w,
        vec![NarrativeCommand::RequestAffordance {
            affordance: Affordance::Storage,
        }],
    );
    // Minor characters may still be introduced on demand.
    let ok = batch(
        &w,
        "minor",
        vec![person("@m", "clerk", Tier::Minor, "On Demand", "lobby")],
    );
    w.execute(&ok).expect("minor on demand");
}

#[test]
fn reading_a_clue_reveals_its_secret_once() {
    let mut w = prepared_campaign(4);
    let clue = w
        .items()
        .find(|i| i.inscription.is_some())
        .expect("clue")
        .clone();
    let fact = clue.inscription.as_ref().expect("text").fact;
    let ItemLocation::Floor { at } = clue.location else {
        panic!("on floor")
    };
    for _ in 0..400 {
        let me = w.player().position;
        if me == at {
            break;
        }
        let hostile = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        let dir = hostile.or_else(|| w.step_toward(at)).expect("path");
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("legal");
        assert!(!w.player().is_defeated());
    }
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
