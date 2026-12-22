//! The scripted player finishes the authored floor offline: every cast
//! member, the clue, the quests handed out in dialogue, the floor's supplies,
//! the exit pass, the boss and the exit (M2 slice 6). No provider call is
//! made; the mock refuses every request.

use std::collections::BTreeMap;

use dungeon404_application::GameSession;
use dungeon404_application::autopilot::{self, AutopilotEnd};
use dungeon404_domain::{QuestPrimitive, QuestStatus, World};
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
        // Every quest offered in dialogue was taken and handed in; a
        // negotiation may also have failed on its roll.
        let open: Vec<_> = w
            .quests()
            .filter(|q| match q.primitive {
                QuestPrimitive::Retrieve { .. } => q.status != QuestStatus::Completed,
                QuestPrimitive::Negotiate { .. } => {
                    !matches!(q.status, QuestStatus::Completed | QuestStatus::Failed)
                }
            })
            .map(|q| (q.key.clone(), q.status))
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
    // seeds 1-200 at campaign-m4.3 (classless, loyal, fallback rules between
    // floors, wearing the best gear found, bosses using their skills): 161
    // finish, 12 fall on floor 1 and 27 on floor 2. As a whistleblower:
    // 143, 12 and 45.
    let wins = ends.get("CampaignCompleted").copied().unwrap_or(0);
    assert!(wins * 10 >= SEEDS as u32 * 7, "{ends:?}");
    assert!(wins < SEEDS as u32, "the boss never wins: {ends:?}");
}

/// Every class can finish the campaign, and its choice replays.
/// Over seeds 1-200 (loyal / whistleblower, fallback rules) at
/// campaign-m4.3, using their skills, the finishers are: brawler 183 / 172,
/// fixer 154 / 143, grifter 178 / 157, medic 178 / 170; classless 161 / 143.
#[test]
fn every_class_gets_through() {
    for class in &dungeon404_domain::content::catalog().classes {
        let mut wins = 0;
        for seed in 1..=10 {
            let mut s = GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed)
                .expect("campaign");
            s.execute_player(dungeon404_domain::PlayerCommand::ChooseClass {
                class: class.key.clone(),
            })
            .expect("class");
            let end = autopilot::run(&mut s, &MockProvider, &mut |_| {}).expect("autopilot");
            assert!(
                !matches!(end, AutopilotEnd::Stuck(_)),
                "{} seed {seed}: {end:?}",
                class.key
            );
            assert_eq!(s.world().player().class.as_ref(), Some(&class.key));
            s.verify_journal().expect("replays without a provider");
            wins += u32::from(end == AutopilotEnd::CampaignCompleted);
        }
        // A guard against a broken class, not a balance measure (ten
        // seeds is too few; the sweep above is the measure).
        assert!(wins >= 5, "{}: {wins} of 10", class.key);
    }
}
