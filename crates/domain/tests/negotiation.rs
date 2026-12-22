//! M4 slice 4: negotiation checks in dialogue, negotiate quests and talking
//! a hostile boss down.

use dungeon404_domain::content::KnobSet;
use dungeon404_domain::*;

mod common;
use common::{campaign, cast, finish_floor, holding_the_ledger, say, talk_to};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

fn quest(w: &World, key: &str) -> QuestStatus {
    w.quest_by_key(key).expect("quest").status
}

/// The odds offered for the choice starting with `prefix`.
fn odds(w: &World, prefix: &str) -> CheckOdds {
    w.dialogue_options()
        .into_iter()
        .find(|o| o.text.starts_with(prefix))
        .and_then(|o| o.odds)
        .unwrap_or_else(|| panic!("no check {prefix:?}"))
}

fn rolled(c: &Committed) -> (u8, CheckOutcome) {
    c.events
        .iter()
        .find_map(|e| match e {
            DomainEvent::CheckRolled { roll, outcome, .. } => Some((*roll, *outcome)),
            _ => None,
        })
        .expect("a check was rolled")
}

/// Pike hands out the transfer quest.
fn take_transfer(w: &mut World) {
    talk_to(w, "guard");
    say(w, "You look like a man waiting on paperwork.");
    assert_eq!(quest(w, "transfer"), QuestStatus::Active);
    act(w, PlayerCommand::Leave).ok();
}

#[test]
fn a_negotiate_quest_has_no_item_and_names_the_other_party() {
    let w = campaign(2);
    let q = w.quest_by_key("transfer").expect("transfer");
    assert_eq!(q.giver, cast(&w, "guard"));
    assert_eq!(
        q.primitive,
        QuestPrimitive::Negotiate {
            with: cast(&w, "clerk")
        }
    );
    assert_eq!(q.status, QuestStatus::Available);
}

#[test]
fn the_odds_are_shown_and_the_roll_follows_them() {
    let mut w = campaign(2);
    take_transfer(&mut w);
    talk_to(&mut w, "clerk");
    say(&mut w, "What kind of favour?");
    say(&mut w, "Not today.");
    talk_to(&mut w, "clerk");
    say(&mut w, "About Officer Pike's transfer request");
    // No regard, no leverage: d20 against 14, partial from 10.
    let o = odds(&w, "He's earned it");
    assert_eq!((o.bonus, o.success, o.partial, o.fail), (0, 7, 4, 9));
    assert_eq!(o.success + o.partial + o.fail, 20);

    let xp = w.player().xp;
    let c = say(&mut w, "He's earned it");
    let (roll, outcome) = rolled(&c);
    assert_eq!(o.outcome(roll), outcome);
    match outcome {
        CheckOutcome::Success | CheckOutcome::Partial => {
            assert_eq!(quest(&w, "transfer"), QuestStatus::Completed);
            assert_eq!(w.player().xp, xp + RewardTier::Minor.xp());
        }
        CheckOutcome::Fail => {
            assert_eq!(quest(&w, "transfer"), QuestStatus::Failed);
            assert_eq!(w.player().xp, xp);
        }
    }
}

#[test]
fn leverage_class_and_regard_improve_the_odds() {
    let mut w = campaign(2);
    act(
        &mut w,
        PlayerCommand::ChooseClass {
            class: "grifter".into(),
        },
    )
    .expect("class");
    take_transfer(&mut w);
    // Prisk's secret known, her ledger in hand, regard +1 for agreeing.
    holding_the_ledger(&mut w);
    talk_to(&mut w, "clerk");
    say(&mut w, "About Officer Pike's transfer request");
    let o = odds(&w, "He's earned it");
    assert_eq!(o.bonus, 1 + 5 + 3 + 3);
    assert_eq!((o.success, o.partial, o.fail), (19, 1, 0));
}

#[test]
fn a_check_is_deterministic_and_replays() {
    let play = || {
        let mut w = campaign(9);
        take_transfer(&mut w);
        talk_to(&mut w, "clerk");
        say(&mut w, "What kind of favour?");
        say(&mut w, "Not today.");
        talk_to(&mut w, "clerk");
        say(&mut w, "About Officer Pike's transfer request");
        let c = say(&mut w, "He's earned it");
        (rolled(&c), w.state_hash().expect("hash"))
    };
    assert_eq!(play(), play());
}

