//! M3 slice 1: leaving one authored floor and entering the next.

use dungeon404_domain::content::{self, KnobSet};
use dungeon404_domain::*;

mod common;
use common::{finish_floor, finished_floor_one, kept_prisks_secret, reported_prisk, say, talk_to};

fn enter(w: &mut World, knobs: KnobSet) -> Result<Committed, DomainError> {
    let floor = w.next_floor().expect("a next floor").key.clone();
    w.execute(&Command::EnterFloor(FloorEntry {
        floor,
        knobs,
        source: AdjustmentSource::Defaults,
        recap: None,
    }))
}

/// Floor 1 with a few authored choices made: Dani met as a rival, the
/// sponsor deal signed, and the complimentary mug (a curio) in the pocket.
fn played_floor_one() -> World {
    finished_floor_one(0, |w| {
        talk_to(w, "competitor");
        say(w, "Here to win");
        talk_to(w, "broker");
        say(w, "What's the deal");
        say(w, "Sign me up");
        let mug = |w: &World| {
            w.items().find_map(|i| match i.location {
                ItemLocation::Floor { at } if i.template == "complimentary_mug" => Some(at),
                _ => None,
            })
        };
        assert!(common::fight_to(w, mug, false));
        w.execute(&Command::Player(PlayerCommand::PickUp))
            .expect("pick up the mug");
    })
}

#[test]
fn floors_are_entered_only_between_floors() {
    let mut w = common::campaign(3);
    let before = w.state_hash().expect("hash");
    assert_eq!(
        enter(&mut w, KnobSet::defaults()),
        Err(DomainError::NotBetweenFloors)
    );
    let mut w = played_floor_one();
    let before_done = w.state_hash().expect("hash");
    // Play is over until the next floor is entered.
    assert_eq!(
        w.execute(&Command::Player(PlayerCommand::Wait)),
        Err(DomainError::FloorCompleted)
    );
    let wrong = w.execute(&Command::EnterFloor(FloorEntry {
        floor: "intake".into(),
        knobs: KnobSet::defaults(),
        source: AdjustmentSource::Defaults,
        recap: None,
    }));
    assert!(
        matches!(wrong, Err(DomainError::WrongFloor { .. })),
        "{wrong:?}"
    );
    let mut bad = KnobSet::defaults();
    bad.set("mascot_modifier", "radioactive");
    assert!(matches!(
        enter(&mut w, bad),
        Err(DomainError::InvalidKnobs(_))
    ));
    assert_eq!(w.state_hash().expect("hash"), before_done);
    assert_ne!(before, before_done);
}

#[test]
fn the_player_carries_over_and_the_floor_stays_behind() {
    let mut w = played_floor_one();
    let xp = w.player().xp;
    let carried: Vec<ItemId> = w
        .inventory()
        .filter(|i| {
            i.template != w.exit_pass()
                && !content::item_template(&i.template).is_some_and(|t| t.quest_target)
        })
        .map(|i| i.id)
        .collect();
    assert!(!carried.is_empty(), "the mug is carried");
    let max_item = w.items().map(|i| i.id.get()).max().unwrap_or(0);
    let max_char = w.characters().map(|c| c.id.get()).max().unwrap_or(0);
    let floor_one_cast: Vec<CharacterId> = w.characters().map(|c| c.id).collect();

    let c = enter(&mut w, KnobSet::defaults()).expect("enter floor 2");
    assert!(
        c.events
            .iter()
            .any(|e| matches!(e, DomainEvent::FloorLeft { .. }))
    );
    assert!(
        c.events
            .iter()
            .any(|e| matches!(e, DomainEvent::FloorEntered { index: 1, .. }))
    );
    assert_eq!(w.floor_index(), 1);
    assert_eq!(w.floor_content().key, "showroom");
    assert!(!w.is_floor_completed());
    assert_eq!(w.exit_pass(), "vip_wristband");
    // Patched up, same experience, same non-quest items; the old pass and
    // everything left lying around are gone.
    assert_eq!(w.player().hp, w.player().max_hp);
    assert_eq!(w.player().xp, xp);
    let now: Vec<ItemId> = w.inventory().map(|i| i.id).collect();
    assert_eq!(now, carried);
    assert!(w.items().all(|i| i.template != "checkpoint_pass"));
    // Unfinished floor-1 quests expired; nothing of floor 1 is still open.
    assert!(w.quests().all(|q| {
        !matches!(q.status, QuestStatus::Available | QuestStatus::Active)
            || w.floor_content()
                .def
                .quests
                .iter()
                .any(|d| q.key.as_deref() == Some(&d.key))
    }));
    // Floor-1 characters departed (two of them came along); new IDs only.
    for id in floor_one_cast {
        let returned = w
            .character(id)
            .is_some_and(|c| matches!(c.key.as_deref(), Some("competitor" | "broker")));
        assert!(returned || w.departed().any(|c| c.id == id), "{id}");
    }
    assert!(w.known_character_by_key("clerk").is_some());
    assert!(w.character_by_key("clerk").is_none());
    let new_items = w.items().filter(|i| !carried.contains(&i.id));
    assert!(new_items.into_iter().all(|i| i.id.get() > max_item));
    let host = w.character_by_key("host").expect("host");
    assert!(host.id.get() > max_char);
    assert!(w.character_by_key("mascot").is_some());
    assert!(w.guarding_boss().is_some());
}

