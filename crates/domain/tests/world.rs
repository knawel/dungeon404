use dungeon404_domain::world::limits;
use dungeon404_domain::*;
use proptest::prelude::*;

mod common;

fn mv(dir: Direction) -> Command {
    Command::Player(PlayerCommand::Move { dir })
}

fn rid(s: &str) -> RequestId {
    RequestId::parse(s).expect("valid request id")
}

fn spec(name: &str, archetype: &str, location: u32) -> CharacterSpec {
    CharacterSpec {
        archetype: ArchetypeId::new(archetype),
        tier: Tier::Minor,
        identity: Identity {
            name: name.into(),
            species: "human".into(),
            appearance: "Ink-stained cuffs and a lanyard of expired badges.".into(),
            voice: "clipped, apologetic".into(),
        },
        psychology: Psychology {
            traits: vec!["meticulous".into(), "tired".into()],
            public_motive: "Process every arrival before the shift ends.".into(),
            private_motive: "Find out who signed the acquisition order.".into(),
            short_goal: None,
            long_goal: None,
        },
        faction: Some(FactionId::new(2)),
        location: LocationRef::Id(LocationId::new(location)),
    }
}

fn batch(world: &World, id: &str, commands: Vec<NarrativeCommand>) -> Command {
    Command::Narrative(NarrativeBatch {
        request_id: rid(id),
        base_revision: world.revision(),
        presentation: "The lights flicker in a compliant manner.".into(),
        commands,
    })
}

fn temp(s: &str) -> TempRef {
    TempRef(s.into())
}

fn introduce_clerk(world: &mut World) -> CharacterId {
    let cmd = batch(
        world,
        "intro-1",
        vec![
            NarrativeCommand::IntroduceCharacter {
                temp: temp("@clerk"),
                spec: Box::new(spec("Wendel Ashgrove", "clerk", 1)),
            },
            NarrativeCommand::CommitFact {
                temp: Some(temp("@secret")),
                subject: Some(CharRef::Temp(temp("@clerk"))),
                statement: "Wendel stamped the acquisition order without reading it.".into(),
                visibility: Visibility::Hidden,
                known_by: vec![CharRef::Temp(temp("@clerk"))],
            },
            NarrativeCommand::Dialogue {
                speaker: CharRef::Temp(temp("@clerk")),
                line: "Next. Form 404-B, in triplicate.".into(),
            },
        ],
    );
    let committed = world.execute(&cmd).expect("valid batch");
    committed
        .events
        .iter()
        .find_map(|e| match e {
            DomainEvent::CharacterIntroduced { character, .. } => Some(character.id),
            _ => None,
        })
        .expect("character introduced")
}

#[test]
fn genesis_is_deterministic() {
    let a = World::new_test_campaign(11);
    let b = World::new_test_campaign(11);
    assert_eq!(a.state_hash().ok(), b.state_hash().ok());
    assert_eq!(a.revision(), WorldRevision::GENESIS);
    assert_eq!(a.characters().count(), 1, "one generic enemy from template");
}

#[test]
fn rejected_command_leaves_state_untouched() {
    let mut w = World::new_test_campaign(1);
    let before = w.state_hash().ok();
    // Player starts at (2,2); (2,1) is floor, (2,0) is wall.
    w.execute(&mv(Direction::North)).expect("floor");
    let mid = w.state_hash().ok();
    assert_ne!(before, mid);
    let rev = w.revision();
    assert_eq!(w.execute(&mv(Direction::North)), Err(DomainError::Blocked));
    assert_eq!(w.state_hash().ok(), mid);
    assert_eq!(w.revision(), rev);
}

#[test]
fn doors_open_before_passage() {
    let mut w = World::new_test_campaign(1);
    for _ in 0..5 {
        w.execute(&mv(Direction::East)).expect("lobby floor");
    }
    assert_eq!(w.player().position, Pos::new(7, 2));
    let c = w.execute(&mv(Direction::East)).expect("door");
    assert!(
        c.events
            .contains(&DomainEvent::DoorOpened { at: Pos::new(8, 2) })
    );
    assert_eq!(w.player().position, Pos::new(7, 2));
    w.execute(&mv(Direction::East)).expect("open door");
    assert_eq!(w.player().position, Pos::new(8, 2));
}

#[test]
fn hazards_hurt_without_a_roll() {
    let mut w = World::new_test_campaign(1);
    use Direction::*;
    // (2,2) -> (3,3) -> door (3,4) -> down to (3,6) -> east onto the hazard at (5,6).
    for dir in [South, East, South, South, South, South, East] {
        w.execute(&mv(dir)).expect("legal");
    }
    assert_eq!(w.player().position, Pos::new(4, 6));
    let hp = w.player().hp;
    let c = w.execute(&mv(East)).expect("hazard is walkable");
    assert!(c.events.contains(&DomainEvent::HazardTriggered {
        at: Pos::new(5, 6),
        damage: limits::HAZARD_DAMAGE,
    }));
    assert_eq!(w.player().hp, hp - limits::HAZARD_DAMAGE);
}

