//! Authored content for M0: the Department of Intake test floor, the two
//! initial factions and the archetype slots from docs/WORLD_BIBLE.md.
//!
//! Archetypes are *slots* with mechanical templates; names, motives and
//! secrets are generated at runtime and committed through validated commands.
//! Moving this data to versioned files under `content/` is planned for M1.

use crate::character::{ActionPolicy, Tier};
use crate::geometry::Pos;
use crate::ids::LocationId;
use crate::item::{ItemKind, ItemTemplate};
use crate::map::{Affordance, Location, Map};

/// Version of authored content. Recorded per campaign.
pub const CONTENT_VERSION: &str = "intake-m1.1";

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
    /// Experience for defeating one.
    pub xp: u32,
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
        xp: 15,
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
        xp: 20,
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

const fn item(
    key: &'static str,
    name: &'static str,
    kind: ItemKind,
    quest_target: bool,
    glyph: char,
) -> ItemTemplate {
    ItemTemplate {
        key,
        name,
        kind,
        quest_target,
        glyph,
    }
}

/// The MVP item catalogue (ten templates).
pub const ITEMS: &[ItemTemplate] = &[
    item(
        "checkpoint_pass",
        "Checkpoint pass",
        ItemKind::Key,
        false,
        '=',
    ),
    item(
        "maintenance_keycard",
        "Maintenance keycard",
        ItemKind::Key,
        true,
        '=',
    ),
    item(
        "sealed_report",
        "Sealed report",
        ItemKind::Document,
        true,
        '?',
    ),
    item(
        "audit_ledger",
        "Audit ledger",
        ItemKind::Document,
        true,
        '?',
    ),
    item(
        "signed_waiver",
        "Signed waiver",
        ItemKind::Document,
        true,
        '?',
    ),
    item(
        "sponsor_contract",
        "Sponsor contract",
        ItemKind::Document,
        true,
        '?',
    ),
    item(
        "ration_bar",
        "Ration bar",
        ItemKind::Consumable { heal: 4 },
        false,
        '!',
    ),
    item(
        "first_aid_kit",
        "First-aid kit",
        ItemKind::Consumable { heal: 8 },
        false,
        '!',
    ),
    item("memo", "Unsent memo", ItemKind::Note, false, '?'),
    item(
        "complimentary_mug",
        "Complimentary mug",
        ItemKind::Curio,
        false,
        '~',
    ),
    item(
        "motivational_poster",
        "Motivational poster",
        ItemKind::Curio,
        false,
        '~',
    ),
];

pub fn item_template(key: &str) -> Option<&'static ItemTemplate> {
    ITEMS.iter().find(|t| t.key == key)
}

/// The floor's exit condition: carry this item to the checkpoint.
pub const EXIT_PASS: &str = "checkpoint_pass";
/// Items scattered at genesis besides the pass (placed in non-lobby rooms).
pub const GENESIS_ITEMS: &[&str] = &["ration_bar", "first_aid_kit", "complimentary_mug"];
pub const INVENTORY_CAPACITY: usize = 8;
/// Total quest XP a floor may award.
pub const FLOOR_REWARD_BUDGET: u32 = 100;
pub const MAX_ACTIVE_QUESTS: usize = 3;
/// Item template that carries clues placed by floor preparation.
pub const CLUE_TEMPLATE: &str = "memo";
/// Archetype slots of the Intake floor cast: one character per slot.
pub const FLOOR_CAST_SLOTS: &[&str] = &["clerk", "technician", "competitor", "guard", "broker"];
/// Exactly this many cast members are major; the rest are minor.
pub const FLOOR_MAJORS: usize = 1;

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
    "#....^..#..............#",
    "#.......+...........>..#",
    "#.......#..............#",
    "########################",
];

/// Player start on the authored test layout.
pub const TEST_PLAYER_START: Pos = Pos::new(2, 2);

/// Affordance of the room where the floor's generic enemy spawns.
pub const ENEMY_SPAWN: Affordance = Affordance::Archive;

/// Small hand-made layout kept for rule tests that need fixed positions.
/// Campaigns use [`crate::mapgen`].
pub fn test_floor() -> Map {
    let loc = |id: u32, a: Affordance, min: (u16, u16), max: (u16, u16)| Location {
        id: LocationId::new(id),
        key: a.key().to_owned(),
        name: a.label().to_owned(),
        affordance: a,
        min: Pos::new(min.0, min.1),
        max: Pos::new(max.0, max.1),
    };
    let locations = vec![
        loc(1, Affordance::Lobby, (1, 1), (7, 3)),
        loc(2, Affordance::Archive, (9, 1), (22, 4)),
        loc(3, Affordance::Office, (1, 5), (7, 8)),
        loc(4, Affordance::Checkpoint, (9, 6), (22, 8)),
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
    fn test_floor_is_valid() {
        let map = test_floor();
        assert_eq!(map.tile(TEST_PLAYER_START), Tile::Floor);
        assert_eq!(
            map.location_at(TEST_PLAYER_START).map(|l| l.affordance),
            Some(Affordance::Lobby)
        );
        for loc in map.locations() {
            assert!(
                !map.floor_cells(loc.id).is_empty(),
                "{} has no floor",
                loc.key
            );
        }
        assert!(map.location_by_affordance(ENEMY_SPAWN).is_some());
    }

    #[test]
    fn item_catalogue_is_consistent() {
        assert_eq!(ITEMS.len(), 11);
        assert!(item_template(EXIT_PASS).is_some_and(|t| !t.quest_target));
        for key in GENESIS_ITEMS {
            assert!(item_template(key).is_some(), "{key}");
        }
        let mut keys: Vec<_> = ITEMS.iter().map(|t| t.key).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), ITEMS.len());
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
