//! Floor 4: in whose name the objection is filed, the settlement, who turns
//! up, and beating the Administrator by argument.

use dungeon404_domain::*;

mod common;
use common::{fetch, finish_floor, kept_prisks_secret, line, reach, reported_prisk, say, talk_to};

fn leave(w: &mut World) {
    w.execute(&Command::Player(PlayerCommand::Leave)).ok();
}

fn status(w: &World, key: &str) -> QuestStatus {
    w.quest_by_key(key).expect("quest").status
}

/// The objection quest started and the form in hand.
fn holding_the_form(w: &mut World) {
    talk_to(w, "registrar");
    say(w, "I want to appeal.");
    say(w, "Where's the form?");
    leave(w);
    fetch(w, "objection_form");
}

fn here(w: &World, key: &str) -> bool {
    w.character_by_key(key).is_some()
}

#[test]
fn whose_name_may_be_written_depends_on_who_has_the_notice() {
    const ALL: &str = "Everyone who was never told.";
    const COLLECTIVE: &str = "The Collective.";
    const AUDIENCE: &str = "Everyone watching.";
    for (notice, extra) in [
        ("notice_certified", None),
        (
            "notice_to_collective",
            Some((COLLECTIVE, "objected_for_collective")),
        ),
        (
            "notice_to_broadcast",
            Some((AUDIENCE, "objected_for_audience")),
        ),
    ] {
        let mut base = reach(kept_prisks_secret(), "tribunal", &[notice]);
        holding_the_form(&mut base);
        talk_to(&mut base, "registrar");
        let offered = |name: &str| {
            base.dialogue_options()
                .iter()
                .any(|o| o.text.starts_with(name))
        };
        assert!(offered(ALL));
        for name in [COLLECTIVE, AUDIENCE] {
            assert_eq!(offered(name), extra.is_some_and(|(n, _)| n == name));
        }
        for (name, flag) in [Some((ALL, "objected_for_all")), extra]
            .into_iter()
            .flatten()
        {
            let mut w = base.clone();
            say(&mut w, name);
            assert!(w.has_flag(flag));
            assert_eq!(status(&w, "objection"), QuestStatus::Completed);
            leave(&mut w);
            // Written once, in ink; and Counsel has nothing left to buy.
            talk_to(&mut w, "registrar");
            assert!(line(&w).starts_with("I've put your appeal"));
            leave(&mut w);
            talk_to(&mut w, "counsel");
            assert!(line(&w).starts_with("You filed it."), "{}", line(&w));
        }
    }
}

#[test]
fn settling_opens_the_door_and_closes_the_case() {
    let mut w = reach(kept_prisks_secret(), "tribunal", &[]);
    holding_the_form(&mut w);
    talk_to(&mut w, "counsel");
    say(&mut w, "And everyone else?");
    say(&mut w, "Where do I sign?");
    leave(&mut w);
    assert_eq!(status(&w, "objection"), QuestStatus::Failed);
    assert!(!w.inventory().any(|i| i.template == "objection_form"));
    let boss = common::face_boss(&mut w);
    // Nothing left to argue.
    assert!(w.dialogue_options().iter().all(|o| o.odds.is_none()));
    say(&mut w, "Counsel and I have an agreement.");
    say(&mut w, "Open the door.");
    assert!(w.has_flag("left_by_settlement") && !w.has_flag("administrator_conceded"));
    assert!(w.character(boss).expect("boss").is_alive());
    assert!(w.guarding_boss().is_none());
    assert!(finish_floor(&mut w));
    assert!(w.is_campaign_completed());
}

