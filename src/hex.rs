use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::{Add, Sub};

const SQRT3: f32 = 1.732_050_8;

/// Axial coordinates on a pointy-top hex grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hex {
    pub q: i32,
    pub r: i32,
}

const DIRECTIONS: [(i32, i32); 6] = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];

impl Hex {
    pub const fn new(q: i32, r: i32) -> Self {
        Hex { q, r }
    }

    pub fn neighbors(self) -> [Hex; 6] {
        DIRECTIONS.map(|(dq, dr)| Hex::new(self.q + dq, self.r + dr))
    }

    pub fn distance(self, other: Hex) -> u32 {
        let dq = self.q - other.q;
        let dr = self.r - other.r;
        ((dq.abs() + dr.abs() + (dq + dr).abs()) / 2) as u32
    }

    /// Pixel position of the hex centre, where `size` is the centre-to-corner radius.
    pub fn to_pixel(self, size: f32) -> (f32, f32) {
        let x = size * SQRT3 * (self.q as f32 + self.r as f32 / 2.0);
        let y = size * 1.5 * self.r as f32;
        (x, y)
    }

    pub fn from_pixel(x: f32, y: f32, size: f32) -> Hex {
        let q = (SQRT3 / 3.0 * x - y / 3.0) / size;
        let r = (2.0 / 3.0 * y) / size;
        cube_round(q, r)
    }

    /// Odd-row offset coordinates, which make hand-authored rectangular rooms easy to write.
    #[cfg(test)]
    pub fn from_offset(col: i32, row: i32) -> Hex {
        Hex::new(col - (row - (row & 1)) / 2, row)
    }

    /// `turns` sixths of a turn about the origin, via cube (q, r, s) -> (-r, -s, -q).
    pub fn rotate(self, turns: u8) -> Hex {
        (0..turns % 6).fold(self, |h, _| Hex::new(-h.r, h.q + h.r))
    }
}

impl Add for Hex {
    type Output = Hex;
    fn add(self, o: Hex) -> Hex {
        Hex::new(self.q + o.q, self.r + o.r)
    }
}

impl Sub for Hex {
    type Output = Hex;
    fn sub(self, o: Hex) -> Hex {
        Hex::new(self.q - o.q, self.r - o.r)
    }
}

fn cube_round(fq: f32, fr: f32) -> Hex {
    let fs = -fq - fr;
    let (mut q, mut r, s) = (fq.round(), fr.round(), fs.round());
    let (dq, dr, ds) = ((q - fq).abs(), (r - fr).abs(), (s - fs).abs());
    if dq > dr && dq > ds {
        q = -r - s;
    } else if dr > ds {
        r = -q - s;
    }
    Hex::new(q as i32, r as i32)
}

/// What stands on a board hex. A hex absent from the board is void.
///
/// Cover is part of the board surface, so it is framed and drawn like a tile, but nothing
/// can stand on it or walk through it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Terrain {
    Open,
    Cover,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cell {
    pub terrain: Terrain,
    /// Which placed piece this hex came from, in placement order. Drawing only.
    pub piece: u8,
}

/// BTreeMap, not HashMap: generation and deployment walk the board and must replay from a
/// seed, and HashMap order differs per process.
pub struct Board {
    cells: BTreeMap<Hex, Cell>,
}

/// Where each side starts: distinct open hexes in one walkable area.
#[derive(Debug)]
pub struct Deployment {
    pub explorers: Vec<Hex>,
    pub drones: Vec<Hex>,
}

impl Board {
    /// Later entries for the same hex win.
    pub fn new(cells: impl IntoIterator<Item = (Hex, Cell)>) -> Board {
        Board { cells: cells.into_iter().collect() }
    }

    /// `None` for void.
    pub fn terrain(&self, hex: Hex) -> Option<Terrain> {
        self.cells.get(&hex).map(|c| c.terrain)
    }