#[test]
fn returning_characters_keep_memories_and_regard() {
    let mut w = played_floor_one();
    let dani = w.character_by_key("competitor").expect("dani").clone();
    assert!(dani.memories.contains("rival"));
    let felix = w.character_by_key("broker").expect("felix").id;
    let regard = |w: &World, id| w.relationship(Party::Character(id), Party::Player);
    let felix_before = regard(&w, felix);
    assert!(felix_before > 0, "signing pleased him");

    let mut knobs = KnobSet::defaults();
    knobs.set("broker_disposition", "friendly");
    let c = enter(&mut w, knobs).expect("enter");
    assert!(c.events.iter().any(|e| matches!(
        e,
        DomainEvent::CharacterReturned { id, .. } if *id == dani.id
    )));
    let back = w.character(dani.id).expect("dani is back");
    assert_eq!(back.identity, dani.identity);
    assert!(back.memories.contains("rival"));
    // A disposition shifts earned regard rather than replacing it.
    assert_eq!(regard(&w, felix), felix_before + 2);
    // Floor-2 dialogue reads floor-1 history: the rival rematch.
    talk_to(&mut w, "competitor");
    assert_eq!(
        w.current_node().map(|n| n.key.as_str()),
        Some("dani2_rival")
    );
}

#[test]
fn a_character_absent_earlier_is_introduced_when_they_return() {
    let mut absent = KnobSet::defaults();
    absent.set("broker_presence", "absent");
    let mut w = None;
    for seed in 0..30 {
        let mut c = World::new_campaign_with(seed, &absent).expect("campaign");
        if finish_floor(&mut c) {
            w = Some(c);
            break;
        }
    }
    let mut w = w.expect("a seed finishes floor 1");
    assert!(w.known_character_by_key("broker").is_none());
    enter(&mut w, KnobSet::defaults()).expect("enter");
    let felix = w.character_by_key("broker").expect("introduced on floor 2");
    assert_eq!(felix.interactions, 0);
    assert_eq!(felix.identity.name, "Felix Arbogast");
}

#[test]
fn the_last_floor_ends_the_campaign() {
    let mut w = None;
    for seed in 0..60 {
        let mut c = common::campaign(seed);
        let mut alive = finish_floor(&mut c);
        while alive && c.next_floor().is_some() {
            enter(&mut c, KnobSet::defaults()).expect("enter");
            alive = finish_floor(&mut c);
        }
        if alive {
            w = Some(c);
            break;
        }
    }
    let mut w = w.expect("a seed finishes every floor");
    assert!(w.is_floor_completed());
    assert!(w.is_campaign_completed());
    assert!(w.next_floor().is_none());
    assert_eq!(
        w.execute(&Command::Player(PlayerCommand::Wait)),
        Err(DomainError::CampaignCompleted)
    );
    let again = w.execute(&Command::EnterFloor(FloorEntry {
        floor: "showroom".into(),
        knobs: KnobSet::defaults(),
        source: AdjustmentSource::Defaults,
        recap: None,
    }));
    assert_eq!(again, Err(DomainError::CampaignCompleted));
}

#[test]
fn knob_values_shape_the_next_floor() {
    let base = played_floor_one();
    let mut plain = base.clone();
    enter(&mut plain, KnobSet::defaults()).expect("enter");
    let mut tuned = base.clone();
    let mut knobs = KnobSet::defaults();
    knobs
        .set("mascot_modifier", "hyped")
        .set("unboxer_quest", "withheld")
        .set(
            "host_greeting",
            "Darling! The survivor everyone bet against.",
        );
    enter(&mut tuned, knobs.clone()).expect("enter");
    assert_eq!(tuned.knobs(), &knobs);
    let hp = |w: &World| w.guarding_boss().expect("boss").mechanics.max_hp;
    assert_eq!(hp(&tuned), hp(&plain) + 2);
    assert!(plain.quest_by_key("voucher").is_some());
    assert!(tuned.quest_by_key("voucher").is_none());
    talk_to(&mut tuned, "host");
    assert_eq!(
        common::line(&tuned),
        "Darling! The survivor everyone bet against."
    );
}

// ------------------------------------------------- floor-1 callbacks ---

fn with_prisk_and_pike() -> KnobSet {
    let mut knobs = KnobSet::defaults();
    knobs
        .set("clerk_presence", "present")
        .set("guard_presence", "present");
    knobs
}

