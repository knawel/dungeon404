//! Player-facing text derived only from committed events.

use dungeon404_domain::content;
use dungeon404_domain::{
    CheckOutcome, DomainEvent, ItemId, ItemKind, ItemLocation, Party, Quest, QuestId,
    QuestPrimitive, QuestStatus, World,
};

fn item_name(world: &World, id: ItemId) -> String {
    world
        .item(id)
        .and_then(|i| content::item_template(&i.template))
        .map_or_else(|| "something".to_owned(), |t| t.name.to_lowercase())
}

fn template_name(key: &str) -> &str {
    content::item_template(key).map_or(key, |t| t.name.as_str())
}

/// An item's name with what it does, e.g. "Letter opener (d6 +1)".
pub fn item_label(key: &str) -> String {
    let name = template_name(key);
    match content::item_template(key).map(|t| t.kind) {
        Some(ItemKind::Weapon { die, attack: 0 }) => format!("{name} (d{die})"),
        Some(ItemKind::Weapon { die, attack }) => format!("{name} (d{die} +{attack})"),
        Some(ItemKind::Armor { armor } | ItemKind::Trinket { attack: 0, armor }) => {
            format!("{name} (+{armor} armor)")
        }
        Some(ItemKind::Trinket { attack, .. }) => format!("{name} (+{attack} attack)"),
        Some(ItemKind::Consumable { heal }) => format!("{name} (heals {heal})"),
        _ => name.to_owned(),
    }
}

/// The sponsor stand while it is open: the numbered shop offers and the
/// loot box with its exact odds.
pub fn sponsor_stand(world: &World) -> Vec<String> {
    let Some(stand) = world.intermission() else {
        return Vec::new();
    };
    let def = &world.floor_content().def;
    let mut lines = Vec::new();
    if let Some(shop) = &def.shop {
        lines.push(format!("{}: {}", shop.name, shop.pitch));
        let featured = world.floor_content().featured_offer(world.knobs());
        for (n, o) in (0u8..).zip(world.shop_offers()) {
            let mut label = item_label(&o.item);
            if featured == Some(o) {
                label.push_str(", picked for you");
            }
            lines.push(if stand.sold.contains(&n) {
                format!("[{}] {label}: sold out", n + 1)
            } else {
                format!("[{}] {label}: {} credits", n + 1, o.price)
            });
        }
    }
    if let Some(b) = &def.loot_box {
        lines.push(String::new());
        if stand.box_opened {
            lines.push(format!("{}: opened.", b.name));
        } else {
            lines.push(format!("[o] {}: {}", b.name, b.pitch));
            if let Some(bias) = world.floor_content().loot_bias(world.knobs()) {
                lines.push(bias.description.clone());
            }
            let odds: Vec<String> = world
                .loot_table()
                .iter()
                .map(|e| match &e.item {
                    Some(i) => format!("{}% {}", e.chance, item_label(i)),
                    None => format!("{}% {} credits", e.chance, e.credits),
                })
                .collect();
            lines.push(format!("Odds: {}.", odds.join(", ")));
        }
    }
    lines
}

/// Achievements earned on the floor at `index`, with what they paid.
pub fn achievements_of(world: &World, index: usize) -> Vec<String> {
    content::floor(index)
        .into_iter()
        .flat_map(|f| &f.def.achievements)
        .filter(|a| world.has_achievement(&a.key))
        .map(|a| format!("{} (+{} credits): {}", a.name, a.credits, a.caption))
        .collect()
}

fn party_name(world: &World, party: Party) -> String {
    match party {
        Party::Player => "you".to_owned(),
        Party::Character(id) => world
            .character(id)
            .map_or_else(|| id.to_string(), |c| c.identity.name.clone()),
    }
}

/// What a quest asks, in a few words ("bring the X from the Y", "talk Z
/// round").
pub fn task_summary(world: &World, quest: &Quest) -> String {
    match quest.primitive {
        QuestPrimitive::Retrieve { item, location } => {
            let place = world
                .map()
                .location(location)
                .map_or("somewhere", |l| l.name.as_str());
            let what = world
                .item(item)
                .and_then(|i| content::item_template(&i.template))
                .map_or("an item", |t| t.name.as_str());
            format!("bring the {} from the {place}", what.to_lowercase())
        }
        QuestPrimitive::Negotiate { with } => {
            format!("talk {} round", party_name(world, Party::Character(with)))
        }
        // Never the secret itself: only whether there is something to tell.
        QuestPrimitive::Investigate { fact } => if world.player_knows(fact) {
            "tell them what you found out"
        } else {
            "find out what is being kept quiet"
        }
        .to_owned(),
    }
}

