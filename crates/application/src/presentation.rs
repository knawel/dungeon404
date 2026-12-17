//! Player-facing text derived only from committed events.

use dungeon404_domain::{DomainEvent, Party, World};

fn party_name(world: &World, party: Party) -> String {
    match party {
        Party::Player => "you".to_owned(),
        Party::Character(id) => world
            .character(id)
            .map_or_else(|| id.to_string(), |c| c.identity.name.clone()),
    }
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
        DomainEvent::ThreadOpened { thread } => format!("New concern: {}", thread.stakes),
        DomainEvent::DialogueSpoken { speaker, line } => {
            format!(
                "{}: \"{line}\"",
                party_name(world, Party::Character(*speaker))
            )
        }
        DomainEvent::NarrativePresented { text, .. } if !text.is_empty() => text.clone(),
        DomainEvent::NarrativePresented { .. }
        | DomainEvent::PlayerMoved { .. }
        | DomainEvent::PlayerWaited
        | DomainEvent::CharacterMoved { .. }
        | DomainEvent::TurnAdvanced { .. }
        | DomainEvent::FactCommitted { .. }
        | DomainEvent::BeliefRecorded { .. }
        | DomainEvent::RelationshipChanged { .. } => return None,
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
