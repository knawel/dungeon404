//! Knobs flipped by hand change the floor as declared (M2 slice 4): no
//! provider involved, only `World::new_campaign_with`.

use dungeon404_domain::content::{self, KnobSet};
use dungeon404_domain::map::Affordance;
use dungeon404_domain::*;
use proptest::prelude::*;

mod common;
use common::{cast, line, say, talk_to};

fn with(seed: u64, pairs: &[(&str, &str)]) -> World {
    let mut knobs = KnobSet::defaults();
    for (k, v) in pairs {
        knobs.set(*k, *v);
    }
    World::new_campaign_with(seed, &knobs).unwrap_or_else(|e| panic!("{pairs:?}: {e}"))
}

fn trust(w: &World, key: &str) -> i8 {
    w.relationship(Party::Character(cast(w, key)), Party::Player)
}

fn room_of(w: &World, key: &str) -> Option<Affordance> {
    let c = w.character_by_key(key)?;
    w.map().location_at(c.position).map(|l| l.affordance)
}

/// The first spoken line of a conversation that just started.
fn first_line(c: &Committed) -> String {
    c.events
        .iter()
        .find_map(|e| match e {
            DomainEvent::DialogueSpoken { line, .. } => Some(line.clone()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn explicit_defaults_build_the_default_floor() {
    let mut all = KnobSet::defaults();
    for k in &content::first_floor().knobs {
        if let Some(d) = k.default_value() {
            all.set(k.key(), d);
        }
    }
    for seed in 0..10 {
        let a = World::new_campaign(seed).expect("defaults");
        let b = World::new_campaign_with(seed, &all).expect("explicit defaults");
        assert!(a.characters().eq(b.characters()), "seed {seed}");
        assert!(a.quests().eq(b.quests()), "seed {seed}");
        assert!(a.items().eq(b.items()), "seed {seed}");
        assert_eq!(a.relationships(), b.relationships());
    }
}

#[test]
fn invalid_sets_are_refused_with_every_issue() {
    let mut bad = KnobSet::defaults();
    bad.set("no_such_knob", "x")
        .set("clerk_disposition", "hostile")
        .set("competitor_greeting", "x".repeat(301))
        .set("broker_greeting", "loud");
    let Err(DomainError::InvalidKnobs(msg)) = World::new_campaign_with(1, &bad) else {
        panic!("accepted")
    };
    for needle in [
        "no_such_knob",
        "clerk_disposition",
        "competitor_greeting",
        "broker_greeting",
    ] {
        assert!(msg.contains(needle), "{needle} missing from {msg}");
    }
    let mut escape = KnobSet::defaults();
    escape.set("competitor_greeting", "Hi \u{1b}[2J there");
    assert!(matches!(
        World::new_campaign_with(1, &escape),
        Err(DomainError::InvalidKnobs(_))
    ));
}

#[test]
fn disposition_sets_starting_regard_and_dialogue() {
    let w = with(
        41,
        &[
            ("clerk_disposition", "wary"),
            ("technician_disposition", "devoted"),
        ],
    );
    assert_eq!(trust(&w, "clerk"), -2);
    assert_eq!(trust(&w, "technician"), 4);
    assert_eq!(trust(&w, "guard"), 0);

    // A wary guard greets differently.
    let mut w = with(41, &[("guard_disposition", "wary")]);
    let c = talk_to(&mut w, "guard");
    assert!(
        first_line(&c).starts_with("Regulation two"),
        "{}",
        first_line(&c)
    );
    say(&mut w, "Relax.");
    assert!(line(&w).starts_with("Regulation four"));

    // A hostile guard attacks instead of talking.
    let w = with(41, &[("guard_disposition", "hostile")]);
    let guard = w.character_by_key("guard").expect("guard");
    assert!(guard.is_hostile());
}

#[test]
fn presence_removes_or_moves_characters_and_their_quests() {
    let w = with(42, &[("broker_presence", "absent")]);
    assert!(w.character_by_key("broker").is_none());
    let w = with(
        42,
        &[
            ("broker_presence", "storage"),
            ("competitor_presence", "archive"),
        ],
    );
    assert_eq!(room_of(&w, "broker"), Some(Affordance::Storage));
    assert_eq!(room_of(&w, "competitor"), Some(Affordance::Archive));
    let w = World::new_campaign(42).expect("defaults");
    assert_eq!(room_of(&w, "broker"), Some(Affordance::Lobby));
}

#[test]
fn withheld_side_quest_is_not_placed_or_offered() {
    let mut w = with(43, &[("keycard_offer", "withheld")]);
    assert!(w.quest_by_key("keycard").is_none());
    assert!(!w.items().any(|i| i.template == "maintenance_keycard"));
    talk_to(&mut w, "technician");
    assert!(
        w.dialogue_options()
            .iter()
            .all(|o| !o.text.starts_with("You look like you've lost something"))
    );
    // The main quest is untouched.
    assert_eq!(
        w.quest_by_key("ledger").map(|q| q.status),
        Some(QuestStatus::Available)
    );
}

#[test]
fn line_variants_and_text_slots_change_what_is_said() {
    let mut w = with(44, &[("broker_greeting", "desperate")]);
    let c = talk_to(&mut w, "broker");
    assert!(first_line(&c).contains("pulled half its budget"));

    let pitch = "Dani Ferreira! You again? No wait, we've never met. The audience thinks we have. Roll with it.";
    let mut w = with(44, &[("competitor_greeting", pitch)]);
    let c = talk_to(&mut w, "competitor");
    let said = first_line(&c);
    assert!(said.starts_with(pitch), "{said}");
    assert!(said.len() > pitch.len(), "the authored line follows");
    assert_eq!(line(&w), said, "the open conversation shows the same");

    // Defaults keep the authored lines.
    let mut w = World::new_campaign(44).expect("defaults");
    let c = talk_to(&mut w, "broker");
    assert!(first_line(&c).starts_with("Felix Arbogast, talent relations, brought to you"));
}

/// Choices reply to the authored line, so a remark never replaces it.
#[test]
fn a_remark_never_hides_the_authored_line() {
    let mut slots = 0;
    for f in &content::catalog().floors {
        for k in &f.knobs {
            let content::KnobDef::TextSlot { key, node, .. } = k else {
                continue;
            };
            slots += 1;
            let (_, def) = f.dialogue_node(node).expect("node");
            let mut knobs = KnobSet::defaults();
            assert_eq!(f.node_line(&knobs, node).expect("line"), def.line);
            knobs.set(key, "A remark.");
            assert_eq!(
                f.node_line(&knobs, node).expect("line"),
                format!("A remark. {}", def.line),
                "{}: {key}",
                f.key
            );
        }
    }
    assert!(slots >= 10, "{slots}");
}

#[test]
fn item_knob_picks_the_sponsor_gift() {
    let mut w = with(45, &[("sponsor_gift", "ration_bar")]);
    talk_to(&mut w, "broker");
    say(&mut w, "What's the deal?");
    say(&mut w, "Sign me up.");
    let carried: Vec<_> = w.inventory().map(|i| i.template.as_str()).collect();
    assert_eq!(carried, ["ration_bar"]);
}

#[test]
fn boss_modifier_adds_its_bonuses() {
    let base = World::new_campaign(46).expect("defaults");
    let boss_key = &content::first_floor().def.boss.key;
    let plain = base
        .character_by_key(boss_key)
        .expect("boss")
        .mechanics
        .clone();
    let w = with(46, &[("supervisor_modifier", "overclocked")]);
    let m = &w.character_by_key(boss_key).expect("boss").mechanics;
    assert_eq!(m.max_hp, plain.max_hp + 4);
    assert_eq!(m.hp, m.max_hp);
    assert_eq!(m.attack_bonus, plain.attack_bonus + 1);
    assert_eq!(m.armor, plain.armor);
}

#[test]
fn knob_values_are_saved_with_the_world() {
    let w = with(47, &[("broker_greeting", "smug")]);
    assert_eq!(w.knobs().explicit("broker_greeting"), Some("smug"));
    let back: World =
        serde_json::from_str(&serde_json::to_string(&w).expect("json")).expect("parse");
    assert_eq!(back, w);
}

/// Any combination of declared options builds a floor (text slots aside).
fn any_knob_set() -> impl Strategy<Value = KnobSet> {
    let choices: Vec<(String, Vec<String>)> = content::first_floor()
        .knobs
        .iter()
        .filter_map(|k| Some((k.key().to_owned(), k.options()?.to_vec())))
        .collect();
    let picks: Vec<_> = choices.iter().map(|(_, o)| 0..o.len()).collect();
    picks.prop_map(move |idx| {
        let mut set = KnobSet::defaults();
        for ((key, options), i) in choices.iter().zip(idx) {
            set.set(key.clone(), options[i].clone());
        }
        set
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]
    #[test]
    fn every_option_combination_builds_a_floor(seed in 0u64..10_000, knobs in any_knob_set()) {
        let w = World::new_campaign_with(seed, &knobs).map_err(|e| TestCaseError::fail(e.to_string()))?;
        // The main quest and the exit pass are always there.
        prop_assert!(w.quest_by_key("ledger").is_some());
        prop_assert!(w.character_by_key("clerk").is_some_and(|c| !c.is_hostile()));
        prop_assert!(w.items().any(|i| i.template == w.exit_pass()));
    }
}
