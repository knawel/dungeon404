//! Authored content: the versioned `content/` tree (see [`catalog`]) plus a
//! small hand-made layout kept for rule tests.
//!
//! Archetypes are *slots* with mechanical templates; names, motives and
//! secrets are committed through validated commands.

mod catalog;
mod dialogue;
mod economy;
mod endings;
mod knobs;
mod rules;

pub use catalog::{
    Archetype, BossDef, BossModifier, CastDef, Catalog, ClassDef, ClueDef, ContentError, EMBEDDED,
    EMBEDDED_MANIFEST, FLOOR_COUNT, FactionDef, FloorContent, FloorDef, FloorSources, LayoutDef,
    Limits, NegotiationRules, PlayerStats, QuestDef, ReturningDef, Rules, SecretDef, SkillDef,
    SkillEffect, SkillTarget, Sources, StatusRules, catalog, manifest,
};
pub use dialogue::{
    CheckDef, ChoiceDef, Condition, DialogueTree, Effect, ModifierDef, NodeDef, OutcomeDef,
};
pub use economy::{
    AchievementDef, CreditRules, LootBias, LootBoxDef, LootEntry, OfferDef, ShopDef,
};
pub use endings::{EndingDef, Endings, EpilogueDef, EpilogueEntry, RestartLine, TextDef};
pub use knobs::{Disposition, KnobDef, KnobSet, Presence};
pub use rules::{FallbackAdjustment, ReportCondition, RuleDef};

use crate::geometry::Pos;
use crate::ids::LocationId;
use crate::item::ItemTemplate;
use crate::map::{Affordance, Location, Map};

/// Version of authored content. Recorded per campaign; pinned together with
/// the content file hashes in `content/MANIFEST`.
pub const CONTENT_VERSION: &str = "campaign-m5.5";

pub fn archetype(key: &str) -> Option<&'static Archetype> {
    catalog().archetype(key)
}

pub fn skill(key: &str) -> Option<&'static SkillDef> {
    catalog().skill(key)
}

pub fn class(key: &str) -> Option<&'static ClassDef> {
    catalog().class(key)
}

pub fn achievement(key: &str) -> Option<&'static AchievementDef> {
    catalog()
        .floors
        .iter()
        .flat_map(|f| &f.def.achievements)
        .find(|a| a.key == key)
}

pub fn item_template(key: &str) -> Option<&'static ItemTemplate> {
    catalog().item(key)
}

/// The floor at `index` in campaign order.
pub fn floor(index: usize) -> Option<&'static FloorContent> {
    catalog().floor(index)
}

/// The campaign's first floor (validation guarantees there is one).
pub fn first_floor() -> &'static FloorContent {
    match catalog().floors.first() {
        Some(f) => f,
        None => panic!("validated content has no floors"),
    }
}

pub fn rules() -> &'static Rules {
    &catalog().rules
}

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
        assert!(
            map.location_by_affordance(first_floor().def.enemy_spawn)
                .is_some()
        );
    }
}
