//! Items, inventory, XP, exit condition, retrieve quests.

use dungeon404_domain::content;
use dungeon404_domain::*;

mod common;
use common::{campaign, cast, goto, say, talk_to};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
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

#[test]
fn genesis_places_pass_and_items_outside_lobby() {
    for seed in 0..20 {
        let w = campaign(seed);
        let floor = content::floor();
        let genesis: Vec<&Item> = w
            .items()
            .filter(|i| i.template == floor.exit_pass || floor.genesis_items.contains(&i.template))
            .collect();
        assert_eq!(genesis.len(), 1 + floor.genesis_items.len());
        for i in genesis {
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

fn offer(w: &World, id: &str, template: &str, giver: CharacterId, reward: RewardTier) -> Command {
    let archive = w
        .map()
        .location_by_affordance(map::Affordance::Archive)
        .expect("archive")
        .id;
    common::batch(
        w,
        id,
        vec![NarrativeCommand::OfferQuest {
            temp: None,
            giver: CharRef::Id(giver),
            item_template: template.into(),
            location: LocationRef::Id(archive),
            reward,
        }],
    )
}

#[test]
fn retrieve_quest_completes_and_awards_xp() {
    let mut w = campaign(4);
    let quest = w.quest_by_key("ledger").expect("main quest").clone();
    let QuestPrimitive::Retrieve { item, location } = quest.primitive.clone();
    let at = match w.item(item).map(|i| i.location) {
        Some(ItemLocation::Floor { at }) => at,
        other => panic!("ledger not on the floor: {other:?}"),
    };
    assert_eq!(w.map().location_at(at).map(|l| l.id), Some(location));

    // Handing over the ledger does nothing until the clerk asks for it.
    talk_to(&mut w, "clerk");
    say(&mut w, "What kind of favour?");
    let c = say(&mut w, "Fine.");
    assert!(
        c.events
            .contains(&DomainEvent::QuestStarted { quest: quest.id })
    );
    assert!(w.conversation().is_none());

    // A second quest from the same giver is refused.
    let again = offer(&w, "again", "sealed_report", quest.giver, RewardTier::Minor);
    assert!(matches!(
        w.execute(&again),
        Err(DomainError::InvalidNarrative(_))
    ));

    goto(&mut w, at, false);
    act(&mut w, PlayerCommand::PickUp).expect("pick up ledger");
    let giver_pos = w.character(quest.giver).expect("giver").position;
    goto(&mut w, giver_pos, true);
    let xp_before = w.player().xp;
    let c = act(
        &mut w,
        PlayerCommand::Give {
            item,
            to: quest.giver,
        },
    )
    .expect("give");
    assert!(
        c.events
            .contains(&DomainEvent::QuestCompleted { quest: quest.id })
    );
    assert_eq!(w.player().xp, xp_before + quest.reward.xp());
    assert_eq!(
        w.quest(quest.id).map(|q| q.status),
        Some(QuestStatus::Completed)
    );
    assert_eq!(
        w.item(item).map(|i| i.location),
        Some(ItemLocation::Character { id: quest.giver })
    );
}

#[test]
fn quest_rules_reject_bad_offers() {
    let mut w = campaign(5);
    let rejected =
        |w: &mut World, c: Command| matches!(w.execute(&c), Err(DomainError::InvalidNarrative(_)));
    // Generic enemies and the boss cannot give quests.
    let drone = CharacterId::new(1);
    let c = offer(&w, "a", "sealed_report", drone, RewardTier::Minor);
    assert!(rejected(&mut w, c));
    let boss = cast(&w, &content::floor().boss.key);
    let c = offer(&w, "b", "sealed_report", boss, RewardTier::Minor);
    assert!(rejected(&mut w, c));
    // Non-quest items cannot be targets.
    let broker = cast(&w, "broker");
    let c = offer(
        &w,
        "c",
        &content::floor().exit_pass,
        broker,
        RewardTier::Minor,
    );
    assert!(rejected(&mut w, c));
    // Budget: the authored quests reserve 35 of 100 XP even before they are
    // handed out; a major quest fits once, a second does not.
    let c = offer(&w, "d", "sealed_report", broker, RewardTier::Major);
    w.execute(&c).expect("within budget");
    let guard = cast(&w, "guard");
    let c = offer(&w, "e", "signed_waiver", guard, RewardTier::Major);
    assert!(rejected(&mut w, c));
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
