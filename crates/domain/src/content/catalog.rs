//! Authored content catalogue loaded from the versioned `content/` tree.
//!
//! The TOML files are embedded at compile time, so the domain does no IO and
//! replay always sees the content the binary was built with. Parsing rejects
//! unknown fields; [`Catalog::from_sources`] then checks cross-references.
//! `content/MANIFEST` pins a hash of every file together with
//! [`super::CONTENT_VERSION`], so a content change cannot ship without a
//! deliberate version decision.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde::Deserialize;
use thiserror::Error;

use crate::character::{ActionPolicy, Tier};
use crate::item::{ItemKind, ItemTemplate};
use crate::map::Affordance;

/// Raw text of each content file, by path relative to `content/`.
#[derive(Debug, Clone, Copy)]
pub struct Sources<'a> {
    pub factions: &'a str,
    pub rules: &'a str,
    pub archetypes: &'a str,
    pub items: &'a str,
    pub floor: &'a str,
}

/// The content compiled into this binary.
pub const EMBEDDED: Sources<'static> = Sources {
    factions: include_str!("../../../../content/world/factions.toml"),
    rules: include_str!("../../../../content/mechanics/rules.toml"),
    archetypes: include_str!("../../../../content/mechanics/archetypes.toml"),
    items: include_str!("../../../../content/mechanics/items.toml"),
    floor: include_str!("../../../../content/floors/intake/floor.toml"),
};

impl<'a> Sources<'a> {
    /// Every file with its path, in manifest order.
    pub fn files(&self) -> [(&'static str, &'a str); 5] {
        [
            ("world/factions.toml", self.factions),
            ("mechanics/rules.toml", self.rules),
            ("mechanics/archetypes.toml", self.archetypes),
            ("mechanics/items.toml", self.items),
            ("floors/intake/floor.toml", self.floor),
        ]
    }
}