#[test]
fn a_hostile_without_a_hostile_entry_will_not_talk() {
    let mut w = campaign(2);
    talk_to(&mut w, "guard");
    say(&mut w, "Nice whistle");
    say(&mut w, "Do it again?");
    let pike = cast(&w, "guard");
    assert!(w.character(pike).expect("pike").is_hostile());
    assert_eq!(
        act(&mut w, PlayerCommand::Talk { target: pike }),
        Err(DomainError::Hostile(pike))
    );
}

/// Walk next to `target`, fighting any other hostile that gets adjacent.
fn approach(w: &mut World, target: CharacterId) -> bool {
    for _ in 0..600 {
        if w.player().is_defeated() {
            return false;
        }
        let me = w.player().position;
        let at = w.character(target).expect("target").position;
        if at.is_adjacent(me) {
            return true;
        }
        let other = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile() && c.id != target)
        });
        let Some(dir) = other.or_else(|| w.step_toward_adjacent(at)) else {
            return false;
        };
        act(w, PlayerCommand::Move { dir }).expect("step");
    }
    false
}

#[test]
fn the_mascot_can_be_talked_down() {
    let mut outcomes = Vec::new();
    for seed in 0..40 {
        let mut w = campaign(seed);
        if !finish_floor(&mut w) {
            continue;
        }
        let floor = w.next_floor().expect("floor 2").key.clone();
        w.execute(&Command::EnterFloor(FloorEntry {
            floor,
            knobs: KnobSet::defaults(),
            source: AdjustmentSource::Defaults,
            recap: None,
        }))
        .expect("enter floor 2");
        let mascot = cast(&w, "mascot");
        if !approach(&mut w, mascot) {
            continue;
        }
        let c = act(&mut w, PlayerCommand::Talk { target: mascot }).expect("talk");
        if w.player().is_defeated() || w.conversation().is_none() {
            continue;
        }
        assert!(c.events.iter().any(|e| matches!(
            e,
            DomainEvent::DialogueNodeEntered { node, .. } if node == "mascot_hello"
        )));
        let o = odds(&w, "The cameras are off");
        let c = say(&mut w, "The cameras are off");
        let (roll, outcome) = rolled(&c);
        assert_eq!(o.outcome(roll), outcome);
        let m = w.character(mascot).expect("mascot");
        match outcome {
            CheckOutcome::Success => {
                assert!(!m.is_hostile(), "seed {seed}: stood down");
                assert!(m.is_alive());
                assert!(m.mechanics.statuses.is_empty());
                assert!(w.guarding_boss().is_none(), "no longer guards the exit");
                assert!(w.has_flag("fizzwick_on_break"));
                let boss = w.floor_report().boss;
                assert!(boss.stood_down && !boss.defeated);
                assert!(w.conversation().is_none());
                // It only says it is on break now.
                act(&mut w, PlayerCommand::Talk { target: mascot }).expect("talk");
                assert!(w.dialogue_options().is_empty());
                assert!(w.conversation().is_none());
            }
            CheckOutcome::Partial => {
                assert!(m.is_hostile());
                assert!(m.mechanics.statuses.contains_key(&StatusKind::Exposed));
            }
            CheckOutcome::Fail => {
                assert!(m.is_hostile());
                assert!(m.mechanics.statuses.contains_key(&StatusKind::Hyped));
                assert!(w.guarding_boss().is_some());
            }
        }
        // Once per campaign.
        if outcome != CheckOutcome::Success {
            act(&mut w, PlayerCommand::Talk { target: mascot }).ok();
            assert!(
                w.dialogue_options()
                    .iter()
                    .all(|o| !o.text.starts_with("The cameras are off"))
            );
        }
        outcomes.push(outcome);
        if outcomes.contains(&CheckOutcome::Success) && outcomes.len() >= 3 {
            break;
        }
    }
    assert!(
        outcomes.contains(&CheckOutcome::Success),
        "no seed talked it down: {outcomes:?}"
    );
    assert!(
        outcomes.iter().any(|o| *o != CheckOutcome::Success),
        "every pitch worked: {outcomes:?}"
    );
}
