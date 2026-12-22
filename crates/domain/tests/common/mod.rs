//! Shared helpers for domain integration tests.
#![allow(dead_code)]

use dungeon404_domain::*;

pub fn batch(world: &World, id: &str, commands: Vec<NarrativeCommand>) -> Command {
    Command::Narrative(NarrativeBatch {
        request_id: RequestId::parse(id).expect("request id"),
        base_revision: world.revision(),
        presentation: String::new(),
        commands,
    })
}

/// A generated campaign with the authored floor in place.
pub fn campaign(seed: u64) -> World {
    World::new_campaign(seed).unwrap_or_else(|e| panic!("seed {seed}: {e}"))
}

/// The authored character with this content key.
pub fn cast(w: &World, key: &str) -> CharacterId {
    w.character_by_key(key)
        .unwrap_or_else(|| panic!("no {key}"))
        .id
}

/// Step toward `target` (onto it, or next to it), attacking adjacent
/// hostiles first. Panics if the player dies or never arrives.
pub fn goto(w: &mut World, target: Pos, adjacent: bool) {
    for _ in 0..600 {
        let me = w.player().position;
        if let Some(dir) = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        }) {
            w.execute(&Command::Player(PlayerCommand::Move { dir }))
                .expect("attack");
            assert!(!w.player().is_defeated(), "player died on the way");
            continue;
        }
        let step = if adjacent {
            w.step_toward_adjacent(target)
        } else {
            w.step_toward(target)
        };
        let Some(dir) = step else { return };
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("step");
        assert!(!w.player().is_defeated(), "player died on the way");
    }
    panic!("never arrived");
}

/// Walk up to the authored character `key` and start a conversation.
pub fn talk_to(w: &mut World, key: &str) -> Committed {
    let id = cast(w, key);
    let at = w.character(id).expect("character").position;
    goto(w, at, true);
    w.execute(&Command::Player(PlayerCommand::Talk { target: id }))
        .unwrap_or_else(|e| panic!("talk to {key}: {e}"))
}

/// Take the available dialogue choice whose text starts with `prefix`.
pub fn say(w: &mut World, prefix: &str) -> Committed {
    let options = w.dialogue_options();
    let option = options
        .iter()
        .find(|o| o.text.starts_with(prefix))
        .unwrap_or_else(|| {
            let texts: Vec<_> = options.iter().map(|o| o.text).collect();
            panic!("no choice {prefix:?} among {texts:?}")
        })
        .option;
    w.execute(&Command::Player(PlayerCommand::Choose { option }))
        .unwrap_or_else(|e| panic!("choose {prefix:?}: {e}"))
}

/// The line the speaker says at the current node (knobs applied).
pub fn line(w: &World) -> String {
    w.current_node()
        .map_or_else(String::new, |n| w.node_line(n).into_owned())
}

/// Step toward `target` (onto it, or next to it), attacking adjacent
/// hostiles and healing when low. Returns false if the player dies.
pub fn fight_to(w: &mut World, target: impl Fn(&World) -> Option<Pos>, adjacent: bool) -> bool {
    for _ in 0..600 {
        if w.player().is_defeated() {
            return false;
        }
        let me = w.player().position;
        let foe = Direction::ALL.into_iter().find(|d| {
            me.step(*d)
                .and_then(|p| w.living_character_at(p))
                .is_some_and(|c| c.is_hostile())
        });
        if let Some(dir) = foe {
            let heal = w
                .inventory()
                .find(|i| {
                    matches!(
                        content::item_template(&i.template).map(|t| t.kind),
                        Some(ItemKind::Consumable { .. })
                    )
                })
                .map(|i| i.id);
            let command = match heal {
                Some(item) if w.player().hp <= 9 => PlayerCommand::Use { item },
                _ => PlayerCommand::Move { dir },
            };
            w.execute(&Command::Player(command)).expect("fight");
            continue;
        }
        let Some(t) = target(w) else { return true };
        let step = if adjacent {
            w.step_toward_adjacent(t)
        } else {
            w.step_toward(t)
        };
        let Some(dir) = step else { return true };
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("step");
    }
    panic!("never arrived");
}

/// Take the pass, put the boss down and leave. False if the player dies.
pub fn finish_floor(w: &mut World) -> bool {
    let pass = w.exit_pass().to_owned();
    let pass_at = move |w: &World| {
        w.items().find_map(|i| match i.location {
            ItemLocation::Floor { at } if i.template == pass => Some(at),
            _ => None,
        })
    };
    if !fight_to(w, &pass_at, false) {
        return false;
    }
    if pass_at(w).is_some() {
        w.execute(&Command::Player(PlayerCommand::PickUp))
            .expect("pick up pass");
    }
    let boss = |w: &World| w.guarding_boss().map(|b| b.position);
    if !fight_to(w, boss, true) {
        return false;
    }
    let exit = |w: &World| {
        let m = w.map();
        (0..m.height())
            .flat_map(|y| (0..m.width()).map(move |x| Pos::new(x, y)))
            .find(|p| m.tile(*p) == map::Tile::Exit)
    };
    if !fight_to(w, exit, false) {
        return false;
    }
    w.execute(&Command::Player(PlayerCommand::Descend))
        .expect("descend");
    w.is_floor_completed()
}