fn knows(w: &World, secret: &str) -> bool {
    w.facts()
        .any(|f| f.key.as_deref() == Some(secret) && w.player_knows(f.id))
}

#[test]
fn prisk_and_pike_stay_behind_by_default() {
    let mut w = reported_prisk();
    enter(&mut w, KnobSet::defaults()).expect("enter");
    for key in ["clerk", "guard"] {
        assert!(w.character_by_key(key).is_none(), "{key}");
        assert!(w.known_character_by_key(key).is_some(), "{key}");
    }
}

#[test]
fn reported_prisk_is_demoted_and_pike_is_grateful() {
    let mut w = reported_prisk();
    enter(&mut w, with_prisk_and_pike()).expect("enter");
    assert!(!knows(&w, "gloss_rigged"));

    talk_to(&mut w, "clerk");
    assert!(common::line(&w).starts_with("You. The contestant with the ledger"));
    say(&mut w, "I'm sorry it came to this.");
    say(&mut w, "Thank you, Wendeline.");
    assert!(knows(&w, "gloss_rigged"), "she gives up the host's secret");
    // Knowing it changes what the host and Dani say.
    talk_to(&mut w, "host");
    assert_eq!(
        w.current_node().map(|n| n.key.as_str()),
        Some("gloss_secret")
    );
    w.execute(&Command::Player(PlayerCommand::Leave))
        .expect("leave");

    let carried = w.inventory().count();
    talk_to(&mut w, "guard");
    assert_eq!(w.current_node().map(|n| n.key.as_str()), Some("pike2_hero"));
    say(&mut w, "You did the filing.");
    assert_eq!(w.inventory().count(), carried + 1, "a ration bar");
}

#[test]
fn prisk_rewards_discretion() {
    let mut w = kept_prisks_secret();
    enter(&mut w, with_prisk_and_pike()).expect("enter");
    let carried = w.inventory().count();
    talk_to(&mut w, "clerk");
    assert_eq!(
        w.current_node().map(|n| n.key.as_str()),
        Some("prisk2_grateful")
    );
    say(&mut w, "Thanks. Your secret's still safe.");
    assert_eq!(w.inventory().count(), carried + 1, "a first-aid kit");
    assert!(!knows(&w, "gloss_rigged"));
    talk_to(&mut w, "guard");
    assert_eq!(
        w.current_node().map(|n| n.key.as_str()),
        Some("pike2_hello")
    );
}

#[test]
fn fallback_rules_read_the_floor_one_report() {
    let fired = |w: &World| {
        let a = w.next_floor().expect("floor 2").fallback(&w.floor_report());
        assert!(a.knobs.check(w.next_floor().expect("floor 2")).is_ok());
        (a.knobs, a.fired)
    };
    let (knobs, rules) = fired(&played_floor_one());
    assert!(rules.contains(&"dani_rival".to_owned()), "{rules:?}");
    assert!(rules.contains(&"felix_client".to_owned()), "{rules:?}");
    assert_eq!(knobs.explicit("competitor_disposition"), Some("wary"));
    assert_eq!(knobs.explicit("broker_disposition"), Some("friendly"));
    assert_eq!(knobs.explicit("clerk_presence"), None, "Prisk stays behind");

    let (knobs, rules) = fired(&kept_prisks_secret());
    assert!(rules.contains(&"prisk_grateful".to_owned()), "{rules:?}");
    assert_eq!(knobs.explicit("clerk_disposition"), Some("friendly"));

    let (knobs, rules) = fired(&reported_prisk());
    assert!(rules.contains(&"prisk_demoted".to_owned()), "{rules:?}");
    assert_eq!(knobs.explicit("clerk_disposition"), Some("wary"));
    assert_eq!(knobs.explicit("guard_presence"), Some("present"));
}

#[test]
fn a_dead_character_cannot_be_brought_back() {
    let w = finished_floor_one(30, |w| {
        talk_to(w, "guard");
        say(w, "Nice whistle.");
        say(w, "Do it again? Toot toot.");
        let pike = common::cast(w, "guard");
        let at = |w: &World| {
            w.character(pike)
                .filter(|c| c.is_alive())
                .map(|c| c.position)
        };
        assert!(common::fight_to(w, at, true), "survived Pike");
    });
    assert!(
        w.known_character_by_key("guard")
            .is_some_and(|c| !c.is_alive())
    );
    let next = w.next_floor().expect("floor 2");
    let mut knobs = KnobSet::defaults();
    knobs.set("guard_presence", "present");
    let issues = next.contradictions(&knobs, &w);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(issues[0].contains("dead"));
    // Absent is fine, and so is saying nothing about him.
    knobs.set("guard_presence", "absent");
    assert!(next.contradictions(&knobs, &w).is_empty());
    assert!(next.contradictions(&KnobSet::defaults(), &w).is_empty());
}
