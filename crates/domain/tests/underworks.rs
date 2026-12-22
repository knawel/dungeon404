//! Floor 3: the investigate quest, the three ways to place the notice, the
//! boss's non-combat way out, and earlier choices paying off.

use dungeon404_domain::*;

mod common;
use common::{fetch, finish_floor, kept_prisks_secret, line, say, talk_to};

/// `w` (at the end of floor 1) taken to the start of floor 3 by the fallback
/// rules, unhurt and well equipped: these tests are about the story.
fn underworks(mut w: World) -> World {
    for _ in 0..2 {
        if !w.is_floor_completed() {
            let mut v = serde_json::to_value(&w).expect("json");
            v["player"]["max_hp"] = 500.into();
            v["player"]["hp"] = 500.into();
            w = serde_json::from_value(v).expect("world");
            assert!(finish_floor(&mut w));
        }
        let next = w.next_floor().expect("a next floor");
        let knobs = next.fallback(&w.floor_report()).knobs;
        w.execute(&Command::EnterFloor(FloorEntry {
            floor: next.key.clone(),
            knobs,
            source: AdjustmentSource::Fallback,
            recap: None,
        }))
        .expect("enter");
    }
    assert_eq!(w.floor_content().key, "underworks");
    let mut v = serde_json::to_value(&w).expect("json");
    v["player"]["max_hp"] = 500.into();
    v["player"]["hp"] = 500.into();
    serde_json::from_value(v).expect("world")
}

fn status(w: &World, key: &str) -> QuestStatus {
    w.quest_by_key(key).expect("quest").status
}

fn read_clue(w: &mut World, secret: &str) {
    let id = w
        .items()
        .find(|i| {
            i.inscription.as_ref().is_some_and(|n| {
                w.facts()
                    .any(|f| f.id == n.fact && f.key.as_deref() == Some(secret))
            })
        })
        .expect("clue")
        .id;
    let at = move |w: &World| match w.item(id)?.location {
        ItemLocation::Floor { at } => Some(at),
        _ => None,
    };
    assert!(common::fight_to(w, at, false));
    w.execute(&Command::Player(PlayerCommand::PickUp))
        .expect("pick up");
    w.execute(&Command::Player(PlayerCommand::Use { item: id }))
        .expect("read");
}

fn take_valve_quest(w: &mut World) {
    talk_to(w, "technician");
    say(w, "Just looking for the exit.");
    say(w, "Something else on your mind?");
    say(w, "I'll look into it.");
    assert_eq!(status(w, "valve"), QuestStatus::Active);
    w.execute(&Command::Player(PlayerCommand::Leave)).ok();
}

#[test]
fn an_investigation_ends_when_the_giver_is_told() {
    let mut w = underworks(kept_prisks_secret());
    let fact = w
        .facts()
        .find(|f| f.key.as_deref() == Some("steward_knew"))
        .expect("secret")
        .id;
    assert_eq!(
        w.quest_by_key("valve").expect("quest").primitive,
        QuestPrimitive::Investigate { fact }
    );
    take_valve_quest(&mut w);

    // Nothing to tell yet.
    talk_to(&mut w, "technician");
    assert!(
        w.dialogue_options()
            .iter()
            .all(|o| !o.text.starts_with("Ines."))
    );
    w.execute(&Command::Player(PlayerCommand::Leave)).ok();

    read_clue(&mut w, "steward_knew");
    assert_eq!(
        status(&w, "valve"),
        QuestStatus::Active,
        "knowing is not telling"
    );
    talk_to(&mut w, "technician");
    let xp = w.player().xp;
    say(&mut w, "Ines. She kept something");
    assert_eq!(status(&w, "valve"), QuestStatus::Completed);
    assert_eq!(w.player().xp, xp + RewardTier::Standard.xp());
    assert!(w.has_flag("oskar_knows"));
}

#[test]
fn an_investigation_can_be_covered_up() {
    let mut w = underworks(kept_prisks_secret());
    take_valve_quest(&mut w);
    read_clue(&mut w, "steward_knew");
    talk_to(&mut w, "technician");
    let xp = w.player().xp;
    say(&mut w, "Nobody. The paper's gone.");
    assert_eq!(status(&w, "valve"), QuestStatus::Failed);
    assert_eq!(w.player().xp, xp);
    assert!(w.has_flag("covered_for_ines"));
}

