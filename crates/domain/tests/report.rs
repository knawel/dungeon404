//! M3 slice 3: the floor report, a pure function of the world.

use dungeon404_domain::content::{self, KnobSet};
use dungeon404_domain::report::{CharacterReport, CharacterState, FloorReport, HabitTag};
use dungeon404_domain::*;

mod common;
use common::{kept_prisks_secret, reported_prisk};

fn who<'a>(r: &'a FloorReport, key: &str) -> &'a CharacterReport {
    r.characters
        .iter()
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("{key} not in the report"))
}

fn quest(r: &FloorReport, key: &str) -> Option<QuestStatus> {
    r.quests
        .iter()
        .find(|q| q.key == key)
        .and_then(|q| q.status)
}

#[test]
fn a_fresh_floor_reports_nothing_done() {
    let w = common::campaign(4);
    let r = w.floor_report();
    assert_eq!(r.floor, "intake");
    assert_eq!(r.index, 0);
    assert!(!r.completed);
    assert_eq!(r.turns, 0);
    assert!(r.new_flags.is_empty());
    assert_eq!(quest(&r, "ledger"), Some(QuestStatus::Available));
    assert!(
        r.characters
            .iter()
            .all(|c| !c.talked && c.regard_change == 0)
    );
    assert!(r.secrets.iter().all(|s| !s.player_knows));
    assert!(!r.boss.defeated);
    assert_eq!(r.boss.modifier, "none");
    assert_eq!(r.tags, vec![HabitTag::Avoider, HabitTag::Loner]);
    // No secret statement reaches the report, only keys.
    let json = serde_json::to_string(&r).expect("json");
    assert!(!json.contains("processed"), "{json}");
}

#[test]
fn the_report_is_a_pure_function_of_the_world() {
    let w = common::campaign(4);
    let r = w.floor_report();
    assert_eq!(r.hash(), w.floor_report().hash());
    let back: World =
        serde_json::from_str(&serde_json::to_string(&w).expect("json")).expect("parse");
    assert_eq!(back.floor_report(), r);
    // Anything that happens changes it.
    let mut later = w.clone();
    later
        .execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
    assert_ne!(later.floor_report().hash(), r.hash());
}

#[test]
fn reporting_the_clerk_is_a_betrayal_on_record() {
    let w = reported_prisk();
    let r = w.floor_report();
    assert!(r.completed);
    assert_eq!(quest(&r, "ledger"), Some(QuestStatus::Failed));
    assert!(r.new_flags.contains(&"prisk_reported".to_owned()));
    let prisk = who(&r, "clerk");
    assert!(prisk.let_down && !prisk.helped);
    assert_eq!(prisk.state, CharacterState::Alive);
    let pike = who(&r, "guard");
    assert!(pike.memories.contains(&"reported_prisk".to_owned()));
    assert!(pike.regard_change >= 3);
    assert!(r.secrets.iter().any(|s| s.key == "prisk_quota"
        && s.player_knows
        && s.subject.as_deref() == Some("clerk")));
    assert!(r.boss.defeated);
    assert!(r.habits.kills >= 1 && r.habits.attacks >= 1);
    assert!(r.tags.contains(&HabitTag::Snoop));
    assert!(!r.tags.contains(&HabitTag::Completionist));
}

#[test]
fn keeping_the_secret_reads_differently() {
    let kept = kept_prisks_secret().floor_report();
    let told = reported_prisk().floor_report();
    assert_eq!(quest(&kept, "ledger"), Some(QuestStatus::Completed));
    assert!(kept.new_flags.contains(&"kept_prisk_secret".to_owned()));
    assert!(!kept.flags.contains(&"prisk_reported".to_owned()));
    let prisk = who(&kept, "clerk");
    assert!(prisk.helped && !prisk.let_down);
    assert!(prisk.memories.contains(&"kept_secret".to_owned()));
    assert!(prisk.regard_change > who(&told, "clerk").regard_change);
    assert_ne!(kept.hash(), told.hash());
}

