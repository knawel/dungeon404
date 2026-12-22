//! Save upgrades (ADR 0009): an older save is backed up, carried over and
//! played on; one that cannot be is left exactly as it was.

use std::path::{Path, PathBuf};

use dungeon404_application::autopilot::Persona;
use dungeon404_application::upgrade::{UpgradeError, UpgradeStep, current};
use dungeon404_application::{AppError, CampaignId, GameSession, JournalStore, ReplayError};
use dungeon404_domain::{PlayerCommand, RULESET_VERSION, StateHash, content::CONTENT_VERSION};
use dungeon404_infrastructure::SqliteJournal;
use serde_json::{Value, json};

mod common;

const OLD: (u32, &str) = (1, "campaign-old");
const MIDDLE: (u32, &str) = (2, "campaign-middle");
const NOW: (u32, &str) = (RULESET_VERSION, CONTENT_VERSION);

/// The pretend old version called credits `coins` and had no loot stream.
const STEPS: &[UpgradeStep] = &[
    UpgradeStep {
        from: OLD,
        to: MIDDLE,
        apply: |s| {
            let coins = s["player"]
                .as_object_mut()
                .and_then(|p| p.remove("coins"))
                .ok_or("no coins")?;
            s["player"]["credits"] = coins;
            Ok(())
        },
    },
    UpgradeStep {
        from: MIDDLE,
        to: NOW,
        apply: |s| {
            s["rng_loot"] = s["rng_talk"].clone();
            Ok(())
        },
    },
];

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("d404-upgrade-{name}-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).expect("dir");
    d
}

fn open(path: &Path) -> SqliteJournal {
    SqliteJournal::open(path).expect("db")
}

fn store_state(path: &Path, id: CampaignId, state: &Value) {
    let text = state.to_string();
    let hash = StateHash::of_bytes(text.as_bytes()).to_string();
    open(path)
        .connection_for_tests()
        .execute(
            "UPDATE snapshots SET state_json = ?2, state_hash = ?3 WHERE campaign_id = ?1
             AND revision = (SELECT MAX(revision) FROM snapshots WHERE campaign_id = ?1)",
            (id.0, text, hash),
        )
        .expect("rewrite");
}

/// A save finished up to the end of floor 1, rewritten as the pretend old
/// version left it: its state in the old shape, its journal unreadable now.
fn old_save(path: &Path) -> (CampaignId, Value) {
    let mut s = GameSession::new_campaign(open(path), common::SEED).expect("campaign");
    common::finish_floor_one(&mut s, Persona::Loyal);
    let id = s.campaign().id;
    let mut state = serde_json::to_value(s.world()).expect("json");
    drop(s);
    let age = |state: &mut Value| {
        let player = state["player"].as_object_mut().expect("player");
        let credits = player.remove("credits").expect("credits");
        player.insert("coins".into(), credits);
        state.as_object_mut().expect("object").remove("rng_loot");
        state["ruleset_version"] = json!(OLD.0);
    };
    age(&mut state);
    // The recorded start of the floor is a state of the old shape too.
    age(&mut state["checkpoint"]);
    store_state(path, id, &state);
    let db = open(path);
    let c = db.connection_for_tests();
    c.execute(
        "UPDATE campaigns SET ruleset_version = ?1, content_version = ?2",
        OLD,
    )
    .expect("versions");
    c.execute("UPDATE events SET payload = '{\"old\":1}'", [])
        .expect("events");
    (id, state)
}

fn backups(d: &Path) -> usize {
    std::fs::read_dir(d)
        .expect("dir")
        .filter_map(|e| e.ok()?.path().extension().map(|x| x == "bak"))
        .filter(|b| *b)
        .count()
}

/// Everything the campaign consists of, to prove a refusal changed nothing.
fn contents(path: &Path) -> Vec<String> {
    let db = open(path);
    let c = db.connection_for_tests();
    [
        "SELECT ruleset_version || content_version || genesis_hash FROM campaigns",
        "SELECT revision || state_hash || state_json FROM snapshots ORDER BY revision",
        "SELECT revision || command || state_hash FROM journal_entries ORDER BY revision",
        "SELECT to_content FROM upgrades",
    ]
    .iter()
    .flat_map(|q| {
        let mut st = c.prepare(q).expect("query");
        st.query_map([], |r| r.get::<_, String>(0))
            .expect("rows")
            .map(|r| r.expect("row"))
            .collect::<Vec<_>>()
    })
    .collect()
}

