//! Bounded, knowledge-filtered context views.
//!
//! The director sees hidden canon; an actor sees only what its character
//! knows. The player-facing UI never reads these views.

use dungeon404_domain::{Character, CharacterId, Party, Tier, Visibility, World};
use serde::{Deserialize, Serialize};

use crate::purpose::{NarrativePurpose, NarrativeRole};

pub const MAX_CONTEXT_CHARACTERS: usize = 16;
pub const MAX_CONTEXT_FACTS: usize = 24;
pub const MAX_CONTEXT_BELIEFS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextView {
    pub revision: u64,
    pub turn: u64,
    pub floor: String,
    pub player: PlayerView,
    pub characters: Vec<CharacterView>,
    pub speaker: Option<SpeakerView>,
    pub facts: Vec<FactView>,
    pub beliefs: Vec<String>,
    pub open_threads: Vec<String>,
    /// Supported content keys the proposal may reference.
    pub archetypes: Vec<String>,
    pub locations: Vec<String>,
    pub factions: Vec<FactionView>,
    pub floor_theme: Option<String>,
    /// Floor preparation only: the slots and options the package must use.
    pub floor_brief: Option<FloorBrief>,
}

/// Engine limits and options sent with a floor preparation request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorBrief {
    /// One cast member per archetype slot.
    pub cast_slots: Vec<String>,
    pub major_count: usize,
    /// Affordances a spare room can still be turned into.
    pub requestable_affordances: Vec<String>,
    pub quest_items: Vec<String>,
    pub reward_tiers: Vec<String>,
    pub max_open_threads: usize,
}

fn floor_brief(world: &World) -> FloorBrief {
    use dungeon404_domain::{content, map::Affordance};
    FloorBrief {
        cast_slots: content::FLOOR_CAST_SLOTS
            .iter()
            .map(|s| (*s).to_owned())
            .collect(),
        major_count: content::FLOOR_MAJORS,
        requestable_affordances: Affordance::ALL
            .into_iter()
            .filter(|a| world.room_for_affordance(*a).is_some())
            .map(|a| a.key().to_owned())
            .collect(),
        quest_items: content::ITEMS
            .iter()
            .filter(|t| t.quest_target)
            .map(|t| t.key.to_owned())
            .collect(),
        reward_tiers: ["minor", "standard", "major"].map(str::to_owned).to_vec(),
        max_open_threads: dungeon404_domain::world::limits::MAX_OPEN_THREADS,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerView {
    pub hp: u16,
    pub max_hp: u16,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CharacterView {
    pub id: String,
    pub name: String,
    pub archetype: String,
    pub tier: Tier,
    pub alive: bool,
    pub location: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeakerView {
    pub id: String,
    pub name: String,
    pub species: String,
    pub appearance: String,
    pub voice: String,
    pub traits: Vec<String>,
    pub public_motive: String,
    pub private_motive: String,
    pub faction: Option<String>,
    pub attitude_to_player: i8,
    pub interactions: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactView {
    pub id: String,
    pub statement: String,
    pub hidden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionView {
    pub key: String,
    pub name: String,
    pub public_goal: String,
}

fn location_key(world: &World, c: &Character) -> Option<String> {
    world.map().location_at(c.position).map(|l| l.key.clone())
}

/// Build the context for `purpose` at the world's current revision.
pub fn build_context(world: &World, purpose: &NarrativePurpose) -> ContextView {
    let role = purpose.role();
    let speaker_id: Option<CharacterId> = match purpose {
        NarrativePurpose::Dialogue { speaker } => Some(*speaker),
        _ => None,
    };
    let speaker = speaker_id.and_then(|id| world.character(id));
    let speaker_location = speaker.and_then(|s| location_key(world, s));

    let characters = world
        .characters()
        .filter(|c| match role {
            // An actor only perceives characters sharing its location.
            NarrativeRole::Actor => location_key(world, c) == speaker_location,
            NarrativeRole::Director | NarrativeRole::Editor => true,
        })
        .take(MAX_CONTEXT_CHARACTERS)
        .map(|c| CharacterView {
            id: c.id.to_string(),
            name: c.identity.name.clone(),
            archetype: c.archetype.to_string(),
            tier: c.tier,
            alive: c.is_alive(),
            location: location_key(world, c),
        })
        .collect();

    // Most recent facts first, filtered by role.
    let mut facts: Vec<FactView> = world
        .facts()
        .rev()
        .filter(|f| match role {
            NarrativeRole::Director | NarrativeRole::Editor => true,
            NarrativeRole::Actor => {
                f.visibility == Visibility::Public
                    || speaker_id.is_some_and(|s| f.known_by.contains(&s))
            }
        })
        .take(MAX_CONTEXT_FACTS)
        .map(|f| FactView {
            id: f.id.to_string(),
            statement: f.statement.clone(),
            hidden: !world.player_knows(f.id),
        })
        .collect();
    facts.reverse();

    let beliefs = world
        .beliefs()
        .filter(|b| speaker_id.is_some_and(|s| b.holder == s))
        .rev()
        .take(MAX_CONTEXT_BELIEFS)
        .map(|b| b.statement.clone())
        .collect();

    let speaker_view = speaker.and_then(|s| {
        let psy = s.psychology.as_ref()?;
        Some(SpeakerView {
            id: s.id.to_string(),
            name: s.identity.name.clone(),
            species: s.identity.species.clone(),
            appearance: s.identity.appearance.clone(),
            voice: s.identity.voice.clone(),
            traits: psy.traits.clone(),
            public_motive: psy.public_motive.clone(),
            private_motive: psy.private_motive.clone(),
            faction: s
                .faction
                .and_then(|f| world.faction(f))
                .map(|f| f.key.clone()),
            attitude_to_player: world.relationship(Party::Character(s.id), Party::Player),
            interactions: s.interactions,
        })
    });

    let director = role == NarrativeRole::Director;
    ContextView {
        revision: world.revision().get(),
        turn: world.turn().get(),
        floor: dungeon404_domain::content::FLOOR_NAME.to_owned(),
        player: PlayerView {
            hp: world.player().hp,
            max_hp: world.player().max_hp,
            location: world
                .map()
                .location_at(world.player().position)
                .map(|l| l.key.clone()),
        },
        characters,
        speaker: speaker_view,
        facts,
        beliefs,
        open_threads: world
            .threads()
            .filter(|t| t.status == dungeon404_domain::knowledge::ThreadStatus::Open)
            .map(|t| t.stakes.clone())
            .collect(),
        archetypes: if director {
            dungeon404_domain::content::ARCHETYPES
                .iter()
                .filter(|a| !a.narrative_tiers.is_empty())
                .map(|a| a.key.to_owned())
                .collect()
        } else {
            Vec::new()
        },
        locations: world
            .map()
            .locations()
            .iter()
            .map(|l| l.key.clone())
            .collect(),
        factions: world
            .factions()
            .map(|f| FactionView {
                key: f.key.clone(),
                name: f.name.clone(),
                public_goal: f.public_goal.clone(),
            })
            .collect(),
        floor_theme: world.floor_theme().map(str::to_owned),
        floor_brief: (*purpose == NarrativePurpose::FloorPreparation).then(|| floor_brief(world)),
    }
}
