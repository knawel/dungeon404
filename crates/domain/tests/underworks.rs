//! Floor 3: the investigate quest, the three ways to place the notice, the
//! boss's non-combat way out, and earlier choices paying off.

use dungeon404_domain::*;

mod common;
use common::{fetch, finish_floor, kept_prisks_secret, line, say, talk_to};

fn underworks(w: World) -> World {
    common::reach(w, "underworks", &[])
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
    let base = common::with_flags(&base, &["inspection_signed", "oskar_knows"]);
    let mut stood_down = 0;
    for seed in 900..912 {
        let mut w = common::with_rolls_of(&base, seed);
        let boss = common::face_boss(&mut w);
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

/// The same world with every free pocket holding a ration bar.
fn full_pockets(w: &World) -> World {
    let mut v = serde_json::to_value(w).expect("json");
    let limit = content::rules().limits.inventory_capacity;
    for n in w.inventory().count()..limit {
        let id = 9000 + n;
        v["items"][id.to_string()] = serde_json::json!({
            "id": id, "template": "ration_bar", "location": ItemLocation::Player,
            "inscription": null, "equipped": false,
        });
    }
    let w: World = serde_json::from_value(v).expect("world");
    assert_eq!(w.inventory().count(), limit);
    w
}

#[test]
fn full_pockets_hide_no_choice() {
    let limit = content::rules().limits.inventory_capacity;
    let mut w = underworks(kept_prisks_secret());
    talk_to(&mut w, "postmaster");
    say(&mut w, "I could go and get it.");
    w.execute(&Command::Player(PlayerCommand::Leave)).ok();
    fetch(&mut w, "pneumatic_capsule");
    let mut w = full_pockets(&w);
    // The capsule leaves a pocket free for what he gives in return.
    talk_to(&mut w, "inspector");
    say(&mut w, "Everyone should see it. Deal.");
    assert!(w.has_flag("notice_to_broadcast"));
    assert_eq!(w.inventory().count(), limit);
    assert_eq!(w.items_at(w.player().position).count(), 0);

    // Nothing leaves a pocket here: the gift lies at the player's feet.
    let mut w = full_pockets(&common::campaign(25));
    talk_to(&mut w, "broker");
    say(&mut w, "What's the deal?");
    say(&mut w, "Sign me up.");
    assert!(w.has_flag("glimmer_sponsored"));
    assert_eq!(w.inventory().count(), limit);
    assert_eq!(w.items_at(w.player().position).count(), 1);
}