#[test]
fn an_old_save_is_backed_up_upgraded_and_played_on() {
    let d = dir("ok");
    let path = d.join("save.db");
    let (id, old) = old_save(&path);

    // Plain opening and verifying refuse it.
    assert!(matches!(
        GameSession::open(open(&path), id),
        Err(AppError::Replay(ReplayError::VersionMismatch { .. }))
    ));
    assert_eq!(backups(&d), 0);

    let (mut s, made) = GameSession::open_upgrading_with(open(&path), id, STEPS).expect("upgraded");
    let made = made.expect("an upgrade was made");
    assert_eq!((made.from.ruleset, made.from.content.as_str()), OLD);
    assert_eq!(made.to, current());
    assert_eq!(backups(&d), 1);
    assert_eq!(json!(s.world().player().credits), old["player"]["coins"]);
    assert_eq!(json!(s.world().revision()), old["revision"]);
    // Replay starts at the upgrade; the unreadable history is not touched.
    assert_eq!(s.verify_journal().expect("replays").entries, 0);
    assert!(s.recent_events(40).expect("history").is_empty());

    // Play on: the next floor, bought and walked, then reload and verify.
    s.enter_floor_with_fallback().expect("floor 2");
    for _ in 0..6 {
        s.execute_player(PlayerCommand::Wait).expect("wait");
    }
    let hash = s.world().state_hash().expect("hash");
    drop(s);
    let (s, again) = GameSession::open_upgrading_with(open(&path), id, STEPS).expect("reopen");
    assert_eq!(again, None, "upgraded once");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    assert_eq!(s.verify_journal().expect("replays").entries, 7);
    assert_eq!(backups(&d), 1);
    std::fs::remove_dir_all(&d).ok();
}

/// Real states, each saved by the last build of its version (seed 404,
/// played to the end): the campaign goes on to the floor added since.
#[test]
fn a_finished_campaign_goes_on_to_the_next_new_floor() {
    goes_on(
        include_str!("fixtures/finished_r9_m4.6.json"),
        (9, "campaign-m4.6"),
        "underworks",
    );
    goes_on(
        include_str!("fixtures/finished_r10_m5.1.json"),
        (10, "campaign-m5.1"),
        "tribunal",
    );
}

fn goes_on(old: &str, version: (u32, &str), floor: &str) {
    let was: Value = serde_json::from_str(old).expect("json");
    assert_eq!(was["campaign_completed"], json!(true));
    let (d, mut s) = upgraded(old, &was, version, floor);
    assert!(s.world().is_floor_completed() && !s.world().is_campaign_completed());
    s.enter_floor_with_fallback().expect("next floor");
    assert_eq!(s.world().floor_content().key, floor);
    assert_eq!(json!(s.world().player().xp), was["player"]["xp"]);
    s.verify_journal().expect("replays");
    std::fs::remove_dir_all(&d).ok();
}

/// A campaign finished before there was a finale stays finished and gets
/// one.
#[test]
fn a_campaign_finished_before_the_finale_gets_its_ending() {
    let old = include_str!("fixtures/finished_r10_m5.2.json");
    let was: Value = serde_json::from_str(old).expect("json");
    let (d, s) = upgraded(old, &was, (10, "campaign-m5.2"), "finale");
    assert!(s.world().is_campaign_completed());
    let finale = s.world().finale().expect("a finale");
    assert!(finale.people.len() > 10, "{finale:?}");
    assert_eq!(finale.restarts, None);
    std::fs::remove_dir_all(&d).ok();
}

/// Up to campaign-m5.4 a model-written greeting replaced the authored one and
/// could be longer than a remark may be. It is dropped, on the floor's
/// recorded start too; every other knob stays.
#[test]
fn an_old_written_greeting_gives_way_to_the_authored_one() {
    let mut s = common::between_floors(Persona::Whistleblower);
    s.enter_floor_with_fallback().expect("floor 2");
    let mut was = serde_json::to_value(s.world()).expect("json");
    let knobs = was["knobs"].clone();
    let age = |state: &mut Value| {
        state["knobs"]["host_greeting"] = json!("x".repeat(300));
        state["ruleset_version"] = json!(12);
        state["content_version"] = json!("campaign-m5.4");
    };
    age(&mut was);
    age(&mut was["checkpoint"]);
    let old = was.to_string();
    let (d, s) = upgraded(&old, &was, (12, "campaign-m5.4"), "greeting");
    let now = serde_json::to_value(s.world()).expect("json");
    assert_eq!(now["knobs"], knobs);
    assert_eq!(now["checkpoint"]["knobs"], knobs);
    assert_eq!(s.world().check_content(), Ok(()));
    std::fs::remove_dir_all(&d).ok();
}

/// A save holding exactly `old`, opened and upgraded.
fn upgraded(
    old: &str,
    was: &Value,
    version: (u32, &str),
    name: &str,
) -> (PathBuf, GameSession<SqliteJournal>) {
    let d = dir(name);
    let path = d.join("save.db");
    let mut s = GameSession::new_campaign(open(&path), common::SEED).expect("campaign");
    s.execute_player(PlayerCommand::Wait)
        .expect("a journal entry");
    let id = s.campaign().id;
    drop(s);
    // The journal of a build this one cannot run: only its head state counts.
    let revision = was["revision"].as_u64().expect("revision");
    let c = open(&path);
    let c = c.connection_for_tests();
    c.execute(
        "UPDATE campaigns SET ruleset_version = ?1, content_version = ?2",
        version,
    )
    .expect("versions");
    let revision = i64::try_from(revision).expect("revision");
    c.execute(
        "INSERT INTO journal_entries (campaign_id, revision, command, state_hash)
         SELECT campaign_id, ?1, command, state_hash FROM journal_entries",
        [revision],
    )
    .expect("journal head");
    c.execute(
        "UPDATE snapshots SET state_json = ?1, state_hash = ?2, revision = ?3 WHERE revision > 0",
        (
            old,
            StateHash::of_bytes(old.as_bytes()).to_string(),
            revision,
        ),
    )
    .expect("snapshot");

    let (s, made) = GameSession::open_upgrading(open(&path), id).expect("upgraded");
    assert_eq!(made.expect("an upgrade").to, current());
    (d, s)
}

