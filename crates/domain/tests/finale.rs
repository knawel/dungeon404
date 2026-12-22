//! The finale and starting a floor again after a defeat (M5 slice 4).

use dungeon404_domain::content;
use dungeon404_domain::*;
use serde_json::{Value, json};

mod common;
use common::{campaign, kept_prisks_secret, reach, reported_prisk};

fn edit(w: &World, f: impl FnOnce(&mut Value)) -> World {
    let mut v = serde_json::to_value(w).expect("json");
    f(&mut v);
    serde_json::from_value(v).expect("world")
}

/// `w`, left for good with these flags set.
fn ended(w: &World, flags: &[&str]) -> World {
    edit(&common::with_flags(w, flags), |v| {
        v["campaign_completed"] = json!(true);
    })
}

fn person(f: &Finale, who: &str) -> Option<&'static str> {
    f.people.iter().find(|(k, _)| *k == who).map(|(_, t)| *t)
}

#[test]
fn the_name_on_the_form_decides_the_ending() {
    let w = reach(kept_prisks_secret(), "tribunal", &[]);
    assert_eq!(w.finale(), None, "not before the end");
    for (flags, key) in [
        (&["settled", "left_by_settlement"][..], "settled"),
        (&["objected_for_all"], "everyone"),
        (&["objected_for_collective"], "collective"),
        (&["objected_for_audience"], "audience"),
        (&[], "nothing"),
    ] {
        let f = ended(&w, flags).finale().expect("finale");
        assert_eq!(f.key, key);
        // The `how` line depends on whether he was argued down.
        let mut argued = flags.to_vec();
        argued.push("administrator_conceded");
        let g = ended(&w, &argued).finale().expect("finale");
        assert_eq!(f.text.len(), g.text.len());
        assert_eq!(f.text[0], g.text[0]);
        assert_eq!(f.text[2..], g.text[2..]);
        assert_eq!(f.text[1] != g.text[1], key != "settled", "{key}");
    }
}

#[test]
fn the_epilogue_is_about_the_people_you_met_and_what_you_did() {
    let kept = reach(kept_prisks_secret(), "tribunal", &[]);
    let told = reach(reported_prisk(), "tribunal", &[]);
    let end = |w: &World| ended(w, &["objected_for_all"]).finale().expect("finale");
    let (a, b) = (end(&kept), end(&told));
    assert!(person(&a, "clerk").is_some());
    assert_ne!(person(&a, "clerk"), person(&b, "clerk"));
    // Never spoken to: not mentioned. Thole always is.
    let strangers = edit(&kept, |v| {
        for part in ["characters", "departed"] {
            for c in v[part].as_object_mut().expect("map").values_mut() {
                c["interactions"] = json!(0);
            }
        }
    });
    let keys: Vec<_> = end(&strangers).people.iter().map(|(k, _)| *k).collect();
    assert_eq!(keys, ["administrator"]);
}

#[test]
fn deaths_are_mentioned_by_how_many_there_were() {
    let w = reach(kept_prisks_secret(), "tribunal", &[]);
    let line = |n: u32| {
        let w = edit(&w, |v| v["restarts"] = json!(n));
        ended(&w, &[]).finale().expect("finale").restarts
    };
    assert_eq!(line(0), None);
    assert!(line(1).expect("once").contains("died once"));
    assert!(line(3).expect("some").contains("died 3 times"));
    assert!(line(12).expect("many").contains("died 12 times"));
}

fn wait(w: &mut World) {
    w.execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
}

fn defeated(w: &World) -> World {
    edit(w, |v| v["player"]["hp"] = json!(0))
}

/// The state without what a restart keeps.
fn rewound(w: &World) -> Value {
    let mut v = serde_json::to_value(w).expect("json");
    for kept in [
        "revision",
        "restarts",
        "rng_combat",
        "committed_requests",
        "checkpoint",
    ] {
        v.as_object_mut().expect("object").remove(kept);
    }
    v
}

#[test]
fn a_restart_puts_the_floor_back_as_it_was_entered() {
    // Floor 1 (before the class is picked) and a later one.
    let mut second = common::finished_floor_one(1, |_| {});
    let next = second.next_floor().expect("floor 2");
    let entry = FloorEntry {
        floor: next.key.clone(),
        knobs: next.fallback(&second.floor_report()).knobs,
        source: AdjustmentSource::Fallback,
        recap: None,
    };
    second.execute(&Command::EnterFloor(entry)).expect("enter");
    for start in [campaign(5), second] {
        let mut w = start.clone();
        if w.intermission().is_none() {
            w.execute(&Command::Player(PlayerCommand::ChooseClass {
                class: content::catalog().classes[0].key.clone(),
            }))
            .expect("class");
        }
        for n in 1..=2 {
            assert_eq!(
                w.execute(&Command::RestartFloor),
                Err(DomainError::NotDefeated)
            );
            for _ in 0..5 {
                wait(&mut w);
            }
            w = defeated(&common::with_flags(&w, &["glimmer_sponsored"]));
            assert!(w.can_restart_floor());
            let before = w.clone();
            let c = w.execute(&Command::RestartFloor).expect("restart");
            assert_eq!(
                c.events,
                [DomainEvent::FloorRestarted {
                    index: u8::try_from(start.floor_index()).expect("small"),
                    restarts: n,
                }]
            );
            assert_eq!(rewound(&w), rewound(&start));
            assert_eq!(w.restarts(), n);
            assert_eq!(w.revision(), before.revision().next().expect("next"));
            // New fight dice, but no second try at the others.
            let rng = |w: &World| serde_json::to_value(w).expect("json")["rng_combat"].clone();
            assert_eq!(rng(&w), rng(&before));
            assert_eq!(w.check_content(), Ok(()));
        }
    }
}

#[test]
fn a_floor_entered_before_restarts_existed_cannot_be_started_again() {
    let mut w = defeated(&edit(&campaign(5), |v| {
        v.as_object_mut().expect("object").remove("checkpoint");
    }));
    assert!(!w.can_restart_floor());
    let before = w.clone();
    assert_eq!(
        w.execute(&Command::RestartFloor),
        Err(DomainError::NoCheckpoint)
    );
    assert_eq!(w, before);
}
