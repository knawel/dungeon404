use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::error::DomainError;
use crate::geometry::{Direction, Pos};
use crate::ids::LocationId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tile {
    Floor,
    Wall,
    DoorClosed,
    DoorOpen,
    /// Floor exit. Leaving requires the floor's exit condition.
    Exit,
    /// Walkable but harmful (exposed wiring, leaking coolant).
    Hazard,
}

impl Tile {
    pub const fn is_walkable(self) -> bool {
        matches!(
            self,
            Self::Floor | Self::DoorOpen | Self::Exit | Self::Hazard
        )
    }

    /// Walkable now or after opening a door.
    pub const fn is_traversable(self) -> bool {
        self.is_walkable() || matches!(self, Self::DoorClosed)
    }

    pub const fn glyph(self) -> char {
        match self {
            Self::Floor => '.',
            Self::Wall => '#',
            Self::DoorClosed => '+',
            Self::DoorOpen => '\'',
            Self::Exit => '>',
            Self::Hazard => '^',
        }
    }
}

/// What a room is for. A finite set: the narrative layer may request these,
/// the engine decides where they go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Affordance {
    Lobby,
    Archive,
    Office,
    Storage,
    Vault,
    ServiceCorridor,
    Checkpoint,
}

impl Affordance {
    pub const ALL: [Self; 7] = [
        Self::Lobby,
        Self::Archive,
        Self::Office,
        Self::Storage,
        Self::Vault,
        Self::ServiceCorridor,
        Self::Checkpoint,
    ];

    pub const fn key(self) -> &'static str {
        match self {
            Self::Lobby => "lobby",
            Self::Archive => "archive",
            Self::Office => "office",
            Self::Storage => "storage",
            Self::Vault => "vault",
            Self::ServiceCorridor => "service_corridor",
            Self::Checkpoint => "checkpoint",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Lobby => "Intake Lobby",
            Self::Archive => "Records Archive",
            Self::Office => "Abandoned Office",
            Self::Storage => "Supply Storage",
            Self::Vault => "Evidence Vault",
            Self::ServiceCorridor => "Service Bay",
            Self::Checkpoint => "Exit Checkpoint",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|a| a.key() == key)
    }

    /// Whether the narrative layer may request this affordance for a spare room.
    /// Lobby and checkpoint are placed by the engine on every floor.
    pub const fn is_requestable(self) -> bool {
        !matches!(self, Self::Lobby | Self::Checkpoint)
    }
}

/// A named rectangular region (inclusive bounds).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: LocationId,
    pub key: String,
    pub name: String,
    pub affordance: Affordance,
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
                    '^' => Tile::Hazard,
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

    /// Relabel a location with a new affordance (its key and name follow).
    pub(crate) fn repurpose(&mut self, id: LocationId, affordance: Affordance) -> bool {
        match self.locations.iter_mut().find(|l| l.id == id) {
            Some(l) => {
                l.affordance = affordance;
                l.key = affordance.key().to_owned();
                l.name = affordance.label().to_owned();
                true
            }
            None => false,
        }
    }

    pub(crate) fn with_locations(mut self, locations: Vec<Location>) -> Self {
        self.locations = locations;
        self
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

    pub fn location_by_affordance(&self, a: Affordance) -> Option<&Location> {
        self.locations.iter().find(|l| l.affordance == a)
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

    /// Breadth-first distances from `from` over cells accepted by `passable`
    /// (the start cell is always included). Index: `y * width + x`.
    pub fn distances(&self, from: Pos, passable: impl Fn(Pos) -> bool) -> Vec<Option<u32>> {
        let mut dist = vec![None; self.tiles.len()];
        let Some(start) = self.index(from) else {
            return dist;
        };
        if let Some(d) = dist.get_mut(start) {
            *d = Some(0);
        }
        let mut queue = VecDeque::from([(from, 0u32)]);
        while let Some((p, d)) = queue.pop_front() {
            for dir in Direction::ALL {
                let Some(n) = p.step(dir) else { continue };
                let Some(i) = self.index(n) else { continue };
                if dist.get(i).is_some_and(Option::is_none) && passable(n) {
                    if let Some(slot) = dist.get_mut(i) {
                        *slot = Some(d.saturating_add(1));
                    }
                    queue.push_back((n, d.saturating_add(1)));
                }
            }
        }
        dist
    }

    pub fn distance_at(&self, dist: &[Option<u32>], p: Pos) -> Option<u32> {
        self.index(p).and_then(|i| dist.get(i).copied().flatten())
    }

    /// First step of a shortest path from `from` to any cell for which
    /// `is_goal` holds, moving through `passable` cells. Ties are broken by
    /// direction order, so the result is deterministic.
    pub fn first_step(
        &self,
        from: Pos,
        is_goal: impl Fn(Pos) -> bool,
        passable: impl Fn(Pos) -> bool,
    ) -> Option<Direction> {
        // Search backwards: distances from every goal are expensive, so
        // instead BFS from `from` recording the first direction taken.
        let mut first: Vec<Option<Direction>> = vec![None; self.tiles.len()];
        let mut seen = vec![false; self.tiles.len()];
        let start = self.index(from)?;
        *seen.get_mut(start)? = true;
        let mut queue = VecDeque::from([from]);
        while let Some(p) = queue.pop_front() {
            let pi = self.index(p)?;
            for dir in Direction::ALL {
                let Some(n) = p.step(dir) else { continue };
                let Some(ni) = self.index(n) else { continue };
                if seen.get(ni).copied().unwrap_or(true) {
                    continue;
                }
                let via = if p == from {
                    Some(dir)
                } else {
                    first.get(pi).copied().flatten()
                };
                if is_goal(n) {
                    return via;
                }
                if passable(n) {
                    *seen.get_mut(ni)? = true;
                    *first.get_mut(ni)? = via;
                    queue.push_back(n);
                }
            }
        }
        None
    }
}
