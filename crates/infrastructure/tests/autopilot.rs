//! The scripted player finishes the authored floor offline: every cast
//! member, the clue, the quests handed out in dialogue, the floor's supplies,
//! the exit pass, the boss and the exit (M2 slice 6). No provider call is
//! made; the mock refuses every request.

use std::collections::BTreeMap;

use dungeon404_application::GameSession;
use dungeon404_application::autopilot::{self, AutopilotEnd, Persona, Transition};
use dungeon404_domain::{DomainEvent, QuestPrimitive, QuestStatus, World, content};
use dungeon404_infrastructure::{MockProvider, SqliteJournal};

const SEEDS: u64 = 40;

fn play(seed: u64) -> (AutopilotEnd, GameSession<SqliteJournal>) {
    let mut s =
        GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), seed).expect("campaign");
    let end = autopilot::run(&mut s, &MockProvider, &mut |_| {}).expect("autopilot");
    (end, s)
}

/// `f` for every input, on four threads; a panic in one fails the test.
fn in_parallel<T: Sync, R: Send>(inputs: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let f = &f;
    std::thread::scope(|scope| {
        let workers: Vec<_> = inputs
            .chunks(inputs.len().div_ceil(4))
            .map(|part| scope.spawn(move || part.iter().map(f).collect::<Vec<R>>()))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("a seed failed"))
            .collect()
    })
}

/// XP is left out for kills (they are not part of the budget); everything
/// else paid on a floor, in points, fits its reward budget.
fn rewards_stay_within_budget(s: &GameSession<SqliteJournal>) {
    let value = |t: &str| content::item_template(t).map_or(0, |t| t.value);
    let (mut floor, mut paid) = (0, 0);
    let check = |floor: usize, paid: u32| {
        let f = content::floor(floor).expect("floor");
        assert!(paid <= f.def.reward_budget, "{}: {paid}", f.key);
    };
    for e in s.recent_events(u64::MAX).expect("events") {
        match e {
            DomainEvent::FloorEntered { .. } => {
                check(floor, paid);
                (floor, paid) = (floor + 1, 0);
            }
            DomainEvent::CreditsGained { amount, .. } => paid += amount,
            DomainEvent::QuestCompleted { quest } => {
                paid += s.world().quest(quest).map_or(0, |q| q.reward.xp());
            }
            DomainEvent::ItemBought { item, .. }
            | DomainEvent::LootBoxOpened {
                item: Some(item), ..
            } => paid += value(&item.template),
            _ => {}
        }
    }
    assert!(paid > 0 || floor > 0);
    check(floor, paid);
}

fn boss_alive(w: &World) -> bool {
    w.guarding_boss().is_some()
}

#[test]
fn the_floor_is_finished_through_dialogue_quests_and_the_boss() {
    let mut ends: BTreeMap<String, u32> = BTreeMap::new();
    let seeds: Vec<u64> = (1..=SEEDS).collect();
    let played = in_parallel(&seeds, |&seed| {
        let (end, s) = play(seed);
        let w = s.world();
        // Every quest offered in dialogue was taken and handed in; a
        // negotiation may also have failed on its roll.
        let open: Vec<_> = w
            .quests()
            .filter(|q| match q.primitive {
                QuestPrimitive::Retrieve { .. } | QuestPrimitive::Investigate { .. } => {
                    q.status != QuestStatus::Completed
                }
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
        rewards_stay_within_budget(&s);
        assert_eq!(w.check_content(), Ok(()), "seed {seed}");
        format!("{end:?}")
    });
    for end in played {
        *ends.entry(end).or_default() += 1;
    }
    // Balance guard (deterministic for these seeds): each boss is a real
    // fight but a prepared player usually gets through every floor. Over
    // seeds 1-1000 at campaign-m5.4 (classless, fallback rules between
    // floors, shopping, wearing the best gear found, always fighting the
    // boss) 56% finish four floors as loyal and 50% as a whistleblower; of
    // those who reach each floor, 9%, 10%, 15% and 19% fall there as loyal.
    let wins = ends.get("CampaignCompleted").copied().unwrap_or(0);
    assert!(wins * 100 >= SEEDS as u32 * 45, "{ends:?}");
    assert!(wins < SEEDS as u32, "the boss never wins: {ends:?}");
}

/// Every class can finish the campaign, and its choice replays.
/// Over seeds 1-1000 (loyal / whistleblower, fallback rules) at
/// campaign-m5.4, the finishers are: brawler 65% / 60%, fixer 60% / 55%,
/// grifter 62% / 58%, medic 59% / 55%.
#[test]
fn every_class_gets_through() {
    in_parallel(&content::catalog().classes, |class| {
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
    });
}

/// Every ending can be reached from a new campaign with ordinary commands:
/// the pilot plays all four floors aiming for it, starting a floor again
/// when it dies.
#[test]
fn every_ending_can_be_reached() {
    const FILED: [&str; 3] = [
        "objected_for_all",
        "objected_for_collective",
        "objected_for_audience",
    ];
    let aim = |want, avoid| Persona::Aiming { want, avoid };
    let aims: [(&str, Persona); 5] = [
        ("everyone", aim(&["objected_for_all"], &[])),
        (
            "collective",
            aim(&["notice_to_collective", "objected_for_collective"], &[]),
        ),
        (
            "audience",
            aim(&["notice_to_broadcast", "objected_for_audience"], &[]),
        ),
        ("settled", aim(&["settled"], &FILED)),
        (
            "nothing",
            aim(&[], &[FILED[0], FILED[1], FILED[2], "settled"]),
        ),
    ];
    let known: Vec<&str> = content::catalog()
        .endings
        .ending
        .iter()
        .map(|e| e.key.as_str())
        .collect();
    assert!(known.iter().all(|k| aims.iter().any(|(a, _)| a == k)));
    std::thread::scope(|scope| {
        for (key, persona) in aims {
            scope.spawn(move || {
                let mut s = GameSession::new_campaign(SqliteJournal::in_memory().expect("db"), 414)
                    .expect("campaign");
                loop {
                    let end = autopilot::run_with(
                        &mut s,
                        &MockProvider,
                        persona,
                        &mut |_| {},
                        Transition::Fallback,
                    )
                    .expect("autopilot");
                    if end != AutopilotEnd::PlayerDefeated {
                        assert_eq!(end, AutopilotEnd::CampaignCompleted, "{key}");
                        break;
                    }
                    assert!(s.world().restarts() < 20, "{key}: never gets through");
                    s.restart_floor().expect("restart");
                }
                let finale = s.world().finale().expect("finale");
                assert_eq!(
                    finale.key,
                    key,
                    "{:?}",
                    s.world().flags().collect::<Vec<_>>()
                );
            });
        }
    });
}