#[test]
fn two_arguments_of_three_end_it() {
    let mut base = reach(
        kept_prisks_secret(),
        "tribunal",
        &["notice_certified", "inspection_signed"],
    );
    holding_the_form(&mut base);
    talk_to(&mut base, "registrar");
    say(&mut base, "Everyone who was never told.");
    leave(&mut base);
    let base = common::with_flags(
        &base,
        &[
            "ottilie_sworn",
            "oskar_sworn",
            "prisk_sworn",
            "feed_is_live",
        ],
    );
    let questions = ["Is it lawful?", "Is it true?", "Is anybody watching?"];
    let (mut won, mut lost) = (0, 0);
    for seed in 900..930 {
        let mut w = common::with_rolls_of(&base, seed);
        let boss = common::face_boss(&mut w);
        let odds: Vec<i16> = w
            .dialogue_options()
            .iter()
            .filter_map(|o| o.odds)
            .map(|o| o.bonus)
            .collect();
        assert_eq!(odds, [5 + 2, 3 + 3 + 4, 4]);
        let mut points = 0;
        for q in questions {
            let answer = |w: &World| {
                w.dialogue_options()
                    .iter()
                    .any(|o| o.text.starts_with("That's two questions"))
            };
            assert_eq!(answer(&w), points >= 2, "after {points} points");
            let flags = w.flags().count();
            say(&mut w, q);
            points += w.flags().count() - flags;
            if w.dialogue_options().is_empty() {
                // A lost argument ends the exchange; go back for more.
                assert!(w.character(boss).expect("boss").is_hostile());
                leave(&mut w);
                common::face_boss(&mut w);
            } else {
                say(&mut w, "Next question.");
            }
        }
        if points < 2 {
            lost += 1;
            assert!(w.guarding_boss().is_some());
            continue;
        }
        won += 1;
        say(&mut w, "That's two questions");
        say(&mut w, "Everyone who was never told.");
        say(&mut w, "Sign it.");
        assert!(w.has_flag("administrator_conceded"));
        assert!(w.guarding_boss().is_none());
        assert!(w.character(boss).expect("boss").is_alive());
    }
    assert!(won > 0 && lost > 0, "won {won}, lost {lost}");
}

#[test]
fn he_can_also_just_be_fought() {
    let mut w = reach(kept_prisks_secret(), "tribunal", &[]);
    assert!(finish_floor(&mut w));
    assert!(w.is_campaign_completed());
    assert!(!w.has_flag("administrator_conceded"));
    assert!(
        !w.character_by_key("administrator")
            .expect("boss")
            .is_alive()
    );
}

#[test]
fn those_you_helped_or_wronged_turn_up() {
    let guests = [
        "postmaster",
        "technician",
        "steward",
        "inspector",
        "guard",
        "broker",
    ];
    let w = reach(kept_prisks_secret(), "tribunal", &[]);
    assert!(guests.iter().all(|g| !here(&w, g)), "nobody owes you");
    assert!(here(&w, "competitor") && here(&w, "host"));

    let w = reach(
        kept_prisks_secret(),
        "tribunal",
        &[
            "ottilie_will_testify",
            "prisk_will_testify",
            "oskar_knows",
            "notice_to_collective",
            "inspection_signed",
            "glimmer_sponsored",
        ],
    );
    for g in [
        "postmaster",
        "technician",
        "steward",
        "inspector",
        "broker",
        "clerk",
    ] {
        assert!(here(&w, g), "{g}");
    }
    let mut w = w;
    talk_to(&mut w, "clerk");
    assert!(line(&w).starts_with("I brought the ledger"));

    // Reported on floor 1: called by the other side; the officer who took
    // the report is on duty.
    let mut w = reach(reported_prisk(), "tribunal", &[]);
    assert!(here(&w, "guard"));
    talk_to(&mut w, "clerk");
    assert!(line(&w).starts_with("Counsel sent for me."));
    assert!(w.dialogue_options().iter().any(|o| o.odds.is_some()));
}

#[test]
fn a_lie_to_dani_can_be_taken_back() {
    let mut w = reach(kept_prisks_secret(), "tribunal", &[]);
    talk_to(&mut w, "competitor");
    say(&mut w, "Good to see you, Dani.");
    say(&mut w, "I'll find it.");
    leave(&mut w);
    let memo = w
        .items()
        .find(|i| {
            i.inscription.as_ref().is_some_and(|n| {
                w.facts()
                    .any(|f| f.id == n.fact && f.key.as_deref() == Some("sponsor_book"))
            })
        })
        .expect("clue")
        .id;
    let at = move |w: &World| match w.item(memo)?.location {
        ItemLocation::Floor { at } => Some(at),
        _ => None,
    };
    assert!(common::fight_to(&mut w, at, false));
    w.execute(&Command::Player(PlayerCommand::PickUp))
        .expect("pick up");
    w.execute(&Command::Player(PlayerCommand::Use { item: memo }))
        .expect("read");
    talk_to(&mut w, "competitor");
    say(&mut w, "You're the favourite.");
    assert_eq!(status(&w, "odds"), QuestStatus::Failed);
    leave(&mut w);
    talk_to(&mut w, "competitor");
    say(&mut w, "Dani, I lied.");
    assert!(w.has_flag("dani_off_script"));
}