#[test]
fn pathfinding_reaches_characters_on_generated_floors() {
    for seed in 0..30 {
        let mut w = common::prepared_campaign(seed);
        for _ in 0..200 {
            let target = w.characters().next().expect("drone").position;
            let Some(dir) = w.step_toward_adjacent(target) else {
                break;
            };
            if w.execute(&mv(dir)).is_err() || w.player().is_defeated() {
                break;
            }
        }
        let drone = w.characters().next().expect("drone").position;
        assert!(
            w.player().position.is_adjacent(drone) || w.player().is_defeated(),
            "seed {seed}"
        );
    }
}

#[test]
fn narrative_batch_allocates_ids_and_resolves_temps() {
    let mut w = World::new_test_campaign(3);
    let id = introduce_clerk(&mut w);
    let clerk = w.character(id).expect("committed");
    assert_eq!(clerk.tier, Tier::Minor);
    assert_eq!(clerk.mechanics.max_hp, 10, "stats come from the archetype");
    let fact = w.facts().next().expect("fact");
    assert_eq!(fact.subject, Some(id));
    assert!(fact.known_by.contains(&id));
    assert!(
        !w.player_knows(fact.id),
        "hidden facts are not player knowledge"
    );
    assert!(w.is_request_committed(&rid("intro-1")));
}

#[test]
fn stale_and_duplicate_batches_are_rejected() {
    let mut w = World::new_test_campaign(3);
    let stale = batch(&w, "late", vec![]);
    w.execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
    assert!(matches!(
        w.execute(&stale),
        Err(DomainError::StaleRevision { .. })
    ));

    introduce_clerk(&mut w);
    let again = batch(&w, "intro-1", vec![]);
    assert_eq!(
        w.execute(&again),
        Err(DomainError::DuplicateRequest(rid("intro-1")))
    );
}

#[test]
fn invalid_command_rolls_back_whole_batch() {
    let mut w = World::new_test_campaign(3);
    let before = w.state_hash().ok();
    let cmd = batch(
        &w,
        "bad",
        vec![
            NarrativeCommand::IntroduceCharacter {
                temp: temp("@a"),
                spec: Box::new(spec("Ok Person", "clerk", 1)),
            },
            NarrativeCommand::Dialogue {
                speaker: CharRef::Temp(temp("@missing")),
                line: "Hello".into(),
            },
        ],
    );
    assert!(matches!(
        w.execute(&cmd),
        Err(DomainError::UnresolvedRef(_))
    ));
    assert_eq!(w.state_hash().ok(), before);
    assert_eq!(w.characters().count(), 1);
}

#[test]
fn narrative_cannot_introduce_generic_or_unknown_archetypes() {
    let mut w = World::new_test_campaign(3);
    for (arch, tier) in [
        ("maintenance_drone", Tier::Minor),
        ("dragon", Tier::Minor),
        ("clerk", Tier::Central),
    ] {
        let mut s = spec("Someone", arch, 1);
        s.tier = tier;
        let cmd = batch(
            &w,
            "x",
            vec![NarrativeCommand::IntroduceCharacter {
                temp: temp("@x"),
                spec: Box::new(s),
            }],
        );
        assert!(
            matches!(w.execute(&cmd), Err(DomainError::InvalidNarrative(_))),
            "{arch}"
        );
    }
}

#[test]
fn names_are_unique_and_text_is_clean() {
    let mut w = World::new_test_campaign(3);
    introduce_clerk(&mut w);
    let dup = batch(
        &w,
        "dup",
        vec![NarrativeCommand::IntroduceCharacter {
            temp: temp("@b"),
            spec: Box::new(spec("wendel ashgrove", "guard", 4)),
        }],
    );
    assert!(matches!(
        w.execute(&dup),
        Err(DomainError::InvalidNarrative(_))
    ));

    let mut evil = batch(&w, "evil", vec![]);
    if let Command::Narrative(b) = &mut evil {
        b.presentation = "\u{1b}[2Jgotcha".into();
    }
    assert!(matches!(
        w.execute(&evil),
        Err(DomainError::InvalidNarrative(_))
    ));
}

#[test]
fn thread_budget_is_enforced() {
    let mut w = World::new_test_campaign(3);
    let open = |n: &str| NarrativeCommand::OpenThread {
        temp: None,
        stakes: format!("Stakes {n}"),
    };
    let cmd = batch(&w, "t", vec![open("a"), open("b"), open("c")]);
    assert!(matches!(
        w.execute(&cmd),
        Err(DomainError::InvalidNarrative(_))
    ));
    let cmd = batch(&w, "t", vec![open("a"), open("b")]);
    w.execute(&cmd).expect("two threads allowed");
    assert_eq!(w.open_thread_count(), limits::MAX_OPEN_THREADS);
}

