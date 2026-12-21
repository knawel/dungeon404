//! Player-facing text derived only from committed events.

use dungeon404_domain::content;
use dungeon404_domain::{DomainEvent, ItemId, Party, Quest, QuestId, QuestPrimitive, World};

fn item_name(world: &World, id: ItemId) -> String {
    world
        .item(id)
        .and_then(|i| content::item_template(&i.template))
        .map_or_else(|| "something".to_owned(), |t| t.name.to_lowercase())
}

fn party_name(world: &World, party: Party) -> String {
    match party {
        Party::Player => "you".to_owned(),
        Party::Character(id) => world
            .character(id)
            .map_or_else(|| id.to_string(), |c| c.identity.name.clone()),
    }
}

fn task_line(world: &World, quest: &Quest, template: &str) -> String {
    let QuestPrimitive::Retrieve { location, .. } = quest.primitive;
    let place = world
        .map()
        .location(location)
        .map_or("somewhere", |l| l.name.as_str());
    let what = content::item_template(template).map_or("an item", |t| t.name.as_str());
    format!(
        "Task from {}: bring the {} from the {} ({:?} reward).",
        party_name(world, Party::Character(quest.giver)),
        what.to_lowercase(),
        place,
        quest.reward
    )
}

fn started_task(world: &World, id: QuestId) -> Option<String> {
    let quest = world.quest(id)?;
    let QuestPrimitive::Retrieve { item, .. } = quest.primitive;
    Some(task_line(world, quest, &world.item(item)?.template))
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
        DomainEvent::ItemGiven { item, to } => format!(
            "You hand the {} to {}.",
            item_name(world, *item),
            party_name(world, Party::Character(*to))
        ),
        DomainEvent::XpGained { amount, .. } => format!("+{amount} XP."),
        DomainEvent::QuestOffered { quest, item } => task_line(world, quest, &item.template),
        DomainEvent::QuestStarted { quest } => started_task(world, *quest)?,
        DomainEvent::QuestCompleted { .. } => "Task complete.".to_owned(),
        DomainEvent::QuestFailed { .. } => "Task failed.".to_owned(),
        DomainEvent::DialogueChoiceMade { text, .. } => format!("You: \"{text}\""),
        DomainEvent::ItemReceived { item, from } => format!(
            "{} gives you the {}.",
            party_name(world, Party::Character(*from)),
            content::item_template(&item.template)
                .map_or_else(|| "something".to_owned(), |t| t.name.to_lowercase())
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
        DomainEvent::CampaignCompleted => {
            "That was the last floor. You made it out, and the audience is thrilled.".to_owned()
        }
        DomainEvent::QuestExpired { .. } => "An unfinished task expires with the floor.".to_owned(),
        DomainEvent::FloorEntered { index, .. } => {
            let name = &content::floor(usize::from(*index))?.def.name;
            format!("Floor {}: {name}.", u16::from(*index) + 1)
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