    /// Every board hex, cover included, in `Hex` order.
    pub fn cells(&self) -> impl Iterator<Item = (Hex, Cell)> + '_ {
        self.cells.iter().map(|(&h, &c)| (h, c))
    }

    /// Start positions, with no RNG because the map is already random. Explorers cluster at
    /// one end of the board's longest walk; drones spread out, each placed as far by walking
    /// distance from every unit so far as the board allows.
    ///
    /// Panics if the open area holding the first open hex has fewer than `explorers + drones`
    /// hexes. `map::generate` guarantees far more.
    pub fn deployment(&self, explorers: usize, drones: usize) -> Deployment {
        let none = HashSet::new();
        let open: Vec<Hex> = self.cells().filter(|(_, c)| c.terrain == Terrain::Open).map(|(h, _)| h).collect();
        let farthest = |dist: &HashMap<Hex, u32>| {
            let best = open.iter().filter(|h| dist.contains_key(h)).max_by_key(|&&h| (dist[&h], Reverse(h)));
            *best.expect("a board with open floor")
        };
        let end = farthest(&self.walk_distances(&[open[0]], u32::MAX, &none));
        let from_end = self.walk_distances(&[end], u32::MAX, &none);
        let mut nearest: Vec<Hex> = open.iter().copied().filter(|h| from_end.contains_key(h)).collect();
        nearest.sort_by_key(|h| (from_end[h], *h));
        assert!(nearest.len() >= explorers + drones, "{} open hexes cannot fit {explorers} + {drones} units", nearest.len());
        nearest.truncate(explorers);

        let mut dist = self.walk_distances(&nearest, u32::MAX, &none);
        let mut placed = Vec::new();
        for _ in 0..drones {
            let d = farthest(&dist);
            for (h, n) in self.walk_distances(&[d], u32::MAX, &none) {
                dist.entry(h).and_modify(|old| *old = (*old).min(n));
            }
            placed.push(d);
        }
        Deployment { explorers: nearest, drones: placed }
    }

    /// Three rooms joined into a loop by corridors. A fixed fixture, so view and HUD tests
    /// assert against known geometry rather than whatever the catalogue produces.
    #[cfg(test)]
    pub fn dungeon() -> Board {
        let mut floor = Vec::new();
        let mut rect = |col0: i32, row0: i32, w: i32, h: i32| {
            for row in row0..row0 + h {
                for col in col0..col0 + w {
                    floor.push(Hex::from_offset(col, row));
                }
            }
        };
        rect(0, 0, 5, 5); // west room
        rect(5, 2, 4, 1); // corridor west -> east
        rect(9, 0, 6, 5); // east room
        rect(11, 5, 1, 3); // corridor east -> south
        rect(8, 8, 7, 4); // south room
        rect(2, 5, 1, 5); // corridor west -> south
        rect(3, 9, 5, 1);
        Board::new(floor.into_iter().map(|h| (h, Cell { terrain: Terrain::Open, piece: 0 })))
    }

    /// The one place movement legality is decided.
    fn walkable(&self, hex: Hex, blocked: &HashSet<Hex>) -> bool {
        self.terrain(hex) == Some(Terrain::Open) && !blocked.contains(&hex)
    }

    /// Hexes reachable from `from` in at most `max_steps` steps, not counting `from` itself.
    pub fn reachable(&self, from: Hex, max_steps: u32, blocked: &HashSet<Hex>) -> HashSet<Hex> {
        let mut out: HashSet<Hex> = self.walk_distances(&[from], max_steps, blocked).into_keys().collect();
        out.remove(&from);
        out
    }

    /// Steps from the nearest of `from`, which count as reached even when blocked.
    fn walk_distances(&self, from: &[Hex], max_steps: u32, blocked: &HashSet<Hex>) -> HashMap<Hex, u32> {
        let mut dist: HashMap<Hex, u32> = from.iter().map(|&h| (h, 0)).collect();
        let mut queue: VecDeque<Hex> = from.iter().copied().collect();
        while let Some(cur) = queue.pop_front() {
            let d = dist[&cur];
            if d == max_steps {
                continue;
            }
            for n in cur.neighbors() {
                if self.walkable(n, blocked) && !dist.contains_key(&n) {
                    dist.insert(n, d + 1);
                    queue.push_back(n);
                }
            }
        }
        dist
    }

    /// The hex within `max_steps` of `from` that is closest to `target` by walking distance.
    /// Returns `from` when no reachable hex gets any closer.
    pub fn step_toward(
        &self,
        from: Hex,
        target: Hex,
        max_steps: u32,
        blocked: &HashSet<Hex>,
    ) -> Hex {
        // Walking distance is measured from the target, so the target's own (occupied) hex
        // must be allowed as the BFS origin.
        let to_target = self.walk_distances(&[target], u32::MAX, blocked);
        let score = |h: Hex| {
            (
                to_target.get(&h).copied().unwrap_or(u32::MAX),
                h.distance(target),
            )
        };
        let mut best = from;
        let mut candidates: Vec<Hex> = self
            .reachable(from, max_steps, blocked)
            .into_iter()
            .collect();
        candidates.sort();
        for h in candidates {
            if score(h) < score(best) {
                best = h;
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line_board(len: i32) -> Board {
        Board::new((0..len).map(|q| (Hex::new(q, 0), Cell { terrain: Terrain::Open, piece: 0 })))
    }

    #[test]
    fn neighbors_are_all_at_distance_one_and_distinct() {
        let h = Hex::new(2, -1);
        let ns = h.neighbors();
        assert!(ns.iter().all(|n| h.distance(*n) == 1));
        assert_eq!(ns.iter().collect::<HashSet<_>>().len(), 6);
    }

    #[test]
    fn distance_counts_hex_steps() {
        assert_eq!(Hex::new(0, 0).distance(Hex::new(0, 0)), 0);
        assert_eq!(Hex::new(0, 0).distance(Hex::new(3, 0)), 3);
        assert_eq!(Hex::new(0, 0).distance(Hex::new(2, -3)), 3);
        assert_eq!(Hex::new(-1, 2).distance(Hex::new(2, -1)), 3);
    }

    #[test]
    fn rotation_turns_about_the_origin_and_six_turns_is_identity() {
        let origin = Hex::new(0, 0);
        let ring: HashSet<Hex> = origin.neighbors().into_iter().collect();
        let turned: HashSet<Hex> = ring.iter().map(|h| h.rotate(1)).collect();
        assert_eq!(turned, ring);
        for q in -4..4 {
            for r in -4..4 {
                let h = Hex::new(q, r);
                assert_eq!(h.rotate(6), h);
                assert_eq!(h.rotate(2).rotate(3), h.rotate(5));
                assert_eq!(h.rotate(1).distance(origin), h.distance(origin));
                if h != origin {
                    assert_ne!(h.rotate(1), h);
                }
                for n in h.neighbors() {
                    assert_eq!(n.rotate(1).distance(h.rotate(1)), 1);
                }
                assert_eq!((h + Hex::new(3, -2)) - Hex::new(3, -2), h);
            }
        }
    }

    #[test]
    fn pixel_round_trip_and_off_centre_clicks() {
        for q in -4..4 {
            for r in -4..4 {
                let h = Hex::new(q, r);
                let (x, y) = h.to_pixel(20.0);
                assert_eq!(Hex::from_pixel(x, y, 20.0), h);
                assert_eq!(Hex::from_pixel(x + 7.0, y - 7.0, 20.0), h);
            }
        }
    }

    #[test]
    fn reachable_respects_range() {
        let board = line_board(10);
        let got = board.reachable(Hex::new(0, 0), 3, &HashSet::new());
        let want: HashSet<Hex> = (1..=3).map(|q| Hex::new(q, 0)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn reachable_cannot_pass_through_blockers() {
        let board = line_board(10);
        let blocked = HashSet::from([Hex::new(2, 0)]);
        let got = board.reachable(Hex::new(0, 0), 5, &blocked);
        assert_eq!(got, HashSet::from([Hex::new(1, 0)]));
    }

    #[test]
    fn step_toward_closes_distance_and_stops_short_of_occupied_target() {
        let board = line_board(10);
        let target = Hex::new(5, 0);
        let blocked = HashSet::from([target]);
        assert_eq!(
            board.step_toward(Hex::new(0, 0), target, 2, &blocked),
            Hex::new(2, 0)
        );
        assert_eq!(
            board.step_toward(Hex::new(3, 0), target, 2, &blocked),
            Hex::new(4, 0)
        );
    }

    #[test]
    fn cover_blocks_movement_like_a_wall() {
        let board = Board::new((0..6).map(|q| {
            let terrain = if q == 2 { Terrain::Cover } else { Terrain::Open };
            (Hex::new(q, 0), Cell { terrain, piece: 0 })
        }));
        let got = board.reachable(Hex::new(0, 0), 5, &HashSet::new());
        assert_eq!(got, HashSet::from([Hex::new(1, 0)]));
    }
}
