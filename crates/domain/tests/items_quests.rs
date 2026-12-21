//! Slice 2 rules: items, inventory, XP, exit condition, retrieve quests.

use dungeon404_domain::content;
use dungeon404_domain::*;

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

/// Kill an adjacent hostile first, then step toward `target` (onto it, or next to it).
fn goto(w: &mut World, target: Pos, adjacent: bool) {
    for _ in 0..400 {
        let me = w.player().position;
        if let Some(dir) = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        }) {
            act(w, PlayerCommand::Move { dir }).expect("attack");
            continue;
        }
        let step = if adjacent {
            w.step_toward_adjacent(target)
        } else {
            w.step_toward(target)
        };
        let Some(dir) = step else { return };
        act(w, PlayerCommand::Move { dir }).expect("step");
        assert!(!w.player().is_defeated(), "player died on the way");
    }
    panic!("never arrived");
}

fn item_pos(w: &World, template: &str) -> Pos {
    w.items()
        .find_map(|i| match i.location {
            ItemLocation::Floor { at } if i.template == template => Some(at),
            _ => None,
        })
        .expect("item on floor")
}

fn exit_pos(w: &World) -> Pos {
    let m = w.map();
    (0..m.height())
        .flat_map(|y| (0..m.width()).map(move |x| Pos::new(x, y)))
        .find(|p| m.tile(*p) == map::Tile::Exit)
        .expect("exit")
}

fn introduce_with_quest(w: &mut World, reward: RewardTier, location: LocationId) -> Committed {
    let cmd = Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse(&format!("q{}", w.revision().get())).expect("id"),
        base_revision: w.revision(),
        presentation: "A clerk waves a form.".into(),
        commands: vec![
            NarrativeCommand::IntroduceCharacter {
                temp: TempRef("@c".into()),
                spec: Box::new(CharacterSpec {
                    archetype: ArchetypeId::new("clerk"),
                    tier: Tier::Minor,
                    identity: Identity {
                        name: format!("Clerk {}", w.revision().get()),
                        species: "human".into(),
                        appearance: "Tidy.".into(),
                        voice: "dry".into(),
                    },
                    psychology: Psychology {
                        traits: vec!["exact".into(), "weary".into()],
                        public_motive: "Order.".into(),
                        private_motive: "Leave.".into(),
                        short_goal: None,
                        long_goal: None,
                    },
                    faction: None,
                    location: LocationRef::Id(LocationId::new(1)),
                }),
            },
            NarrativeCommand::OfferQuest {
                temp: Some(TempRef("@q".into())),
                giver: CharRef::Temp(TempRef("@c".into())),
                item_template: "sealed_report".into(),
                location: LocationRef::Id(location),
                reward,
            },
        ],
    });
    w.execute(&cmd).expect("quest batch")
}

#[test]
fn genesis_places_pass_and_items_outside_lobby() {
    for seed in 0..20 {
        let w = World::new_campaign(seed).expect("floor");
        assert_eq!(w.items().count(), 1 + content::floor().genesis_items.len());
        assert!(w.items().any(|i| i.template == content::floor().exit_pass));
        for i in w.items() {
            let ItemLocation::Floor { at } = i.location else {
                panic!("item not on floor")
            };
            let loc = w.map().location_at(at).expect("in a room");
            assert!(!matches!(
                loc.affordance,
                map::Affordance::Lobby | map::Affordance::Checkpoint
            ));
        }
    }
}

#[test]
fn exit_requires_the_pass() {
    let mut w = World::new_test_campaign(2);
    assert_eq!(
        act(&mut w, PlayerCommand::Descend),
        Err(DomainError::NotOnExit)
    );
    let exit = exit_pos(&w);
    goto(&mut w, exit, false);
    assert!(matches!(
        act(&mut w, PlayerCommand::Descend),
        Err(DomainError::ExitLocked(_))
    ));
    let pass = item_pos(&w, &content::floor().exit_pass);
    goto(&mut w, pass, false);
    act(&mut w, PlayerCommand::PickUp).expect("pick up pass");
    assert!(w.exit_unlocked());
    goto(&mut w, exit, false);
    let c = act(&mut w, PlayerCommand::Descend).expect("leave");
    assert!(c.events.contains(&DomainEvent::FloorCompleted));
    assert!(w.is_floor_completed());
    assert_eq!(
        act(&mut w, PlayerCommand::Wait),
        Err(DomainError::FloorCompleted)
    );
}

#[test]
fn inventory_pickup_drop_use_and_capacity() {
    let mut w = World::new_test_campaign(3);
    assert_eq!(
        act(&mut w, PlayerCommand::PickUp),
        Err(DomainError::NothingHere)
    );
    let ration = item_pos(&w, "ration_bar");
    goto(&mut w, ration, false);
    act(&mut w, PlayerCommand::PickUp).expect("pick up");
    let id = w.inventory().next().expect("carried").id;
    // Full health: using it heals 0 but consumes it.
    let c = act(&mut w, PlayerCommand::Use { item: id }).expect("use");
    assert!(c.events.contains(&DomainEvent::ItemUsed {
        item: id,
        healed: 0
    }));
    assert!(w.item(id).is_none());
    assert_eq!(
        act(&mut w, PlayerCommand::Use { item: id }),
        Err(DomainError::NotCarried(id))
    );

    let mug = item_pos(&w, "complimentary_mug");
    goto(&mut w, mug, false);
    act(&mut w, PlayerCommand::PickUp).expect("pick up");
    let mug_id = w.inventory().next().expect("mug").id;
    assert_eq!(
        act(&mut w, PlayerCommand::Use { item: mug_id }),
        Err(DomainError::NotUsable)
    );
    act(&mut w, PlayerCommand::Drop { item: mug_id }).expect("drop");
    assert_eq!(w.items_at(w.player().position).count(), 1);
    assert_eq!(w.inventory().count(), 0);
}

