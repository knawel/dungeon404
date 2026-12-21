//! Seeded floor construction: rooms, corridors, doors, hazards and an exit.
//!
//! The engine owns layout. The narrative layer may only ask for affordances
//! from the finite [`Affordance`] set; the generator assigns them to rooms or
//! the request is rejected. Every generated floor is checked for reachability.

use crate::error::DomainError;
use crate::geometry::Pos;
use crate::ids::LocationId;
use std::collections::BTreeMap;

use crate::map::{Affordance, Location, Map, Tile};
use crate::rng::RngStream;

/// Bounds for one floor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorSpec {
    pub width: u16,
    pub height: u16,
    pub min_rooms: u8,
    pub max_rooms: u8,
    /// Affordances that must exist besides the lobby and checkpoint.
    pub required: Vec<Affordance>,
    pub hazards: u8,
    /// Room names that replace the generic labels on this floor.
    pub names: BTreeMap<Affordance, String>,
}

impl FloorSpec {
    /// Bounds from an authored floor layout.
    pub fn from_layout(layout: &crate::content::LayoutDef) -> Self {
        Self {
            width: layout.width,
            height: layout.height,
            min_rooms: layout.min_rooms,
            max_rooms: layout.max_rooms,
            required: layout.required_rooms.clone(),
            hazards: layout.hazards,
            names: layout.names.clone(),
        }
    }

