use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::geometry::Pos;
use crate::ids::LocationId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tile {
    Floor,
    Wall,
    DoorClosed,
    DoorOpen,
    /// Floor exit. Its unlock condition arrives with floor transitions (M1).
    Exit,
}

impl Tile {
    pub const fn is_walkable(self) -> bool {
        matches!(self, Self::Floor | Self::DoorOpen | Self::Exit)
    }

    pub const fn glyph(self) -> char {
        match self {
            Self::Floor => '.',
            Self::Wall => '#',
            Self::DoorClosed => '+',
            Self::DoorOpen => '\'',
            Self::Exit => '>',
        }
    }
}

/// A named rectangular region (inclusive bounds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: LocationId,
    pub key: String,
    pub name: String,
    pub min: Pos,
    pub max: Pos,
}

impl Location {
    pub fn contains(&self, p: Pos) -> bool {
        (self.min.x..=self.max.x).contains(&p.x) && (self.min.y..=self.max.y).contains(&p.y)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map {
    width: u16,
    height: u16,
    tiles: Vec<Tile>,
    locations: Vec<Location>,
}

impl Map {
    /// Build a map from ASCII rows. `@` marks floor (used for the start
    /// position by content), other glyphs follow [`Tile::glyph`].
    pub fn from_ascii(rows: &[&str], locations: Vec<Location>) -> Result<Self, DomainError> {
        let height = u16::try_from(rows.len()).map_err(|_| DomainError::Overflow("map height"))?;
        let width = rows.first().map_or(0, |r| r.chars().count());
        let width = u16::try_from(width).map_err(|_| DomainError::Overflow("map width"))?;
        let mut tiles = Vec::with_capacity(usize::from(width) * usize::from(height));
        for row in rows {
            if row.chars().count() != usize::from(width) {
                return Err(DomainError::Corrupt("ragged map row".into()));
            }
            for c in row.chars() {
                tiles.push(match c {
                    '.' | '@' => Tile::Floor,
                    '#' => Tile::Wall,
                    '+' => Tile::DoorClosed,
                    '\'' => Tile::DoorOpen,
                    '>' => Tile::Exit,
                    other => {
                        return Err(DomainError::Corrupt(format!("unknown map glyph {other:?}")));
                    }
                });
            }
        }
        Ok(Self {
            width,
            height,
            tiles,
            locations,
        })
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    fn index(&self, p: Pos) -> Option<usize> {
        (p.x < self.width && p.y < self.height)
            .then(|| usize::from(p.y) * usize::from(self.width) + usize::from(p.x))
    }

    /// Tile at `p`; out-of-bounds reads as wall.
    pub fn tile(&self, p: Pos) -> Tile {
        self.index(p)
            .and_then(|i| self.tiles.get(i).copied())
            .unwrap_or(Tile::Wall)
    }

    pub(crate) fn set_tile(&mut self, p: Pos, tile: Tile) -> Result<(), DomainError> {
        let i = self
            .index(p)
            .ok_or_else(|| DomainError::Corrupt("tile out of bounds".into()))?;
        let slot = self
            .tiles
            .get_mut(i)
            .ok_or_else(|| DomainError::Corrupt("tile out of bounds".into()))?;
        *slot = tile;
        Ok(())
    }

    pub fn locations(&self) -> &[Location] {
        &self.locations
    }

    pub fn location(&self, id: LocationId) -> Option<&Location> {
        self.locations.iter().find(|l| l.id == id)
    }

    pub fn location_by_key(&self, key: &str) -> Option<&Location> {
        self.locations.iter().find(|l| l.key == key)
    }

    pub fn location_at(&self, p: Pos) -> Option<&Location> {
        self.locations.iter().find(|l| l.contains(p))
    }

    /// Walkable positions of a location in row-major (stable) order.
    pub fn floor_cells(&self, id: LocationId) -> Vec<Pos> {
        let Some(loc) = self.location(id) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for y in loc.min.y..=loc.max.y {
            for x in loc.min.x..=loc.max.x {
                let p = Pos::new(x, y);
                if self.tile(p) == Tile::Floor {
                    out.push(p);
                }
            }
        }
        out
    }
}