#[test]
fn a_save_that_cannot_be_upgraded_is_left_untouched() {
    let d = dir("refused");
    let path = d.join("save.db");
    let (id, old) = old_save(&path);
    let refuse = |steps: &[UpgradeStep]| {
        let before = contents(&path);
        let r = GameSession::open_upgrading_with(open(&path), id, steps).map(|_| ());
        assert_eq!(contents(&path), before);
        assert_eq!(backups(&d), 0);
        match r {
            Err(AppError::Upgrade(e)) => e,
            other => panic!("{other:?}"),
        }
    };

    // No chain of steps leads here (as from an M4 build, or a newer one).
    assert!(matches!(refuse(&[]), UpgradeError::NoPath { .. }));
    assert!(matches!(refuse(&STEPS[..1]), UpgradeError::NoPath { .. }));
    // Steps that lead in a circle end.
    let circle = [
        STEPS[0],
        UpgradeStep {
            from: MIDDLE,
            to: OLD,
            apply: |s| {
                s["player"]["coins"] = json!(0);
                Ok(())
            },
        },
    ];
    assert!(matches!(refuse(&circle), UpgradeError::NoPath { .. }));
    // A step that forgets something leaves a state that does not load.
    let forgets = [
        STEPS[0],
        UpgradeStep {
            apply: |_| Ok(()),
            ..STEPS[1]
        },
    ];
    assert!(matches!(refuse(&forgets), UpgradeError::Invalid(_)));

    // Content that no longer exists.
    let mut gone = old.clone();
    gone["player"]["class"] = json!("astronaut");
    store_state(&path, id, &gone);
    let e = refuse(STEPS);
    assert!(
        matches!(&e, UpgradeError::Invalid(m) if m.contains("astronaut")),
        "{e}"
    );
    // A failing step.
    let mut poor = old.clone();
    poor["player"]
        .as_object_mut()
        .expect("player")
        .remove("coins");
    store_state(&path, id, &poor);
    assert!(matches!(refuse(STEPS), UpgradeError::Step { .. }));
    // A damaged state.
    store_state(&path, id, &old);
    open(&path)
        .connection_for_tests()
        .execute(
            "UPDATE snapshots SET state_json = replace(state_json, 'coins', 'c0ins')",
            [],
        )
        .expect("damage");
    assert_eq!(refuse(STEPS), UpgradeError::Damaged);
    // A state that is behind the journal (M4 builds stored every 20th).
    store_state(&path, id, &old);
    open(&path)
        .connection_for_tests()
        .execute(
            "DELETE FROM snapshots WHERE revision = (SELECT MAX(revision) FROM snapshots)",
            [],
        )
        .expect("behind");
    assert!(matches!(refuse(STEPS), UpgradeError::Incomplete { .. }));
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_current_save_opens_without_an_upgrade() {
    let s = GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), 3).expect("new");
    let id = s.campaign().id;
    assert_eq!(s.store().latest_upgrade(id), Ok(None));
    assert_eq!(s.world().check_content(), Ok(()));
    let d = dir("current");
    let path = d.join("save.db");
    let s = GameSession::new_campaign(open(&path), 3).expect("new");
    let id = s.campaign().id;
    drop(s);
    let (_, made) = GameSession::open_upgrading(open(&path), id).expect("opens");
    assert_eq!(made, None);
    assert_eq!(backups(&d), 0);
    std::fs::remove_dir_all(&d).ok();
}

#[test]
fn a_database_from_before_upgrades_is_migrated() {
    let d = dir("schema");
    let path = d.join("save.db");
    let mut s = GameSession::new_campaign(open(&path), 3).expect("new");
    s.execute_player(PlayerCommand::Wait).expect("wait");
    let hash = s.world().state_hash().expect("hash");
    drop(s);
    open(&path)
        .connection_for_tests()
        .execute_batch("DROP TABLE upgrades; PRAGMA user_version = 2;")
        .expect("schema 2");
    // An earlier backup is never overwritten.
    std::fs::write(path.with_extension("v2.bak"), "mine").expect("write");
    let s = GameSession::open_latest(open(&path))
        .expect("open")
        .expect("campaign");
    assert_eq!(s.world().state_hash().expect("hash"), hash);
    assert_eq!(backups(&d), 2);
    let kept = std::fs::read_to_string(path.with_extension("v2.bak")).expect("read");
    assert_eq!(kept, "mine");
    std::fs::remove_dir_all(&d).ok();
}
