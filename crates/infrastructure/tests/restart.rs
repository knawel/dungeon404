//! Starting a floor again after a defeat, played for real: it is journaled,
//! replays, survives a reload, and the ending counts it (M5 slice 4).

use dungeon404_application::GameSession;
use dungeon404_application::autopilot::{self, AutopilotEnd};
use dungeon404_domain::{DomainEvent, WorldRevision};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

fn play(s: &mut GameSession<SqliteJournal>) -> AutopilotEnd {
    autopilot::run(s, &MockProvider, &mut |_| {}).expect("autopilot")
}

#[test]
fn a_defeated_player_can_go_on_to_the_end() {
    let d = std::env::temp_dir().join(format!("d404-restart-{}", std::process::id()));
    std::fs::remove_dir_all(&d).ok();
    std::fs::create_dir_all(&d).expect("dir");
    // The first seed whose player dies and, with enough tries, finishes.
    let mut finished = 0;
    for seed in 1..=12 {
        let path = d.join(format!("{seed}.db"));
        let open = || SqliteJournal::open(&path).expect("db");
        let mut s = GameSession::new_campaign(open(), seed).expect("campaign");
        let id = s.campaign().id;
        let mut deaths = 0;
        let mut end = play(&mut s);
        while end == AutopilotEnd::PlayerDefeated && deaths < 8 {
            let floor = s.world().floor_index();
            // A reload between dying and starting again changes nothing.
            drop(s);
            s = GameSession::open(open(), id).expect("reopen");
            s.restart_floor().expect("restart");
            deaths += 1;
            assert_eq!(s.world().floor_index(), floor);
            assert_eq!(s.world().restarts(), deaths);
            // What was undone is not shown as history.
            let shown = s.recent_events(40).expect("history");
            assert!(matches!(shown[..], [DomainEvent::FloorRestarted { .. }]));
            end = play(&mut s);
        }
        if deaths == 0 {
            continue;
        }
        let hash = s.world().state_hash().expect("hash");
        drop(s);
        let s = GameSession::open(open(), id).expect("reopen");
        assert_eq!(s.world().state_hash().expect("hash"), hash);
        s.verify_journal().expect("replays");
        if end == AutopilotEnd::CampaignCompleted {
            finished += 1;
            let line = s.world().finale().expect("finale").restarts;
            assert!(line.expect("a line about it").contains("died"));
        }
        assert!(s.world().revision() > WorldRevision::GENESIS);
        if finished == 1 {
            break;
        }
    }
    assert_eq!(finished, 1, "none of these seeds dies and then finishes");
    std::fs::remove_dir_all(&d).ok();
}
