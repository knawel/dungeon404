//! The scripted player finishes the authored floor offline: every cast
//! member, the clue, the quests handed out in dialogue, the floor's supplies,
//! the exit pass, the boss and the exit (M2 slice 6). No provider call is
//! made; the mock refuses every request.

use std::collections::BTreeMap;

use dungeon404_application::GameSession;
use dungeon404_application::autopilot::{self, AutopilotEnd};
use dungeon404_domain::{QuestStatus, World};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

const SEEDS: u64 = 40;

fn play(seed: u64) -> (AutopilotEnd, GameSession<SqliteJournal>) {
    let mut s =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign");
    let end = autopilot::run(&mut s, &MockProvider, &mut |_| {}).expect("autopilot");
    (end, s)
}

fn boss_alive(w: &World) -> bool {
    w.guarding_boss().is_some()
}

#[test]
fn the_floor_is_finished_through_dialogue_quests_and_the_boss() {
    let mut ends: BTreeMap<String, u32> = BTreeMap::new();
    for seed in 1..=SEEDS {
        let (end, s) = play(seed);
        let w = s.world();
        // Every quest offered in dialogue was taken and handed in.
        let open: Vec<_> = w
            .quests()
            .filter(|q| q.status != QuestStatus::Completed)
            .map(|q| q.id)
            .collect();
        match end {
            AutopilotEnd::CampaignCompleted => {
                assert!(!boss_alive(w), "seed {seed}: left with the boss alive");
                assert!(open.is_empty(), "seed {seed}: quests left {open:?}");
            }
            // The only fight that can kill a prepared player is the boss.
            AutopilotEnd::PlayerDefeated => {
                assert!(boss_alive(w), "seed {seed}: died away from the boss");
            }
            AutopilotEnd::Stuck(why) => panic!("seed {seed}: stuck ({why})"),
            AutopilotEnd::BetweenFloors => unreachable!("run never stops between floors"),
        }
        s.verify_journal().expect("replays without a provider");
        *ends.entry(format!("{end:?}")).or_default() += 1;
    }
    // Balance guard (deterministic for these seeds): each boss is a real
    // fight but a prepared player usually gets through both floors. Over
    // seeds 1-200 at campaign-m4.1 (loyal, fallback rules between floors,
    // wearing the best gear found): 168 finish, 17 fall on floor 1 and 15
    // on floor 2. As a whistleblower: 149, 17 and 34.
    let wins = ends.get("CampaignCompleted").copied().unwrap_or(0);
    assert!(wins * 10 >= SEEDS as u32 * 7, "{ends:?}");
    assert!(wins < SEEDS as u32, "the boss never wins: {ends:?}");
}