#[test]
fn the_next_floor_reports_afresh_but_remembers_everyone() {
    let mut w = reported_prisk();
    let floor_one = w.floor_report();
    let entry = FloorEntry {
        floor: "showroom".into(),
        knobs: KnobSet::defaults(),
        source: AdjustmentSource::Defaults,
        recap: None,
    };
    w.execute(&Command::EnterFloor(entry)).expect("enter");
    let r = w.floor_report();
    assert_eq!((r.floor.as_str(), r.index), ("showroom", 1));
    assert!(!r.completed);
    assert_eq!(r.turns, 0);
    assert!(r.new_flags.is_empty(), "flags from floor 1 are old news");
    assert_eq!(r.flags, floor_one.flags);
    assert_eq!(r.habits.attacks, 0);
    assert_eq!(quest(&r, "demo"), Some(QuestStatus::Available));
    assert_eq!(quest(&r, "ledger"), None, "only this floor's quests");
    // Departed characters stay on record, off the floor.
    let prisk = who(&r, "clerk");
    assert!(!prisk.on_floor && prisk.let_down);
    assert_eq!(prisk.regard_change, 0);
    let dani = who(&r, "competitor");
    assert!(dani.on_floor);
    assert!(who(&r, "host").state == CharacterState::Alive);
    assert!(
        r.characters
            .iter()
            .any(|c| c.key == "supervisor" && c.state == CharacterState::Dead)
    );
}

#[test]
fn the_report_covers_the_build_and_what_leaving_pays() {
    let mut w = common::campaign(4);
    w.execute(&Command::Player(PlayerCommand::ChooseClass {
        class: "fixer".into(),
    }))
    .expect("class");
    w.execute(&Command::Player(PlayerCommand::UseSkill { target: None }))
        .expect("overclock");
    let r = w.floor_report();
    assert_eq!(r.version, 2);
    assert_eq!(r.player.class.as_deref(), Some("fixer"));
    let tool = r
        .inventory
        .iter()
        .find(|i| i.template == "multitool")
        .expect("kit");
    assert_eq!(tool.worn, Some(Slot::Weapon));
    assert_eq!(r.habits.skills_used, 1);
    assert!(
        r.habits.statuses_suffered.is_empty(),
        "buffs are not suffered"
    );
    assert!(!r.boss.stood_down);

    // On leaving, what was due has been paid: the report says the same.
    let done = kept_prisks_secret();
    let r = done.floor_report();
    assert!(r.achievements.contains(&"discretion_advised".to_owned()));
    assert_eq!(r.player.credits, done.player().credits);
}

#[test]
fn fallback_rules_favour_the_build() {
    let next = content::floor(1).expect("floor 2");
    let mut r = kept_prisks_secret().floor_report();
    let pick = |r: &FloorReport, knob: &str| {
        let a = next.fallback(r);
        next.knob_value(&a.knobs, knob).map(str::to_owned)
    };
    let armored = |r: &mut FloorReport| {
        r.inventory.push(dungeon404_domain::report::ItemReport {
            template: "padded_cardigan".into(),
            kind: "armor".into(),
            worn: Some(Slot::Armor),
        });
    };
    r.inventory.clear();
    r.tags.clear();
    r.achievements.clear();
    for (class, offer) in [
        (Some("grifter"), "encore_pin"),
        (Some("medic"), "field_surgery_kit"),
        (Some("brawler"), "autographed_bat"),
        (None, "autographed_bat"),
    ] {
        let mut r = r.clone();
        r.player.class = class.map(str::to_owned);
        assert_eq!(
            pick(&r, "featured_offer").as_deref(),
            Some("prop_breastplate")
        );
        armored(&mut r);
        assert_eq!(pick(&r, "featured_offer").as_deref(), Some(offer));
    }
    assert_eq!(pick(&r, "loot_table").as_deref(), Some("none"));
    r.achievements.push("small_talk".into());
    assert_eq!(pick(&r, "loot_table").as_deref(), Some("souvenirs"));
    r.tags.push(HabitTag::Battered);
    assert_eq!(pick(&r, "loot_table").as_deref(), Some("medical"));
}