    /// The campaign's first floor as authored in `content/`.
    pub fn intake() -> Self {
        Self::from_layout(&crate::content::first_floor().def.layout)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedFloor {
    pub map: Map,
    pub start: Pos,
    pub exit: Pos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rect {
    x: u16,
    y: u16,
    w: u16,
    h: u16,
}

impl Rect {
    fn x2(self) -> u16 {
        self.x + self.w - 1
    }
    fn y2(self) -> u16 {
        self.y + self.h - 1
    }
    fn center(self) -> Pos {
        Pos::new(self.x + self.w / 2, self.y + self.h / 2)
    }
    fn contains(self, p: Pos) -> bool {
        (self.x..=self.x2()).contains(&p.x) && (self.y..=self.y2()).contains(&p.y)
    }
    /// Overlap including a one-cell wall margin.
    fn touches(self, o: Self) -> bool {
        self.x <= o.x2() + 2 && o.x <= self.x2() + 2 && self.y <= o.y2() + 2 && o.y <= self.y2() + 2
    }
}

const MAX_LAYOUT_ATTEMPTS: u32 = 32;
const MAX_PLACEMENTS: u32 = 400;

fn roll(rng: &mut RngStream, lo: u16, hi: u16) -> u16 {
    // Inclusive range; callers guarantee lo <= hi.
    let span = u32::from(hi.saturating_sub(lo)) + 1;
    lo + u16::try_from(rng.below(span)).unwrap_or(0)
}

/// Generate a floor. Deterministic for a given RNG state and spec.
pub fn generate(rng: &mut RngStream, spec: &FloorSpec) -> Result<GeneratedFloor, DomainError> {
    let needed = spec.required.len() + 2;
    if spec.width < 20
        || spec.height < 12
        || usize::from(spec.min_rooms) < needed
        || spec.max_rooms < spec.min_rooms
        || spec.required.iter().any(|a| !a.is_requestable())
    {
        return Err(DomainError::InvalidNarrative(
            "unsatisfiable floor spec".into(),
        ));
    }
    for _ in 0..MAX_LAYOUT_ATTEMPTS {
        if let Some(floor) = attempt(rng, spec)? {
            return Ok(floor);
        }
    }
    Err(DomainError::Corrupt(
        "floor generation exhausted its attempts".into(),
    ))
}

fn attempt(rng: &mut RngStream, spec: &FloorSpec) -> Result<Option<GeneratedFloor>, DomainError> {
    let (w, h) = (spec.width, spec.height);
    let target = usize::from(roll(
        rng,
        u16::from(spec.min_rooms),
        u16::from(spec.max_rooms),
    ));
    let mut rooms: Vec<Rect> = Vec::new();
    for _ in 0..MAX_PLACEMENTS {
        if rooms.len() >= target {
            break;
        }
        let rw = roll(rng, 4, 9);
        let rh = roll(rng, 3, 5);
        let x = roll(rng, 1, w - rw - 1);
        let y = roll(rng, 1, h - rh - 1);
        let r = Rect { x, y, w: rw, h: rh };
        if rooms.iter().all(|o| !o.touches(r)) {
            rooms.push(r);
        }
    }
    if rooms.len() < usize::from(spec.min_rooms) {
        return Ok(None);
    }
    // Left-to-right order gives corridors a readable flow; stable sort.
    rooms.sort_by_key(|r| (r.x, r.y));

    let mut rows: Vec<Vec<Tile>> = vec![vec![Tile::Wall; usize::from(w)]; usize::from(h)];
    let mut set = |p: Pos, t: Tile| {
        if p.x > 0
            && p.y > 0
            && p.x < w - 1
            && p.y < h - 1
            && let Some(cell) = rows
                .get_mut(usize::from(p.y))
                .and_then(|r| r.get_mut(usize::from(p.x)))
        {
            *cell = t;
        }
    };
    for r in &rooms {
        for y in r.y..=r.y2() {
            for x in r.x..=r.x2() {
                set(Pos::new(x, y), Tile::Floor);
            }
        }
    }
    for pair in rooms.windows(2) {
        let (a, b) = (pair[0].center(), pair[1].center());
        let horizontal_first = rng.below(2) == 0;
        let corner = if horizontal_first {
            Pos::new(b.x, a.y)
        } else {
            Pos::new(a.x, b.y)
        };
        for (p, q) in [(a, corner), (corner, b)] {
            for x in p.x.min(q.x)..=p.x.max(q.x) {
                for y in p.y.min(q.y)..=p.y.max(q.y) {
                    set(Pos::new(x, y), Tile::Floor);
                }
            }
        }
    }
    let ascii: Vec<String> = rows
        .iter()
        .map(|r| r.iter().map(|t| t.glyph()).collect())
        .collect();
    let refs: Vec<&str> = ascii.iter().map(String::as_str).collect();
    let mut map = Map::from_ascii(&refs, Vec::new())?;

    // Doors: corridor cells just outside a room, flanked by walls along the room edge.
    let in_any_room = |p: Pos| rooms.iter().any(|r| r.contains(p));
    let mut doors = Vec::new();
    for r in &rooms {
        let ring = (r.x - 1..=r.x2() + 1)
            .flat_map(|x| [Pos::new(x, r.y - 1), Pos::new(x, r.y2() + 1)])
            .chain((r.y..=r.y2()).flat_map(|y| [Pos::new(r.x - 1, y), Pos::new(r.x2() + 1, y)]));
        for p in ring {
            if map.tile(p) != Tile::Floor || in_any_room(p) {
                continue;
            }
            let vertical_edge = p.x == r.x - 1 || p.x == r.x2() + 1;
            let (n1, n2) = if vertical_edge {
                (Pos::new(p.x, p.y - 1), Pos::new(p.x, p.y + 1))
            } else {
                (Pos::new(p.x - 1, p.y), Pos::new(p.x + 1, p.y))
            };
            if map.tile(n1) == Tile::Wall && map.tile(n2) == Tile::Wall {
                doors.push(p);
            }
        }
    }
    // Doors are evaluated in a stable order; skip one that would sit next to
    // another door (two rooms close together), which reads as a double door.
    for d in doors {
        let next_to_door = crate::geometry::Direction::ALL
            .into_iter()
            .filter_map(|dir| d.step(dir))
            .any(|n| map.tile(n) == Tile::DoorClosed);
        if !next_to_door {
            map.set_tile(d, Tile::DoorClosed)?;
        }
    }

    // Lobby is the first room; the checkpoint is the farthest by walking distance.
    let start = rooms[0].center();
    let dist = map.distances(start, |p| map.tile(p).is_traversable());
    let mut order: Vec<(u32, usize)> = Vec::with_capacity(rooms.len());
    for (i, r) in rooms.iter().enumerate() {
        match map.distance_at(&dist, r.center()) {
            Some(d) => order.push((d, i)),
            None => return Ok(None),
        }
    }
    order.sort_unstable();
    let Some(&(_, exit_room)) = order.last() else {
        return Ok(None);
    };
    let exit = rooms[exit_room].center();
    map.set_tile(exit, Tile::Exit)?;

    // Assign affordances: lobby, checkpoint, then requirements nearest-first, rest offices.
    let mut assigned: Vec<Option<Affordance>> = vec![None; rooms.len()];
    assigned[0] = Some(Affordance::Lobby);
    assigned[exit_room] = Some(Affordance::Checkpoint);
    let mut required = spec.required.iter().copied();
    for &(_, i) in &order {
        if assigned[i].is_none() {
            assigned[i] = Some(required.next().unwrap_or(Affordance::Office));
        }
    }
    if required.next().is_some() {
        return Ok(None);
    }
    let mut locations = Vec::with_capacity(rooms.len());
    for (n, (r, a)) in rooms.iter().zip(assigned).enumerate() {
        let affordance = a.unwrap_or(Affordance::Office);
        let same = locations
            .iter()
            .filter(|l: &&Location| l.affordance == affordance)
            .count();
        let label = spec
            .names
            .get(&affordance)
            .map_or(affordance.label(), String::as_str);
        let (key, name) = if same == 0 {
            (affordance.key().to_owned(), label.to_owned())
        } else {
            (
                format!("{}_{}", affordance.key(), same + 1),
                format!("{label} {}", same + 1),
            )
        };
        let id =
            LocationId::new(u32::try_from(n + 1).map_err(|_| DomainError::Overflow("location"))?);
        locations.push(Location {
            id,
            key,
            name,
            affordance,
            min: Pos::new(r.x, r.y),
            max: Pos::new(r.x2(), r.y2()),
        });
    }
    let mut map = map.with_locations(locations);

    // Hazards inside rooms other than lobby and checkpoint, never on a centre
    // (centres anchor corridors) and never isolating anything (they are walkable).
    let candidates: Vec<usize> = (0..rooms.len())
        .filter(|&i| i != 0 && i != exit_room)
        .collect();
    if let Ok(len) = u32::try_from(candidates.len())
        && len > 0
    {
        for _ in 0..spec.hazards {
            let i = candidates[usize::try_from(rng.below(len)).unwrap_or(0)];
            let r = rooms[i];
            let p = Pos::new(roll(rng, r.x, r.x2()), roll(rng, r.y, r.y2()));
            // Never next to a doorway or corridor mouth: a hazard must not
            // be the only way into a room.
            let at_entry = crate::geometry::Direction::ALL
                .into_iter()
                .filter_map(|d| p.step(d))
                .any(|n| {
                    let t = map.tile(n);
                    t == Tile::DoorClosed || (t == Tile::Floor && !in_any_room(n))
                });
            if p != r.center() && !at_entry && map.tile(p) == Tile::Floor {
                map.set_tile(p, Tile::Hazard)?;
            }
        }
    }

    // Final validation: every room and the exit reachable from the start
    // without stepping on a hazard.
    let dist = map.distances(start, |p| {
        let t = map.tile(p);
        t.is_traversable() && t != Tile::Hazard
    });
    let all_reachable = rooms
        .iter()
        .all(|r| map.distance_at(&dist, r.center()).is_some())
        && map.distance_at(&dist, exit).is_some();
    Ok(all_reachable.then_some(GeneratedFloor { map, start, exit }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::StreamKind;

    #[test]
    fn generates_connected_floors() {
        for seed in 0..500 {
            let mut rng = RngStream::new(seed, StreamKind::MapGen);
            let f = generate(&mut rng, &FloorSpec::intake()).expect("floor");
            assert_eq!(f.map.tile(f.exit), Tile::Exit);
            for y in 0..f.map.height() {
                for x in 0..f.map.width() {
                    let p = Pos::new(x, y);
                    if f.map.tile(p) == Tile::DoorClosed {
                        let adjacent_door = crate::geometry::Direction::ALL
                            .into_iter()
                            .filter_map(|d| p.step(d))
                            .any(|n| f.map.tile(n) == Tile::DoorClosed);
                        assert!(!adjacent_door, "seed {seed}: double door at {p:?}");
                    }
                }
            }
            assert!(f.map.location_by_affordance(Affordance::Archive).is_some());
            assert!(f.map.location_by_affordance(Affordance::Lobby).is_some());
            let d = f.map.distances(f.start, |p| {
                let t = f.map.tile(p);
                t.is_traversable() && t != Tile::Hazard
            });
            for l in f.map.locations() {
                assert!(
                    f.map
                        .floor_cells(l.id)
                        .iter()
                        .any(|c| f.map.distance_at(&d, *c).is_some()),
                    "seed {seed}: {} unreachable",
                    l.key
                );
            }
        }
    }

    #[test]
    fn generation_is_deterministic() {
        let mut a = RngStream::new(42, StreamKind::MapGen);
        let mut b = RngStream::new(42, StreamKind::MapGen);
        let spec = FloorSpec::intake();
        assert_eq!(generate(&mut a, &spec), generate(&mut b, &spec));
    }

    #[test]
    fn rejects_unsatisfiable_specs() {
        let mut rng = RngStream::new(1, StreamKind::MapGen);
        let mut spec = FloorSpec::intake();
        spec.required = vec![Affordance::Checkpoint];
        assert!(generate(&mut rng, &spec).is_err());
        let mut spec = FloorSpec::intake();
        spec.required = vec![Affordance::Vault; 9];
        assert!(generate(&mut rng, &spec).is_err());
    }
}