fn task_line(world: &World, quest: &Quest) -> String {
    format!(
        "Task from {}: {} ({:?} reward).",
        party_name(world, Party::Character(quest.giver)),
        task_summary(world, quest),
        quest.reward
    )
}

fn started_task(world: &World, id: QuestId) -> Option<String> {
    Some(task_line(world, world.quest(id)?))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

/// One log line per player-visible event. Hidden canon (secret facts,
/// beliefs, relationship values) is never described.
pub fn describe(world: &World, event: &DomainEvent) -> Option<String> {
    Some(match event {
        DomainEvent::DoorOpened { .. } => "You open the door.".to_owned(),
        DomainEvent::HazardTriggered { damage, .. } => {
            format!("Exposed wiring bites you for {damage}.")
        }
        DomainEvent::AttackResolved {
            attacker,
            target,
            roll,
            hit,
            damage,
        } => {
            let a = capitalize(&party_name(world, *attacker));
            let t = party_name(world, *target);
            let (hits, misses) = if *attacker == Party::Player {
                ("hit", "miss")
            } else {
                ("hits", "misses")
            };
            if *hit {
                format!("{a} {hits} {t} for {damage} (roll {roll}).")
            } else {
                format!("{a} {misses} {t} (roll {roll}).")
            }
        }
        DomainEvent::SkillUsed {
            by, skill, target, ..
        } => {
            let name = content::skill(skill).map_or(skill.as_str(), |s| s.name.as_str());
            let who = capitalize(&party_name(world, *by));
            let verb = if *by == Party::Player { "use" } else { "uses" };
            match target {
                Some(t) => format!("{who} {verb} {name} on {}.", party_name(world, *t)),
                None => format!("{who} {verb} {name}."),
            }
        }
        DomainEvent::SkillDamage { target, damage, .. } => match target {
            Party::Player => format!("You take {damage} damage."),
            t => format!("{} takes {damage} damage.", party_name(world, *t)),
        },
        DomainEvent::Healed { party, amount } => match party {
            Party::Player => format!("You recover {amount} HP."),
            p => format!("{} recovers {amount} HP.", party_name(world, *p)),
        },
        DomainEvent::StatusApplied {
            party,
            status,
            turns,
        } => {
            let s = if *turns == 1 { "" } else { "s" };
            match party {
                Party::Player => format!("You are {} ({turns} turn{s}).", status.label()),
                p => format!(
                    "{} is {} ({turns} turn{s}).",
                    party_name(world, *p),
                    status.label()
                ),
            }
        }
        DomainEvent::StatusTicked { party, damage, .. } if *damage > 0 => match party {
            Party::Player => format!("You bleed for {damage}."),
            p => format!("{} bleeds for {damage}.", party_name(world, *p)),
        },
        DomainEvent::StatusTicked { .. } => return None,
        DomainEvent::StatusExpired { party, status } => match party {
            Party::Player => format!("You are no longer {}.", status.label()),
            p => format!("{} is no longer {}.", party_name(world, *p), status.label()),
        },
        DomainEvent::CharacterDied { id } => {
            format!("{} is destroyed.", party_name(world, Party::Character(*id)))
        }
        DomainEvent::PlayerDefeated => {
            "You have been defeated. Your contract has been terminated.".to_owned()
        }
        DomainEvent::ConversationStarted { with } => {
            format!(
                "You approach {}.",
                party_name(world, Party::Character(*with))
            )
        }
        DomainEvent::CharacterIntroduced { character, .. } => format!(
            "{} ({}) is here.",
            character.identity.name, character.archetype
        ),
        DomainEvent::FactRevealedToPlayer { fact } => {
            let statement = world.fact(*fact)?.statement.clone();
            format!("Learned: {statement}")
        }
        DomainEvent::DialogueSpoken { speaker, line } => {
            format!(
                "{}: \"{line}\"",
                party_name(world, Party::Character(*speaker))
            )
        }
        DomainEvent::NarrativePresented { text, .. } if !text.is_empty() => text.clone(),
        DomainEvent::ItemPickedUp { item, .. } => {
            format!("You pick up the {}.", item_name(world, *item))
        }
        DomainEvent::ItemDropped { item, .. } => {
            format!("You drop the {}.", item_name(world, *item))
        }
        DomainEvent::ItemUsed { healed, .. } => format!("You recover {healed} HP."),
        DomainEvent::ClassChosen { class, kit } => {
            let name = content::class(class).map_or(class.as_str(), |c| c.name.as_str());
            let items: Vec<String> = kit
                .iter()
                .filter_map(|i| content::item_template(&i.template))
                .map(|t| t.name.to_lowercase())
                .collect();
            if items.is_empty() {
                format!("You sign on as a {name}.")
            } else {
                format!("You sign on as a {name}. Kit: {}.", items.join(", "))
            }
        }
        DomainEvent::ItemEquipped { item } => format!("You equip the {}.", item_name(world, *item)),
        DomainEvent::ItemUnequipped { item } => {
            format!("You take off the {}.", item_name(world, *item))
        }
        DomainEvent::ItemGiven { item, to } => format!(
            "You hand the {} to {}.",
            item_name(world, *item),
            party_name(world, Party::Character(*to))
        ),
        DomainEvent::XpGained { amount, .. } => format!("+{amount} XP."),
        DomainEvent::CreditsGained { amount, .. } => format!("+{amount} credits."),
        DomainEvent::AchievementEarned { achievement } => {
            let a = content::achievement(achievement)?;
            format!("Achievement: {}! {}", a.name, a.caption)
        }
        DomainEvent::ItemBought { item, price, .. } => format!(
            "You buy the {} for {price} credits.",
            item_name(world, item.id)
        ),
        DomainEvent::LootBoxOpened { roll, item } => match item {
            Some(i) => {
                let at_feet = if matches!(i.location, ItemLocation::Floor { .. }) {
                    " It lands at your feet: your pockets are full."
                } else {
                    ""
                };
                format!(
                    "You open the loot box (roll {roll}): {}.{at_feet}",
                    template_name(&i.template)
                )
            }
            None => format!("You open the loot box (roll {roll}): credits."),
        },
        DomainEvent::QuestOffered { quest, .. } => task_line(world, quest),
        DomainEvent::CheckRolled {
            with,
            roll,
            bonus,
            difficulty,
            outcome,
        } => {
            let who = party_name(world, Party::Character(*with));
            let result = match outcome {
                CheckOutcome::Success => "success",
                CheckOutcome::Partial => "partial success",
                CheckOutcome::Fail => "failure",
            };
            format!(
                "Negotiating with {who}: rolled {roll} {bonus:+} against {difficulty}: {result}."
            )
        }
        DomainEvent::CharacterStoodDown { id } => format!(
            "{} stands down and stops fighting.",
            party_name(world, Party::Character(*id))
        ),
        DomainEvent::QuestStarted { quest } => started_task(world, *quest)?,
        DomainEvent::QuestCompleted { .. } => "Task complete.".to_owned(),
        DomainEvent::QuestFailed { .. } => "Task failed.".to_owned(),
        DomainEvent::DialogueChoiceMade { text, .. } => format!("You: \"{text}\""),
        DomainEvent::ItemReceived { item, from } => format!(
            "{} gives you the {}.{}",
            party_name(world, Party::Character(*from)),
            content::item_template(&item.template)
                .map_or_else(|| "something".to_owned(), |t| t.name.to_lowercase()),
            if item.location == ItemLocation::Player {
                ""
            } else {
                " Your pockets are full, so it lies at your feet."
            }
        ),
        DomainEvent::CharacterTurnedHostile { id } => {
            format!("{} turns on you!", party_name(world, Party::Character(*id)))
        }
        DomainEvent::ClueRead { item } => {
            let text = world.item(*item)?.inscription.as_ref()?.text.clone();
            format!("You read the {}: \"{text}\"", item_name(world, *item))
        }
        DomainEvent::FloorCompleted => format!(
            "The exit lets you through. {} complete.",
            world.floor_content().def.name
        ),
        DomainEvent::CampaignCompleted => "That was the last floor.".to_owned(),
        DomainEvent::FloorRestarted { index, .. } => {
            let name = &content::floor(usize::from(*index))?.def.name;
            format!(
                "You start floor {} again: {name}. What you did on it is undone.",
                u16::from(*index) + 1
            )
        }
        DomainEvent::QuestExpired { .. } => "An unfinished task expires with the floor.".to_owned(),
        DomainEvent::FloorEntered { index, recap, .. } => {
            let name = &content::floor(usize::from(*index))?.def.name;
            let floor = format!("Floor {}: {name}.", u16::from(*index) + 1);
            // Generated text is always labelled as such.
            match recap {
                Some(r) => format!("{floor} [Recap, model-written] {r}"),
                None => floor,
            }
        }
        DomainEvent::CharacterReturned { id, .. } => {
            format!("{} is here too.", party_name(world, Party::Character(*id)))
        }
        DomainEvent::NarrativePresented { .. }
        | DomainEvent::PlayerMoved { .. }
        | DomainEvent::PlayerWaited
        | DomainEvent::CharacterMoved { .. }
        | DomainEvent::TurnAdvanced { .. }
        | DomainEvent::FactCommitted { .. }
        | DomainEvent::RelationshipChanged { .. }
        | DomainEvent::CluePlaced { .. }
        | DomainEvent::DialogueNodeEntered { .. }
        | DomainEvent::ConversationEnded { .. }
        | DomainEvent::FlagSet { .. }
        | DomainEvent::MemoryRecorded { .. }
        | DomainEvent::FloorLeft { .. } => return None,
    })
}

/// Log lines for one commit. Narration comes first, then what happened.
pub fn describe_all(world: &World, events: &[DomainEvent]) -> Vec<String> {
    let narration = events
        .iter()
        .filter(|e| matches!(e, DomainEvent::NarrativePresented { .. }));
    let rest = events
        .iter()
        .filter(|e| !matches!(e, DomainEvent::NarrativePresented { .. }));
    narration
        .chain(rest)
        .filter_map(|e| describe(world, e))
        .collect()
}

/// What the adjuster changed on the current floor, against its authored
/// defaults, for the intermission screen. Attitudes are named but never
/// their direction (regard is hidden canon); text the model wrote is
/// labelled as such.
pub fn floor_setup(world: &World) -> Vec<String> {
    let fc = world.floor_content();
    let knobs = world.knobs();
    let cat = content::catalog();
    let who = |key: &str| {
        cat.cast_def(key)
            .map_or_else(|| key.to_owned(), |d| d.identity.name.clone())
    };
    let mut lines = Vec::new();
    for k in &fc.knobs {
        let value = fc.knob_value(knobs, k.key());
        if let content::KnobDef::TextSlot { key, node, .. } = k {
            if knobs.explicit(key).is_some()
                && let Some((tree, _)) = fc.dialogue_node(node)
            {
                lines.push(format!(
                    "{} has something to say to you first [model-written].",
                    who(&tree.character)
                ));
            }
            continue;
        }
        if value == k.default_value() {
            continue;
        }
        let Some(value) = value else { continue };
        let line = match k {
            content::KnobDef::Disposition { character, .. } => {
                format!("{} has made up their mind about you.", who(character))
            }
            content::KnobDef::Presence { character, .. } => match value {
                "absent" => format!("{} is not on this floor.", who(character)),
                _ => format!("{} is on this floor.", who(character)),
            },
            content::KnobDef::SideQuest { quest, .. } => {
                let giver = fc
                    .def
                    .quests
                    .iter()
                    .find(|q| &q.key == quest)
                    .map_or_else(|| "Someone".to_owned(), |q| who(&q.giver));
                match value {
                    "withheld" => format!("{giver} has no side job for you."),
                    _ => format!("{giver} has a side job for you."),
                }
            }
            content::KnobDef::Item { .. } => format!(
                "The sponsors sent a {}.",
                content::item_template(value).map_or(value, |t| t.name.as_str())
            ),
            content::KnobDef::SponsorOffer { .. } => {
                format!(
                    "The sponsor stand picked an offer for you: {}.",
                    template_name(value)
                )
            }
            content::KnobDef::LootBias { .. } => match fc.loot_bias(knobs) {
                Some(b) => format!("Your loot box: {}", b.description),
                None => continue,
            },
            content::KnobDef::BossModifier { .. } => {
                match fc.def.boss.modifiers.iter().find(|m| m.key == value) {
                    Some(m) => format!("{}: {}", fc.def.boss.name, m.description),
                    None => continue,
                }
            }
            content::KnobDef::LineVariant { node, .. } => match fc.dialogue_node(node) {
                Some((tree, _)) => format!("{} rehearsed a different line.", who(&tree.character)),
                None => continue,
            },
            content::KnobDef::TextSlot { .. } => continue,
        };
        lines.push(line);
    }
    if lines.is_empty() {
        lines.push("Everything is as the producers planned it.".to_owned());
    }
    lines
}

/// The finale of a finished campaign, in the sections it is shown in: the
/// ending, everyone else, the player, and the summary.
pub fn finale_sections(world: &World) -> Option<Vec<Vec<String>>> {
    let f = world.finale()?;
    let owned = |t: &[&str]| t.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    let mut you = vec![f.you.to_owned()];
    you.extend(f.restarts);
    you.push(f.sign_off.to_owned());
    let people = f.people.iter().map(|(_, t)| (*t).to_owned()).collect();
    Some(vec![
        owned(&f.text),
        people,
        you,
        vec![campaign_summary(world).join("\n")],
    ])
}

/// The closing summary: what the player did over the whole campaign.
/// Mechanical facts only; hidden canon (regard, secrets not learned) stays
/// hidden.
pub fn campaign_summary(world: &World) -> Vec<String> {
    let reached = world.floor_index() + 1;
    let floors = reached - usize::from(!world.is_floor_completed());
    let count = |s: QuestStatus| world.quests().filter(|q| q.status == s).count();
    let bosses: Vec<String> = content::catalog()
        .floors
        .iter()
        .take(reached)
        .filter_map(|f| world.known_character_by_key(&f.def.boss.key))
        .filter(|c| !c.is_alive())
        .map(|c| c.identity.name.clone())
        .collect();
    let met = world
        .characters()
        .chain(world.departed())
        .filter(|c| c.key.is_some() && c.interactions > 0)
        .count();
    let achievements: Vec<&str> = content::catalog()
        .floors
        .iter()
        .flat_map(|f| &f.def.achievements)
        .filter(|a| world.has_achievement(&a.key))
        .map(|a| a.name.as_str())
        .collect();
    let p = world.player();
    vec![
        format!(
            "You cleared {floors} floor{} in {} turns{}.",
            if floors == 1 { "" } else { "s" },
            world.turn().get(),
            match world.restarts() {
                0 => String::new(),
                1 => ", starting a floor again once".to_owned(),
                n => format!(", starting a floor again {n} times"),
            }
        ),
        format!(
            "XP {}, HP {}/{}, {} credits.",
            p.xp, p.hp, p.max_hp, p.credits
        ),
        format!(
            "Achievements: {}.",
            if achievements.is_empty() {
                "none".to_owned()
            } else {
                achievements.join(", ")
            }
        ),
        format!(
            "Tasks: {} completed, {} failed, {} expired.",
            count(QuestStatus::Completed),
            count(QuestStatus::Failed),
            count(QuestStatus::Expired)
        ),
        format!(
            "Switched off: {}.",
            if bosses.is_empty() {
                "nobody".to_owned()
            } else {
                bosses.join(", ")
            }
        ),
        format!("People you talked to: {met}."),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_campaign_summary_claims_nothing() {
        let w = World::new_campaign(7).expect("campaign");
        assert_eq!(
            campaign_summary(&w),
            vec![
                "You cleared 0 floors in 0 turns.".to_owned(),
                format!("XP 0, HP {0}/{0}, 0 credits.", w.player().max_hp),
                "Achievements: none.".to_owned(),
                "Tasks: 0 completed, 0 failed, 0 expired.".to_owned(),
                "Switched off: nobody.".to_owned(),
                "People you talked to: 0.".to_owned(),
            ]
        );
    }
}