#[test]
fn the_notice_goes_to_exactly_one_of_three() {
    let base = {
        let mut w = underworks(kept_prisks_secret());
        talk_to(&mut w, "postmaster");
        say(&mut w, "I could go and get it.");
        w.execute(&Command::Player(PlayerCommand::Leave)).ok();
        fetch(&mut w, "pneumatic_capsule");
        w
    };
    let flags = [
        "notice_certified",
        "notice_to_collective",
        "notice_to_broadcast",
    ];
    for (who, reply, flag, quest) in [
        (
            "postmaster",
            "Special delivery.",
            flags[0],
            QuestStatus::Completed,
        ),
        (
            "steward",
            "Take it. Win the thing.",
            flags[1],
            QuestStatus::Failed,
        ),
        (
            "inspector",
            "Everyone should see it. Deal.",
            flags[2],
            QuestStatus::Failed,
        ),
    ] {
        let mut w = base.clone();
        talk_to(&mut w, who);
        say(&mut w, reply);
        assert_eq!(status(&w, "capsule"), quest, "{who}");
        let set: Vec<_> = flags.into_iter().filter(|f| w.has_flag(f)).collect();
        assert_eq!(set, [flag]);
        assert!(!w.inventory().any(|i| i.template == "pneumatic_capsule"));
        w.execute(&Command::Player(PlayerCommand::Leave)).ok();
        // The main quest never blocks the way out.
        assert!(finish_floor(&mut w), "{who}");
        assert!(w.has_achievement(match flag {
            "notice_certified" => "return_to_sender",
            "notice_to_collective" => "collective_bargaining",
            _ => "exclusive_rights",
        }));
    }
}

#[test]
fn the_regulator_can_be_sent_home() {
    let base = underworks(kept_prisks_secret());
    // The roll follows the campaign's talk stream, so try a few turns.
    let mut stood_down = 0;
    for waits in 0..12 {
        let mut v = serde_json::to_value(&base).expect("json");
        for f in ["inspection_signed", "oskar_knows"] {
            v["flags"].as_array_mut().expect("flags").push(f.into());
        }
        let flags = v["flags"].as_array_mut().expect("flags");
        flags.sort_by_key(ToString::to_string);
        let mut w: World = serde_json::from_value(v).expect("world");
        // Shift the stream with throwaway rolls on the inspector's check.
        w = shift_talk(w, waits);
        let boss = w.guarding_boss().expect("boss").id;
        let at = move |w: &World| w.character(boss).map(|c| c.position);
        while !w
            .player()
            .position
            .is_adjacent(at(&w).expect("boss position"))
        {
            let step = w.step_toward_adjacent(at(&w).expect("boss"));
            let dir = step.expect("reachable");
            w.execute(&Command::Player(PlayerCommand::Move { dir }))
                .expect("step");
        }
        w.execute(&Command::Player(PlayerCommand::Talk { target: boss }))
            .expect("talk");
        let odds = w
            .dialogue_options()
            .into_iter()
            .find_map(|o| o.odds)
            .expect("odds shown");
        assert_eq!(odds.bonus, 5 + 3);
        say(&mut w, "Your shift is over.");
        if w.has_flag("regulator_vented") {
            stood_down += 1;
            assert!(w.guarding_boss().is_none(), "the way out is open");
            assert!(w.character(boss).expect("boss").is_alive());
        }
    }
    assert!((1..12).contains(&stood_down), "{stood_down} of 12");
}

fn shift_talk(w: World, n: usize) -> World {
    let mut v = serde_json::to_value(&w).expect("json");
    // A different campaign's talk stream, same world.
    let other = serde_json::to_value(common::campaign(900 + n as u64)).expect("json");
    v["rng_talk"] = other["rng_talk"].clone();
    serde_json::from_value(v).expect("world")
}

/// Choices from floor 1 reach floor 3 even when floor 2 had no part in them.
#[test]
fn floor_one_choices_change_floor_three() {
    let w = underworks(kept_prisks_secret());
    assert!(w.character_by_key("clerk").is_some(), "Prisk was seconded");
    let mut w = w;
    talk_to(&mut w, "clerk");
    assert!(
        line(&w).starts_with("My discreet contestant!"),
        "{}",
        line(&w)
    );

    let reported = underworks(common::reported_prisk());
    assert!(reported.character_by_key("clerk").is_none());

    // Oskar's keycard, two floors ago.
    let helped = common::finished_floor_one(25, |w| {
        let mut v = serde_json::to_value(&*w).expect("json");
        for q in v["quests"].as_object_mut().expect("quests").values_mut() {
            if q["key"] == "keycard" {
                q["status"] = "completed".into();
            }
        }
        *w = serde_json::from_value(v).expect("world");
    });
    let mut w = underworks(helped);
    let knobs = serde_json::to_value(w.knobs()).expect("json").to_string();
    for set in [
        r#""steward_disposition":"friendly""#,
        r#""loot_table":"comrades""#,
    ] {
        assert!(knobs.contains(set), "{set} in {knobs}");
    }
    talk_to(&mut w, "steward");
    assert!(line(&w).starts_with("Oskar's keycard."), "{}", line(&w));
}