#[test]
fn retrieve_quest_completes_and_awards_xp() {
    let mut w = World::new_test_campaign(4);
    let archive = w
        .map()
        .location_by_affordance(map::Affordance::Archive)
        .expect("archive")
        .id;
    let c = introduce_with_quest(&mut w, RewardTier::Standard, archive);
    let (quest, item) = c
        .events
        .iter()
        .find_map(|e| match e {
            DomainEvent::QuestOffered { quest, item } => Some((quest.clone(), item.clone())),
            _ => None,
        })
        .expect("offered");
    let ItemLocation::Floor { at } = item.location else {
        panic!("placed on floor")
    };
    assert_eq!(w.map().location_at(at).map(|l| l.id), Some(archive));

    // A second quest from the same giver is refused.
    let again = Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse("again").expect("id"),
        base_revision: w.revision(),
        presentation: String::new(),
        commands: vec![NarrativeCommand::OfferQuest {
            temp: None,
            giver: CharRef::Id(quest.giver),
            item_template: "audit_ledger".into(),
            location: LocationRef::Id(archive),
            reward: RewardTier::Minor,
        }],
    });
    assert!(matches!(
        w.execute(&again),
        Err(DomainError::InvalidNarrative(_))
    ));

    goto(&mut w, at, false);
    act(&mut w, PlayerCommand::PickUp).expect("pick up report");
    let giver_pos = w.character(quest.giver).expect("giver").position;
    goto(&mut w, giver_pos, true);
    let xp_before = w.player().xp;
    let c = act(
        &mut w,
        PlayerCommand::Give {
            item: item.id,
            to: quest.giver,
        },
    )
    .expect("give");
    assert!(
        c.events
            .contains(&DomainEvent::QuestCompleted { quest: quest.id })
    );
    assert_eq!(w.player().xp, xp_before + RewardTier::Standard.xp());
    assert_eq!(
        w.quest(quest.id).map(|q| q.status),
        Some(QuestStatus::Completed)
    );
    assert_eq!(
        w.item(item.id).map(|i| i.location),
        Some(ItemLocation::Character { id: quest.giver })
    );
}

#[test]
fn quest_rules_reject_bad_offers() {
    let mut w = World::new_test_campaign(5);
    let archive = LocationId::new(2);
    let batch = |w: &World, id: &str, template: &str, giver: CharRef, reward| {
        Command::Narrative(NarrativeBatch {
            request_id: RequestId::parse(id).expect("id"),
            base_revision: w.revision(),
            presentation: String::new(),
            commands: vec![NarrativeCommand::OfferQuest {
                temp: None,
                giver,
                item_template: template.into(),
                location: LocationRef::Id(archive),
                reward,
            }],
        })
    };
    // Generic enemies cannot give quests.
    let drone = CharRef::Id(CharacterId::new(1));
    let c = batch(&w, "a", "sealed_report", drone, RewardTier::Minor);
    assert!(matches!(
        w.execute(&c),
        Err(DomainError::InvalidNarrative(_))
    ));
    // Budget: three major quests exceed the floor budget.
    for _ in 0..2 {
        introduce_with_quest(&mut w, RewardTier::Major, archive);
    }
    assert_eq!(2 * RewardTier::Major.xp(), content::floor().reward_budget);
    let cmd = Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse("over").expect("id"),
        base_revision: w.revision(),
        presentation: String::new(),
        commands: vec![NarrativeCommand::OfferQuest {
            temp: None,
            giver: CharRef::Id(CharacterId::new(2)),
            item_template: "sealed_report".into(),
            location: LocationRef::Id(archive),
            reward: RewardTier::Minor,
        }],
    });
    assert!(matches!(
        w.execute(&cmd),
        Err(DomainError::InvalidNarrative(_))
    ));
    // Non-quest items cannot be targets.
    let c = batch(
        &w,
        "b",
        &content::floor().exit_pass,
        CharRef::Id(CharacterId::new(2)),
        RewardTier::Minor,
    );
    assert!(matches!(
        w.execute(&c),
        Err(DomainError::InvalidNarrative(_))
    ));
}

#[test]
fn defeating_an_enemy_awards_xp() {
    for seed in 1..=10 {
        let mut w = World::new_test_campaign(seed);
        let drone = CharacterId::new(1);
        for _ in 0..200 {
            let Some(d) = w.character(drone).filter(|d| d.is_alive()) else {
                break;
            };
            if w.player().is_defeated() {
                break;
            }
            let me = w.player().position;
            let dir = Direction::ALL
                .into_iter()
                .find(|dir| me.step(*dir) == Some(d.position))
                .or_else(|| w.step_toward_adjacent(d.position));
            let cmd = dir.map_or(PlayerCommand::Wait, |dir| PlayerCommand::Move { dir });
            act(&mut w, cmd).expect("legal");
        }
        if w.character(drone).is_some_and(|d| !d.is_alive()) {
            assert_eq!(w.player().xp, 15);
            return;
        }
    }
    panic!("no seed killed the drone");
}