/// The manifest compiled into this binary.
pub const EMBEDDED_MANIFEST: &str = include_str!("../../../../content/MANIFEST");

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContentError {
    #[error("{file}: {message}")]
    Parse { file: &'static str, message: String },
    #[error("duplicate {kind} key {key:?}")]
    Duplicate { kind: &'static str, key: String },
    #[error("{owner}: unknown {kind} {key:?}")]
    UnknownRef {
        owner: String,
        kind: &'static str,
        key: String,
    },
    #[error("{0}")]
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactionDef {
    pub key: String,
    pub name: String,
    pub public_goal: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archetype {
    pub key: String,
    pub label: String,
    /// Tiers that may be created from this archetype by narrative commands.
    pub narrative_tiers: Vec<Tier>,
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
    pub policy: ActionPolicy,
    #[serde(default)]
    pub default_faction: Option<String>,
    pub glyph: char,
    /// Experience for defeating one.
    pub xp: u32,
}

/// Player starting statistics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerStats {
    pub max_hp: u16,
    pub attack_bonus: u8,
    pub armor: u8,
    pub damage_die: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub inventory_capacity: usize,
    pub max_active_quests: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub player: PlayerStats,
    pub limits: Limits,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FloorDef {
    pub name: String,
    /// Exit condition: carry this item to the checkpoint.
    pub exit_pass: String,
    /// Items scattered at genesis besides the pass.
    pub genesis_items: Vec<String>,
    /// Affordance of the room where the floor's generic enemy spawns.
    pub enemy_spawn: Affordance,
    /// Archetype of that enemy.
    pub enemy: String,
    /// Total quest XP the floor may award.
    pub reward_budget: u32,
    /// Item template that carries clues.
    pub clue_template: String,
    /// One cast member per archetype slot.
    pub cast_slots: Vec<String>,
    /// Exactly this many cast members are major.
    pub majors: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemDef {
    key: String,
    name: String,
    kind: ItemKind,
    #[serde(default)]
    quest_target: bool,
    glyph: char,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FactionFile {
    faction: Vec<FactionDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ArchetypeFile {
    archetype: Vec<Archetype>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    item: Vec<ItemDef>,
}

/// Validated authored content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub factions: Vec<FactionDef>,
    pub archetypes: Vec<Archetype>,
    pub items: Vec<ItemTemplate>,
    pub rules: Rules,
    pub floor: FloorDef,
}

fn parse<T: for<'de> Deserialize<'de>>(file: &'static str, text: &str) -> Result<T, ContentError> {
    toml::from_str(text).map_err(|e| ContentError::Parse {
        file,
        message: e.to_string(),
    })
}

fn unique<'k>(
    kind: &'static str,
    keys: impl IntoIterator<Item = &'k str>,
) -> Result<(), ContentError> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if key.is_empty() {
            return Err(ContentError::Invalid(format!("empty {kind} key")));
        }
        if !seen.insert(key) {
            return Err(ContentError::Duplicate {
                kind,
                key: key.to_owned(),
            });
        }
    }
    Ok(())
}

impl Catalog {
    pub fn from_sources(src: &Sources<'_>) -> Result<Self, ContentError> {
        let factions = parse::<FactionFile>("world/factions.toml", src.factions)?.faction;
        let rules = parse::<Rules>("mechanics/rules.toml", src.rules)?;
        let archetypes =
            parse::<ArchetypeFile>("mechanics/archetypes.toml", src.archetypes)?.archetype;
        let items = parse::<ItemFile>("mechanics/items.toml", src.items)?
            .item
            .into_iter()
            .map(|d| ItemTemplate {
                key: d.key,
                name: d.name,
                kind: d.kind,
                quest_target: d.quest_target,
                glyph: d.glyph,
            })
            .collect();
        let floor = parse::<FloorDef>("floors/intake/floor.toml", src.floor)?;
        let catalog = Self {
            factions,
            archetypes,
            items,
            rules,
            floor,
        };
        catalog.validate()?;
        Ok(catalog)
    }

    pub fn archetype(&self, key: &str) -> Option<&Archetype> {
        self.archetypes.iter().find(|a| a.key == key)
    }

    pub fn item(&self, key: &str) -> Option<&ItemTemplate> {
        self.items.iter().find(|t| t.key == key)
    }

    pub fn faction(&self, key: &str) -> Option<&FactionDef> {
        self.factions.iter().find(|f| f.key == key)
    }

    fn validate(&self) -> Result<(), ContentError> {
        unique("faction", self.factions.iter().map(|f| f.key.as_str()))?;
        unique("archetype", self.archetypes.iter().map(|a| a.key.as_str()))?;
        unique("item", self.items.iter().map(|t| t.key.as_str()))?;

        for a in &self.archetypes {
            if let Some(f) = &a.default_faction {
                self.require_faction(&a.key, f)?;
            }
            if a.max_hp == 0 || a.damage_die == 0 {
                return Err(ContentError::Invalid(format!(
                    "archetype {}: max_hp and damage_die must be positive",
                    a.key
                )));
            }
        }
        for t in &self.items {
            if let ItemKind::Consumable { heal: 0 } = t.kind {
                return Err(ContentError::Invalid(format!(
                    "item {}: a consumable must heal",
                    t.key
                )));
            }
        }
        let p = &self.rules.player;
        if p.max_hp == 0 || p.damage_die == 0 {
            return Err(ContentError::Invalid(
                "player max_hp and damage_die must be positive".into(),
            ));
        }
        if self.rules.limits.inventory_capacity == 0 || self.rules.limits.max_active_quests == 0 {
            return Err(ContentError::Invalid("limits must be positive".into()));
        }
        self.validate_floor()
    }

    fn validate_floor(&self) -> Result<(), ContentError> {
        let f = &self.floor;
        let owner = "floors/intake";
        let pass = self.require_item(owner, &f.exit_pass)?;
        if pass.quest_target || pass.kind != ItemKind::Key {
            return Err(ContentError::Invalid(format!(
                "{owner}: exit pass {} must be a key that is not a quest target",
                f.exit_pass
            )));
        }
        for key in &f.genesis_items {
            self.require_item(owner, key)?;
        }
        if self.require_item(owner, &f.clue_template)?.kind != ItemKind::Note {
            return Err(ContentError::Invalid(format!(
                "{owner}: clue template {} must be a note",
                f.clue_template
            )));
        }
        let enemy = self.require_archetype(owner, &f.enemy)?;
        if enemy.policy != ActionPolicy::HostileMelee {
            return Err(ContentError::Invalid(format!(
                "{owner}: enemy {} must be hostile",
                f.enemy
            )));
        }
        unique("cast slot", f.cast_slots.iter().map(String::as_str))?;
        for slot in &f.cast_slots {
            let a = self.require_archetype(owner, slot)?;
            if !a.narrative_tiers.contains(&Tier::Major)
                || !a.narrative_tiers.contains(&Tier::Minor)
            {
                return Err(ContentError::Invalid(format!(
                    "{owner}: cast slot {slot} must allow major and minor tiers"
                )));
            }
        }
        if f.majors > f.cast_slots.len() {
            return Err(ContentError::Invalid(format!(
                "{owner}: more majors than cast slots"
            )));
        }
        Ok(())
    }

    fn require_item(&self, owner: &str, key: &str) -> Result<&ItemTemplate, ContentError> {
        self.item(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "item",
            key: key.to_owned(),
        })
    }

    fn require_archetype(&self, owner: &str, key: &str) -> Result<&Archetype, ContentError> {
        self.archetype(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "archetype",
            key: key.to_owned(),
        })
    }

    fn require_faction(&self, owner: &str, key: &str) -> Result<&FactionDef, ContentError> {
        self.faction(key).ok_or_else(|| ContentError::UnknownRef {
            owner: owner.to_owned(),
            kind: "faction",
            key: key.to_owned(),
        })
    }
}

/// Manifest text for `sources`: the content version, then one
/// `<fnv1a-64 hex>  <path>` line per file.
pub fn manifest(version: &str, sources: &Sources<'_>) -> String {
    let mut out = format!("version {version}\n");
    for (path, text) in sources.files() {
        let hash = crate::hash::StateHash::of_bytes(text.as_bytes());
        out.push_str(&format!("{hash}  {path}\n"));
    }
    out
}

/// The embedded catalogue, parsed and validated once.
///
/// # Panics
/// If the embedded content is invalid. That is a build defect, caught by the
/// `embedded_content_is_valid` test before release.
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| match Catalog::from_sources(&EMBEDDED) {
        Ok(c) => c,
        Err(e) => panic!("embedded content is invalid: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_content_is_valid() {
        let c = Catalog::from_sources(&EMBEDDED).expect("valid content");
        assert_eq!(c.items.len(), 11);
        assert_eq!(c.factions.len(), 2);
        assert_eq!(c.floor.cast_slots.len(), 5);
    }

    #[test]
    fn manifest_matches_content_and_version() {
        let expected = manifest(super::super::CONTENT_VERSION, &EMBEDDED);
        if std::env::var_os("DUNGEON404_UPDATE_FIXTURES").is_some() {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/MANIFEST");
            std::fs::write(path, &expected).expect("write manifest");
            return;
        }
        assert_eq!(
            EMBEDDED_MANIFEST, expected,
            "content/ changed: if rules or state change, bump CONTENT_VERSION and \
             regenerate the replay fixture; then regenerate the manifest with \
             DUNGEON404_UPDATE_FIXTURES=1"
        );
    }

    fn with(edit: impl FnOnce(&mut Sources<'static>)) -> Result<Catalog, ContentError> {
        let mut s = EMBEDDED;
        edit(&mut s);
        Catalog::from_sources(&s)
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    #[test]
    fn rejects_unknown_fields() {
        let r = with(|s| s.rules = leak(format!("{}\nsurprise = 1\n", EMBEDDED.rules)));
        assert!(matches!(r, Err(ContentError::Parse { .. })), "{r:?}");
    }

    #[test]
    fn rejects_duplicate_keys() {
        let dup = "\n[[item]]\nkey = \"memo\"\nname = \"Again\"\nkind = \"note\"\nglyph = \"?\"\n";
        let r = with(|s| s.items = leak(format!("{}{dup}", EMBEDDED.items)));
        assert_eq!(
            r,
            Err(ContentError::Duplicate {
                kind: "item",
                key: "memo".into()
            })
        );
    }

    #[test]
    fn rejects_broken_references() {
        let r = with(|s| {
            s.floor = leak(EMBEDDED.floor.replace(
                "exit_pass = \"checkpoint_pass\"",
                "exit_pass = \"golden_ticket\"",
            ));
        });
        assert!(
            matches!(r, Err(ContentError::UnknownRef { kind: "item", .. })),
            "{r:?}"
        );

        let r = with(|s| {
            s.archetypes = leak(
                EMBEDDED
                    .archetypes
                    .replace("\"maintenance_collective\"", "\"night_shift\""),
            );
        });
        assert!(
            matches!(
                r,
                Err(ContentError::UnknownRef {
                    kind: "faction",
                    ..
                })
            ),
            "{r:?}"
        );

        let r = with(|s| s.floor = leak(EMBEDDED.floor.replace("\"broker\"]", "\"wizard\"]")));
        assert!(
            matches!(
                r,
                Err(ContentError::UnknownRef {
                    kind: "archetype",
                    ..
                })
            ),
            "{r:?}"
        );
    }

    #[test]
    fn rejects_semantic_errors() {
        let r = with(|s| {
            s.floor = leak(
                EMBEDDED
                    .floor
                    .replace("clue_template = \"memo\"", "clue_template = \"ration_bar\""),
            );
        });
        assert!(matches!(r, Err(ContentError::Invalid(_))), "{r:?}");

        let r = with(|s| {
            s.floor = leak(
                EMBEDDED
                    .floor
                    .replace("enemy = \"maintenance_drone\"", "enemy = \"clerk\""),
            );
        });
        assert!(matches!(r, Err(ContentError::Invalid(_))), "{r:?}");
    }
}