#[test]
fn relationships_are_directional_and_bounded() {
    let mut w = World::new_test_campaign(3);
    let id = introduce_clerk(&mut w);
    let adjust = |w: &World, req: &str, delta: i8| {
        batch(
            w,
            req,
            vec![NarrativeCommand::AdjustRelationship {
                from: PartyRef::Character(CharRef::Id(id)),
                to: PartyRef::Player,
                delta,
            }],
        )
    };
    let c = adjust(&w, "r1", 3);
    w.execute(&c).expect("bounded delta");
    assert_eq!(w.relationship(Party::Character(id), Party::Player), 3);
    assert_eq!(w.relationship(Party::Player, Party::Character(id)), 0);
    let c = adjust(&w, "r2", 9);
    assert!(matches!(
        w.execute(&c),
        Err(DomainError::InvalidNarrative(_))
    ));
}

#[test]
fn talking_counts_interactions() {
    let mut w = World::new_test_campaign(3);
    let id = introduce_clerk(&mut w);
    let pos = w.character(id).expect("clerk").position;
    // Clerk is placed at the first free lobby cell (1,1); player is at (2,2).
    assert_eq!(pos, Pos::new(1, 1));
    let talk = Command::Player(PlayerCommand::Talk { target: id });
    assert_eq!(w.execute(&talk), Err(DomainError::NotAdjacent(id)));
    w.execute(&mv(Direction::North)).expect("move to (2,1)");
    let c = w.execute(&talk).expect("adjacent");
    assert!(
        c.events
            .contains(&DomainEvent::ConversationStarted { with: id })
    );
    assert_eq!(w.character(id).map(|c| c.interactions), Some(1));
}

/// Walk to the archive and fight the drone. Returns true if it died.
fn fight_drone(w: &mut World) -> bool {
    let drone = CharacterId::new(1);
    let path = [Direction::East; 7];
    for dir in path {
        if w.execute(&mv(dir)).is_err() {
            break;
        }
    }
    for _ in 0..200 {
        let Some(d) = w.character(drone) else {
            return false;
        };
        if !d.is_alive() {
            return true;
        }
        if w.player().is_defeated() {
            return false;
        }
        let p = w.player().position;
        let dir = Direction::ALL
            .into_iter()
            .find(|dir| p.step(*dir) == Some(d.position));
        let cmd = match dir {
            Some(dir) => mv(dir),
            None => Command::Player(PlayerCommand::Wait),
        };
        if w.execute(&cmd).is_err() {
            return false;
        }
    }
    false
}

#[test]
fn death_is_canonical() {
    let mut killed = false;
    for seed in 1..=10 {
        let mut w = World::new_test_campaign(seed);
        if !fight_drone(&mut w) {
            continue;
        }
        killed = true;
        let drone = CharacterId::new(1);
        assert_eq!(
            w.character(drone).map(|c| c.status),
            Some(LifecycleStatus::Dead)
        );
        let speak = batch(
            &w,
            "ghost",
            vec![NarrativeCommand::Dialogue {
                speaker: CharRef::Id(drone),
                line: "Beep.".into(),
            }],
        );
        assert_eq!(w.execute(&speak), Err(DomainError::NotAlive(drone)));
        break;
    }
    assert!(killed, "some seed should let the player defeat the drone");
}

#[test]
fn snapshot_round_trip_resumes_identically() {
    let mut a = World::new_test_campaign(9);
    introduce_clerk(&mut a);
    for _ in 0..3 {
        a.execute(&Command::Player(PlayerCommand::Wait))
            .expect("wait");
    }
    let json = serde_json::to_string(&a).expect("serialize");
    let mut b: World = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(a.state_hash().ok(), b.state_hash().ok());
    fight_drone(&mut a);
    fight_drone(&mut b);
    assert_eq!(a, b);
}

fn arb_command() -> impl Strategy<Value = Command> {
    prop_oneof![
        Just(Command::Player(PlayerCommand::Wait)),
        prop::sample::select(Direction::ALL.to_vec()).prop_map(mv),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn replay_is_equivalent(seed in any::<u64>(), cmds in prop::collection::vec(arb_command(), 0..80)) {
        let mut a = World::new_campaign(seed).expect("generated floor");
        let mut journal = Vec::new();
        for c in &cmds {
            let before = a.state_hash().ok();
            let rev = a.revision();
            match a.execute(c) {
                Ok(committed) => {
                    prop_assert_eq!(committed.revision.get(), rev.get() + 1);
                    journal.push((c.clone(), committed.events));
                }
                Err(_) => {
                    prop_assert_eq!(a.state_hash().ok(), before);
                    prop_assert_eq!(a.revision(), rev);
                }
            }
            prop_assert!(a.player().hp <= a.player().max_hp);
            for ch in a.characters() {
                prop_assert!(ch.mechanics.hp <= ch.mechanics.max_hp);
                prop_assert_eq!(ch.is_alive(), ch.mechanics.hp > 0);
            }
        }
        // Replay only the accepted commands: identical events and state.
        let mut b = World::new_campaign(seed).expect("generated floor");
        for (c, events) in &journal {
            let replayed = b.execute(c).map(|c| c.events).ok();
            prop_assert_eq!(replayed.as_ref(), Some(events));
        }
        prop_assert_eq!(a.state_hash().ok(), b.state_hash().ok());
    }
}
