//! M4 slice 5: credits, achievements, the sponsor shop and the loot box.

use dungeon404_domain::content::{self, KnobSet};
use dungeon404_domain::*;

mod common;
use common::{campaign, kept_prisks_secret, reported_prisk};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

fn enter(w: &mut World) {
    w.execute(&Command::EnterFloor(FloorEntry {
        floor: "showroom".into(),
        knobs: KnobSet::defaults(),
        source: AdjustmentSource::Defaults,
        recap: None,
    }))
    .expect("enter floor 2");
}

/// Floor 2's intermission, with `credits` to spend.
fn at_the_stand(credits: u32) -> World {
    let mut w = kept_prisks_secret();
    enter(&mut w);
    let mut v = serde_json::to_value(&w).expect("json");
    v["player"]["credits"] = credits.into();
    serde_json::from_value(v).expect("world")
}

fn offer(item: &str) -> (u8, u32) {
    let shop = content::floor(1)
        .and_then(|f| f.def.shop.as_ref())
        .expect("shop");
    (0u8..)
        .zip(&shop.offers)
        .find(|(_, o)| o.item == item)
        .map(|(n, o)| (n, o.price))
        .expect("offer")
}

#[test]
fn quests_and_the_boss_pay_and_achievements_come_on_leaving() {
    let w = kept_prisks_secret();
    assert!(w.has_achievement("discretion_advised"));
    assert!(!w.has_achievement("whistle_on_a_chain"));
    let rules = content::rules().credits;
    let boss = content::archetype("intake_supervisor")
        .expect("boss")
        .credits;
    assert!(w.player().credits >= rules.quest_standard + boss + 10);
    assert!(w.player().credits <= content::first_floor().def.reward_budget);

    // Failing the quest pays nothing for it, but earns its own achievement.
    let told = reported_prisk();
    assert!(told.has_achievement("whistle_on_a_chain"));
    assert!(!told.has_achievement("discretion_advised"));
    // Credits and achievements carry over.
    let (before, mut w) = (w.player().credits, w);
    enter(&mut w);
    assert_eq!(w.player().credits, before);
    assert!(w.has_achievement("discretion_advised"));
}

#[test]
fn the_shop_sells_one_of_each_until_the_first_turn() {
    let (kit, price) = offer("first_aid_kit");
    let mut w = at_the_stand(price + 5);
    let turn = w.turn();
    let carried = w.inventory().count();
    act(&mut w, PlayerCommand::Buy { offer: kit }).expect("buy");
    assert_eq!(w.player().credits, 5);
    assert_eq!(w.inventory().count(), carried + 1);
    assert_eq!(w.turn(), turn, "shopping takes no game time");
    let before = w.state_hash().expect("hash");
    assert_eq!(
        act(&mut w, PlayerCommand::Buy { offer: kit }),
        Err(DomainError::SoldOut)
    );
    let (bat, price) = offer("autographed_bat");
    assert_eq!(
        act(&mut w, PlayerCommand::Buy { offer: bat }),
        Err(DomainError::NotEnoughCredits { price, credits: 5 })
    );
    assert_eq!(
        act(&mut w, PlayerCommand::Buy { offer: 200 }),
        Err(DomainError::NoSuchOffer(200))
    );
    assert_eq!(w.state_hash().expect("hash"), before);

    act(&mut w, PlayerCommand::Wait).expect("wait");
    assert!(w.intermission().is_none());
    for c in [PlayerCommand::Buy { offer: 1 }, PlayerCommand::OpenLootBox] {
        assert_eq!(act(&mut w, c), Err(DomainError::IntermissionOver));
    }
    // No stand before the first floor, or before leaving it.
    let mut fresh = campaign(4);
    assert_eq!(
        act(&mut fresh, PlayerCommand::OpenLootBox),
        Err(DomainError::IntermissionOver)
    );
    let mut done = kept_prisks_secret();
    assert_eq!(
        act(&mut done, PlayerCommand::OpenLootBox),
        Err(DomainError::FloorCompleted)
    );
}

#[test]
fn the_shown_odds_are_the_rolled_odds() {
    let b = content::floor(1)
        .and_then(|f| f.def.loot_box.as_ref())
        .expect("box");
    for e in &b.entries {
        let faces = (1..=100u8).filter(|r| b.prize(*r) == Some(e)).count();
        assert_eq!(faces, usize::from(e.chance));
    }
}

#[test]
fn the_loot_box_opens_once_and_deterministically() {
    let w = at_the_stand(0);
    let (mut a, mut b) = (w.clone(), w);
    let c = act(&mut a, PlayerCommand::OpenLootBox).expect("open");
    assert_eq!(act(&mut b, PlayerCommand::OpenLootBox).expect("open"), c);
    let Some(DomainEvent::LootBoxOpened { roll, item }) = c.events.first() else {
        panic!("{:?}", c.events)
    };
    let prize = content::floor(1)
        .and_then(|f| f.def.loot_box.as_ref())
        .and_then(|b| b.prize(*roll))
        .expect("prize");
    assert_eq!(item.as_ref().map(|i| &i.template), prize.item.as_ref());
    assert_eq!(a.player().credits, prize.credits);
    assert_eq!(
        act(&mut a, PlayerCommand::OpenLootBox),
        Err(DomainError::NoLootBox)
    );
}

#[test]
fn full_pockets_refuse_a_purchase_but_never_lose_a_prize() {
    let mut w = at_the_stand(500);
    // Fill the pockets by copying a carried item.
    let mut v = serde_json::to_value(&w).expect("json");
    let mut item = serde_json::to_value(w.inventory().next().expect("carried")).expect("json");
    item["equipped"] = false.into();
    let missing = content::rules().limits.inventory_capacity - w.inventory().count();
    for n in 0..missing {
        let id = 9000 + n;
        item["id"] = id.into();
        v["items"][id.to_string()] = item.clone();
    }
    // Roll until the box holds an item: try other loot streams.
    for seed in 0..50u64 {
        v["rng_loot"]["seed"] = seed.into();
        w = serde_json::from_value(v.clone()).expect("world");
        assert_eq!(
            act(&mut w, PlayerCommand::Buy { offer: 0 }),
            Err(DomainError::InventoryFull)
        );
        let c = act(&mut w, PlayerCommand::OpenLootBox).expect("open");
        if let Some(DomainEvent::LootBoxOpened { item: Some(i), .. }) = c.events.first() {
            let at = w.player().position;
            assert_eq!(i.location, ItemLocation::Floor { at });
            assert!(w.items_at(at).any(|x| x.id == i.id));
            return;
        }
    }
    panic!("the box only ever gave credits");
}
