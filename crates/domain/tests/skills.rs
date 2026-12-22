//! M4 slice 3: class and enemy skills, timed statuses.

use dungeon404_domain::*;
use proptest::prelude::*;

mod common;
use common::{campaign, cast};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

fn classed(seed: u64, class: &str) -> World {
    let mut w = campaign(seed);
    act(
        &mut w,
        PlayerCommand::ChooseClass {
            class: class.to_owned(),
        },
    )
    .expect("class");
    w
}

/// The world with `status` set on the player for `turns` (as a saved
/// game would hold it), for states that are slow to reach by play.
fn with_player_status(w: &World, status: StatusKind, turns: u8) -> World {
    let mut v = serde_json::to_value(w).expect("serialise");
    v["player"]["statuses"] = serde_json::json!({ status.label(): turns });
    serde_json::from_value(v).expect("deserialise")
}

/// Walk next to the floor boss, fighting anything else on the way.
/// Returns the boss's ID once adjacent.
fn next_to_boss(w: &mut World) -> CharacterId {
    let boss_key = w.floor_content().def.boss.key.clone();
    let boss = cast(w, &boss_key);
    for _ in 0..600 {
        let me = w.player().position;
        let at = w.character(boss).expect("boss").position;
        if at.is_adjacent(me) {
            return boss;
        }
        let other = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile() && c.id != boss)
        });
        let dir = other
            .or_else(|| w.step_toward_adjacent(at))
            .expect("a way to the boss");
        act(w, PlayerCommand::Move { dir }).expect("step");
        assert!(!w.player().is_defeated(), "died on the way");
    }
    panic!("never reached the boss");
}

#[test]
fn a_self_skill_sets_statuses_that_tick_and_expire() {
    let mut w = classed(2, "fixer");
    let base = w.player_stats();
    let c = act(&mut w, PlayerCommand::UseSkill { target: None }).expect("overclock");
    assert!(matches!(c.events[0], DomainEvent::SkillUsed { .. }));
    let s = w.player_stats();
    assert_eq!(s.attack_bonus, base.attack_bonus + 2, "hyped");
    assert_eq!(s.armor, base.armor + 2, "shielded");
    // One turn has already ticked at the end of the skill's turn.
    assert_eq!(w.player().statuses.get(&StatusKind::Hyped), Some(&3));
    assert_eq!(w.skill_cooldown(), 5);
    assert_eq!(
        act(&mut w, PlayerCommand::UseSkill { target: None }),
        Err(DomainError::SkillCoolingDown(5))
    );

    let mut expired = Vec::new();
    for _ in 0..3 {
        let c = act(&mut w, PlayerCommand::Wait).expect("wait");
        expired.extend(c.events.into_iter().filter_map(|e| match e {
            DomainEvent::StatusExpired { status, .. } => Some(status),
            _ => None,
        }));
    }
    assert_eq!(expired, vec![StatusKind::Shielded, StatusKind::Hyped]);
    assert!(w.player().statuses.is_empty());
    assert_eq!(w.player_stats(), base);
    for _ in 0..2 {
        act(&mut w, PlayerCommand::Wait).expect("wait");
    }
    assert_eq!(w.skill_cooldown(), 0);
    act(&mut w, PlayerCommand::UseSkill { target: None }).expect("ready again");
}

#[test]
fn a_heal_never_overfills() {
    let mut w = classed(2, "medic");
    let c = act(&mut w, PlayerCommand::UseSkill { target: None }).expect("patch up");
    assert!(c.events.contains(&DomainEvent::Healed {
        party: Party::Player,
        amount: 0
    }));
    assert_eq!(w.player().hp, w.player().max_hp);
}

#[test]
fn skills_check_their_target() {
    let mut w = campaign(2);
    assert_eq!(
        act(&mut w, PlayerCommand::UseSkill { target: None }),
        Err(DomainError::NoSkill),
        "classless"
    );
    let mut w = classed(2, "grifter");
    assert_eq!(
        act(&mut w, PlayerCommand::UseSkill { target: None }),
        Err(DomainError::NeedsTarget)
    );
    let clerk = cast(&w, "clerk");
    assert_eq!(
        act(
            &mut w,
            PlayerCommand::UseSkill {
                target: Some(clerk)
            }
        ),
        Err(DomainError::NotHostile(clerk))
    );
    let boss = cast(&w, "supervisor");
    assert_eq!(
        act(&mut w, PlayerCommand::UseSkill { target: Some(boss) }),
        Err(DomainError::NotAdjacent(boss))
    );
    let mut w = classed(2, "fixer");
    assert_eq!(
        act(&mut w, PlayerCommand::UseSkill { target: Some(boss) }),
        Err(DomainError::NoTargetNeeded)
    );
}

