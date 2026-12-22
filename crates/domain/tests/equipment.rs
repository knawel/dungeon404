//! M4 slice 1: gear worn in slots, derived combat statistics.

use dungeon404_domain::content::KnobSet;
use dungeon404_domain::*;

mod common;
use common::{campaign, cast, fetch, finished_floor_one, talk_to};

fn act(w: &mut World, c: PlayerCommand) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(c))
}

fn equipped(w: &World, slot: Slot) -> Option<String> {
    w.equipped(slot).map(|i| i.template.clone())
}

#[test]
fn wearing_gear_changes_the_derived_stats() {
    let mut w = campaign(1);
    let bare = w.player_stats();
    let base = w.player().clone();
    assert_eq!(
        (bare.attack_bonus, bare.armor, bare.damage_die),
        (base.attack_bonus, base.armor, base.damage_die)
    );

    let opener = fetch(&mut w, "letter_opener");
    let cardigan = fetch(&mut w, "padded_cardigan");
    assert_eq!(w.player_stats(), bare, "carried gear does nothing");

    let c = act(&mut w, PlayerCommand::Equip { item: opener }).expect("equip");
    assert!(
        c.events
            .contains(&DomainEvent::ItemEquipped { item: opener })
    );
    act(&mut w, PlayerCommand::Equip { item: cardigan }).expect("equip");
    let s = w.player_stats();
    assert_eq!(s.damage_die, 6);
    assert_eq!(s.attack_bonus, bare.attack_bonus + 1);
    assert_eq!(s.armor, bare.armor + 1);
    // Base statistics are untouched: gear is derived, not applied.
    assert_eq!(w.player().attack_bonus, base.attack_bonus);
    assert_eq!(equipped(&w, Slot::Weapon).as_deref(), Some("letter_opener"));

    act(&mut w, PlayerCommand::Unequip { item: opener }).expect("unequip");
    assert_eq!(w.player_stats().damage_die, bare.damage_die);
    assert_eq!(
        act(&mut w, PlayerCommand::Unequip { item: opener }),
        Err(DomainError::NotEquipped)
    );
}

#[test]
fn only_gear_can_be_worn_and_only_when_carried() {
    let mut w = campaign(1);
    let pass = w
        .items()
        .find(|i| i.template == w.exit_pass())
        .expect("pass")
        .id;
    assert_eq!(
        act(&mut w, PlayerCommand::Equip { item: pass }),
        Err(DomainError::NotCarried(pass))
    );
    let ration = fetch(&mut w, "ration_bar");
    let rev = w.revision();
    assert_eq!(
        act(&mut w, PlayerCommand::Equip { item: ration }),
        Err(DomainError::NotEquippable)
    );
    assert_eq!(w.revision(), rev, "a refused command commits nothing");
}

#[test]
fn dropping_or_giving_worn_gear_takes_it_off_first() {
    let mut w = campaign(1);
    let cardigan = fetch(&mut w, "padded_cardigan");
    act(&mut w, PlayerCommand::Equip { item: cardigan }).expect("equip");
    let c = act(&mut w, PlayerCommand::Drop { item: cardigan }).expect("drop");
    assert_eq!(
        c.events.first(),
        Some(&DomainEvent::ItemUnequipped { item: cardigan })
    );
    assert!(!w.item(cardigan).expect("item").equipped);

    act(&mut w, PlayerCommand::PickUp).expect("pick up again");
    act(&mut w, PlayerCommand::Equip { item: cardigan }).expect("equip");
    talk_to(&mut w, "competitor");
    act(&mut w, PlayerCommand::Leave).expect("leave");
    let dani = cast(&w, "competitor");
    let c = act(
        &mut w,
        PlayerCommand::Give {
            item: cardigan,
            to: dani,
        },
    )
    .expect("give");
    assert!(
        c.events
            .contains(&DomainEvent::ItemUnequipped { item: cardigan })
    );
    assert_eq!(equipped(&w, Slot::Armor), None);
}

#[test]
fn worn_gear_comes_along_to_the_next_floor() {
    let mut w = finished_floor_one(0, |w| {
        let opener = fetch(w, "letter_opener");
        w.execute(&Command::Player(PlayerCommand::Equip { item: opener }))
            .expect("equip");
    });
    let floor = w.next_floor().expect("next").key.clone();
    w.execute(&Command::EnterFloor(FloorEntry {
        floor,
        knobs: KnobSet::defaults(),
        source: AdjustmentSource::Defaults,
        recap: None,
    }))
    .expect("enter");
    assert_eq!(equipped(&w, Slot::Weapon).as_deref(), Some("letter_opener"));
    assert_eq!(w.player_stats().damage_die, 6);

    // A better weapon on floor 2 replaces it in the slot; both are kept.
    let baton = fetch(&mut w, "crowd_baton");
    let c = act(&mut w, PlayerCommand::Equip { item: baton }).expect("equip");
    assert!(matches!(
        c.events.as_slice(),
        [
            DomainEvent::ItemUnequipped { .. },
            DomainEvent::ItemEquipped { .. },
            ..
        ]
    ));
    assert_eq!(equipped(&w, Slot::Weapon).as_deref(), Some("crowd_baton"));
    assert_eq!(w.inventory().filter(|i| i.equipped).count(), 1);
    assert_eq!(w.player_stats().damage_die, 8);
}