/// The first seed from `from` whose floor 1 the scripted walk finishes,
/// played up to the floor's end.
pub fn finished_floor_one(from: u64, setup: impl Fn(&mut World)) -> World {
    for seed in from..from + 30 {
        let mut w = campaign(seed);
        setup(&mut w);
        if finish_floor(&mut w) {
            return w;
        }
    }
    panic!("no seed finished floor 1");
}

/// Walk to the first floor item of `template` and pick it up.
pub fn fetch(w: &mut World, template: &str) -> ItemId {
    let find = |w: &World| {
        w.items().find_map(|i| match i.location {
            ItemLocation::Floor { at } if i.template == template => Some((i.id, at)),
            _ => None,
        })
    };
    let (id, _) = find(w).unwrap_or_else(|| panic!("no {template} on the floor"));
    assert!(fight_to(w, |w| find(w).map(|(_, at)| at), false));
    w.execute(&Command::Player(PlayerCommand::PickUp))
        .expect("pick up");
    id
}

/// Floor 1 up to the moment of choice: the ledger quest started, the memo
/// read (the player knows Prisk's secret) and the ledger in hand.
pub fn holding_the_ledger(w: &mut World) {
    talk_to(w, "clerk");
    say(w, "What kind of favour?");
    say(w, "Fine.");
    let memo = fetch(w, "memo");
    w.execute(&Command::Player(PlayerCommand::Use { item: memo }))
        .expect("read the memo");
    fetch(w, "audit_ledger");
}

pub fn reported_prisk() -> World {
    finished_floor_one(25, |w| {
        holding_the_ledger(w);
        talk_to(w, "guard");
        say(w, "Prisk marked living contestants");
        assert!(w.has_flag("prisk_reported"));
    })
}

pub fn kept_prisks_secret() -> World {
    finished_floor_one(25, |w| {
        holding_the_ledger(w);
        talk_to(w, "clerk");
        say(w, "Here's your ledger. Your secret stays with me.");
        assert!(w.has_flag("kept_prisk_secret"));
    })
}

/// `w` (at the end of floor 1) taken to the start of `floor` by the fallback
/// rules, unhurt and hard to kill: for tests about the story. `flags` are
/// set at the end of the floor before.
pub fn reach(mut w: World, floor: &str, flags: &[&str]) -> World {
    let tough = |w: &World| -> World {
        let mut v = serde_json::to_value(w).expect("json");
        v["player"]["max_hp"] = 500.into();
        v["player"]["hp"] = 500.into();
        serde_json::from_value(v).expect("world")
    };
    while w.floor_content().key != floor {
        if !w.is_floor_completed() {
            w = tough(&w);
            assert!(finish_floor(&mut w));
        }
        let next = w.next_floor().expect("a next floor");
        if next.key == floor {
            w = with_flags(&w, flags);
        }
        let knobs = next.fallback(&w.floor_report()).knobs;
        w.execute(&Command::EnterFloor(FloorEntry {
            floor: next.key.clone(),
            knobs,
            source: AdjustmentSource::Fallback,
            recap: None,
        }))
        .expect("enter");
    }
    tough(&w)
}

pub fn with_flags(w: &World, flags: &[&str]) -> World {
    let mut v = serde_json::to_value(w).expect("json");
    let set = v["flags"].as_array_mut().expect("flags");
    set.extend(flags.iter().map(|f| (*f).into()));
    set.sort_by_key(ToString::to_string);
    set.dedup();
    serde_json::from_value(v).expect("world")
}

/// The same world with another campaign's dialogue rolls.
pub fn with_rolls_of(w: &World, seed: u64) -> World {
    let mut v = serde_json::to_value(w).expect("json");
    let other = serde_json::to_value(campaign(seed)).expect("json");
    v["rng_talk"] = other["rng_talk"].clone();
    serde_json::from_value(v).expect("world")
}

/// Walk up to the boss that guards the exit, without striking it, and talk.
pub fn face_boss(w: &mut World) -> CharacterId {
    let boss = w.guarding_boss().expect("boss").id;
    for _ in 0..600 {
        let at = w.character(boss).expect("boss").position;
        if w.player().position.is_adjacent(at) {
            w.execute(&Command::Player(PlayerCommand::Talk { target: boss }))
                .expect("talk");
            return boss;
        }
        let dir = w.step_toward_adjacent(at).expect("reachable");
        w.execute(&Command::Player(PlayerCommand::Move { dir }))
            .expect("step");
    }
    panic!("never arrived");
}
