//! Authored content for M0: the Department of Intake test floor, the two
//! initial factions and the archetype slots from docs/WORLD_BIBLE.md.
//!
//! Archetypes are *slots* with mechanical templates; names, motives and
//! secrets are generated at runtime and committed through validated commands.
//! Moving this data to versioned files under `content/` is planned for M1.

use crate::character::{ActionPolicy, Tier};
use crate::geometry::Pos;
use crate::ids::LocationId;
use crate::map::{Location, Map};

/// Version of authored content. Recorded per campaign.
pub const CONTENT_VERSION: &str = "intake-m0.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Archetype {
    pub key: &'static str,
    pub label: &'static str,
    /// Tiers that may be created from this archetype by narrative commands.
    pub narrative_tiers: &'static [Tier],
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
    pub policy: ActionPolicy,
    pub default_faction: Option<&'static str>,
    pub glyph: char,
}

const NPC_TIERS: &[Tier] = &[Tier::Major, Tier::Minor];

pub const ARCHETYPES: &[Archetype] = &[
    npc("clerk", "Intake clerk", Some("broadcast_office"), 'C'),
    npc(
        "technician",
        "Technician",
        Some("maintenance_collective"),
        'T',
    ),
    npc("competitor", "Competitor", None, 'P'),
    npc("guard", "Checkpoint guard", Some("broadcast_office"), 'G'),
    npc("broker", "Sponsor broker", None, 'B'),
    Archetype {
        key: "maintenance_drone",
        label: "Maintenance drone",
        narrative_tiers: &[],
        max_hp: 6,
        attack_bonus: 2,
        armor: 1,
        damage_die: 3,
        policy: ActionPolicy::HostileMelee,
        default_faction: None,
        glyph: 'd',
    },
];

const fn npc(
    key: &'static str,
    label: &'static str,
    faction: Option<&'static str>,
    glyph: char,
) -> Archetype {
    Archetype {
        key,
        label,
        narrative_tiers: NPC_TIERS,
        max_hp: 10,
        attack_bonus: 1,
        armor: 1,
        damage_die: 4,
        policy: ActionPolicy::Passive,
        default_faction: faction,
        glyph,
    }
}

pub fn archetype(key: &str) -> Option<&'static Archetype> {
    ARCHETYPES.iter().find(|a| a.key == key)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactionDef {
    pub key: &'static str,
    pub name: &'static str,
    pub public_goal: &'static str,
}

pub const FACTIONS: &[FactionDef] = &[
    FactionDef {
        key: "maintenance_collective",
        name: "Maintenance Collective",
        public_goal: "Autonomy and safe working conditions for the people who keep the dungeon running.",
    },
    FactionDef {
        key: "broadcast_office",
        name: "Broadcast Office",
        public_goal: "Ratings, sponsor satisfaction and strict contract compliance.",
    },
];

/// Player starting statistics (classes arrive in M3).
pub const PLAYER_MAX_HP: u16 = 20;
pub const PLAYER_ATTACK_BONUS: u8 = 3;
pub const PLAYER_ARMOR: u8 = 1;
pub const PLAYER_DAMAGE_DIE: u8 = 6;

pub const FLOOR_NAME: &str = "Department of Intake";

const INTAKE_ROWS: &[&str] = &[
    "########################",
    "#.......#..............#",
    "#.@.....+..............#",
    "#.......#..............#",
    "###+#####..............#",
    "#.......######+#########",
    "#.......#..............#",
    "#.......+...........>..#",
    "#.......#..............#",
    "########################",
];

pub const PLAYER_START: Pos = Pos::new(2, 2);

/// Location where the generic enemy of the test floor spawns.
pub const ENEMY_SPAWN_LOCATION: &str = "archive";

pub fn intake_floor() -> Map {
    let loc = |id: u32, key: &str, name: &str, min: (u16, u16), max: (u16, u16)| Location {
        id: LocationId::new(id),
        key: key.to_owned(),
        name: name.to_owned(),
        min: Pos::new(min.0, min.1),
        max: Pos::new(max.0, max.1),
    };
    let locations = vec![
        loc(1, "intake_lobby", "Intake Lobby", (1, 1), (7, 3)),
        loc(2, "archive", "Records Archive", (9, 1), (22, 4)),
        loc(3, "offices", "Abandoned Offices", (1, 5), (7, 8)),
        loc(4, "checkpoint", "Exit Checkpoint", (9, 6), (22, 8)),
    ];
    // The layout is a compile-time constant validated by tests; a failure here
    // is a programming error in authored content.
    match Map::from_ascii(INTAKE_ROWS, locations) {
        Ok(map) => map,
        Err(e) => panic!("authored intake floor is invalid: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::Tile;

    #[test]
    fn intake_floor_is_valid() {
        let map = intake_floor();
        assert_eq!(map.tile(PLAYER_START), Tile::Floor);
        assert_eq!(
            map.location_at(PLAYER_START).map(|l| l.key.as_str()),
            Some("intake_lobby")
        );
        for loc in map.locations() {
            assert!(
                !map.floor_cells(loc.id).is_empty(),
                "{} has no floor",
                loc.key
            );
        }
        assert!(map.location_by_key(ENEMY_SPAWN_LOCATION).is_some());
    }

    #[test]
    fn archetype_factions_exist() {
        for a in ARCHETYPES {
            if let Some(f) = a.default_faction {
                assert!(FACTIONS.iter().any(|d| d.key == f), "{f}");
            }
        }
    }
}
