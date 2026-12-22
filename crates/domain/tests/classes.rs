//! M4 slice 2: classes, picked once before the first move.

use dungeon404_domain::content;
use dungeon404_domain::*;

mod common;
use common::campaign;

fn choose(w: &mut World, class: &str) -> Result<Committed, DomainError> {
    w.execute(&Command::Player(PlayerCommand::ChooseClass {
        class: class.to_owned(),
    }))
}

#[test]
fn every_class_sets_its_stats_and_kit() {
    let classes = &content::catalog().classes;
    assert_eq!(classes.len(), 4);
    for def in classes {
        let mut w = campaign(3);
        let items_before = w.inventory().count();
        let c = choose(&mut w, &def.key).expect("choose");
        assert_eq!(c.events.len(), 1, "no turn passes: {:?}", c.events);
        assert_eq!(w.turn(), Turn::default());

        let p = w.player();
        assert_eq!(p.class.as_deref(), Some(def.key.as_str()));
        assert_eq!((p.hp, p.max_hp), (def.stats.max_hp, def.stats.max_hp));
        assert_eq!(p.attack_bonus, def.stats.attack_bonus);
        let mut kit: Vec<&str> = w.inventory().map(|i| i.template.as_str()).collect();
        kit.sort_unstable();
        let mut want: Vec<&str> = def.kit.iter().map(String::as_str).collect();
        want.sort_unstable();
        assert_eq!(kit.len(), items_before + want.len());
        assert_eq!(kit, want, "{}", def.key);

        // Kit gear is worn, one item per slot.
        for slot in [Slot::Weapon, Slot::Armor, Slot::Trinket] {
            let gear = def
                .kit
                .iter()
                .find(|k| content::item_template(k).and_then(|t| t.kind.slot()) == Some(slot));
            assert_eq!(
                w.equipped(slot).map(|i| &i.template),
                gear,
                "{} {slot:?}",
                def.key
            );
        }
    }
}

#[test]
fn the_kit_shapes_the_derived_stats() {
    let mut w = campaign(3);
    choose(&mut w, "brawler").expect("brawler");
    let s = w.player_stats();
    assert_eq!(s.damage_die, 8, "taped fists");
    let mut w = campaign(3);
    choose(&mut w, "grifter").expect("grifter");
    assert_eq!(w.player_stats().armor, 1, "counterfeit badge");
    assert_eq!(w.player_stats().attack_bonus, 4);
}

#[test]
fn a_class_is_picked_once_before_anything_else() {
    let mut w = campaign(3);
    let unknown = choose(&mut w, "wizard");
    assert_eq!(unknown, Err(DomainError::UnknownClass("wizard".into())));

    choose(&mut w, "fixer").expect("fixer");
    assert_eq!(choose(&mut w, "medic"), Err(DomainError::ClassLocked));

    let mut w = campaign(3);
    w.execute(&Command::Player(PlayerCommand::Wait))
        .expect("wait");
    let rev = w.revision();
    assert_eq!(choose(&mut w, "medic"), Err(DomainError::ClassLocked));
    assert_eq!(w.revision(), rev);
    assert_eq!(
        w.player().class,
        None,
        "classless play keeps the base stats"
    );
    assert_eq!(w.player().max_hp, content::rules().player.max_hp);
}

#[test]
fn kit_ids_do_not_collide_with_floor_items() {
    let mut w = campaign(3);
    let before: Vec<ItemId> = w.items().map(|i| i.id).collect();
    choose(&mut w, "medic").expect("medic");
    let kit: Vec<ItemId> = w.inventory().map(|i| i.id).collect();
    assert_eq!(kit.len(), 3);
    assert!(kit.iter().all(|id| !before.contains(id)));
}