#[test]
fn a_foe_skill_hits_and_leaves_statuses() {
    let mut w = classed(2, "grifter");
    let boss = next_to_boss(&mut w);
    let hp = w.character(boss).expect("boss").mechanics.hp;
    let c = act(&mut w, PlayerCommand::UseSkill { target: Some(boss) }).expect("cheap shot");
    let dealt: u16 = c
        .events
        .iter()
        .filter_map(|e| match e {
            DomainEvent::SkillDamage {
                target: Party::Character(id),
                damage,
                ..
            } if *id == boss => Some(*damage),
            DomainEvent::StatusTicked {
                party: Party::Character(id),
                damage,
                ..
            } if *id == boss => Some(*damage),
            _ => None,
        })
        .sum();
    assert!(dealt >= 2, "the hit and one bleed: {dealt}");
    let b = w.character(boss).expect("boss");
    assert_eq!(b.mechanics.hp, hp.saturating_sub(dealt));
    if b.is_alive() {
        assert_eq!(b.mechanics.statuses.get(&StatusKind::Bleeding), Some(&1));
        assert_eq!(b.mechanics.statuses.get(&StatusKind::Exposed), Some(&2));
    }
}

#[test]
fn a_stunned_contestant_can_only_wait() {
    let w = classed(2, "brawler");
    let mut w = with_player_status(&w, StatusKind::Stunned, 1);
    let rev = w.revision();
    assert_eq!(
        act(
            &mut w,
            PlayerCommand::Move {
                dir: Direction::East
            }
        ),
        Err(DomainError::Stunned)
    );
    assert_eq!(w.revision(), rev);
    let c = act(&mut w, PlayerCommand::Wait).expect("wait");
    assert!(c.events.contains(&DomainEvent::StatusExpired {
        party: Party::Player,
        status: StatusKind::Stunned
    }));
    assert!(w.player().statuses.is_empty());
}

#[test]
fn bleeding_hurts_and_exposed_lowers_armor() {
    let w = classed(2, "brawler");
    let base = w.player_stats();
    let w2 = with_player_status(&w, StatusKind::Exposed, 2);
    assert_eq!(w2.player_stats().armor, base.armor.saturating_sub(2));
    let mut w3 = with_player_status(&w, StatusKind::Bleeding, 2);
    let hp = w3.player().hp;
    act(&mut w3, PlayerCommand::Wait).expect("wait");
    assert_eq!(w3.player().hp, hp - 1);
}

#[test]
fn bosses_use_their_skill_when_adjacent() {
    let mut w = classed(2, "brawler");
    let boss = next_to_boss(&mut w);
    // Within one cooldown of standing next to it, the supervisor has filed
    // a write-up (perhaps already on the step that brought the player in).
    for _ in 0..6 {
        if w.player().is_defeated()
            || w.character(boss)
                .is_some_and(|b| b.mechanics.skill_ready > Turn::default())
        {
            break;
        }
        act(&mut w, PlayerCommand::Wait).expect("wait");
    }
    let b = w.character(boss).expect("boss");
    assert!(
        b.mechanics.skill_ready > Turn::default(),
        "the write-up was used"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Any sequence of waits, moves and skill uses keeps statuses in range,
    /// HP within bounds, and replays to the same state.
    #[test]
    fn statuses_expire_and_replay(
        seed in 0u64..50,
        class in prop::sample::select(vec!["brawler", "fixer", "grifter", "medic"]),
        moves in prop::collection::vec(0u8..6, 1..60),
    ) {
        let mut w = classed(seed, class);
        let mut journal = Vec::new();
        for m in moves {
            if w.player().is_defeated() {
                break;
            }
            let me = w.player().position;
            let foe = w
                .characters()
                .find(|c| c.is_alive() && c.is_hostile() && c.position.is_adjacent(me))
                .map(|c| c.id);
            let command = match m {
                0..=3 => PlayerCommand::Move { dir: Direction::ALL[usize::from(m)] },
                4 => PlayerCommand::Wait,
                _ => PlayerCommand::UseSkill { target: foe },
            };
            if act(&mut w, command.clone()).is_ok() {
                journal.push(command);
            }
            let p = w.player();
            prop_assert!(p.hp <= p.max_hp);
            prop_assert!(p.statuses.values().all(|t| (1..=5).contains(t)));
            for c in w.characters() {
                prop_assert!(c.mechanics.hp <= c.mechanics.max_hp);
                prop_assert!(c.mechanics.statuses.values().all(|t| (1..=5).contains(t)));
            }
        }
        let mut again = classed(seed, class);
        for c in journal {
            act(&mut again, c).expect("replayed");
        }
        prop_assert_eq!(again.state_hash().expect("hash"), w.state_hash().expect("hash"));
    }
}
