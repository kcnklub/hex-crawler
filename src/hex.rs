use std::collections::{HashMap, HashSet, VecDeque};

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
    pub fn from_offset(col: i32, row: i32) -> Hex {
        Hex::new(col - (row - (row & 1)) / 2, row)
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

pub struct Board {
    pub floor: HashSet<Hex>,
}

impl Board {
    /// Three rooms joined into a loop by corridors.
    pub fn dungeon() -> Board {
        let mut floor = HashSet::new();
        let mut rect = |col0: i32, row0: i32, w: i32, h: i32| {
            for row in row0..row0 + h {
                for col in col0..col0 + w {
                    floor.insert(Hex::from_offset(col, row));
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
        Board { floor }
    }

    fn walkable(&self, hex: Hex, blocked: &HashSet<Hex>) -> bool {
        self.floor.contains(&hex) && !blocked.contains(&hex)
    }

    /// Hexes reachable from `from` in at most `max_steps` steps, not counting `from` itself.
    pub fn reachable(&self, from: Hex, max_steps: u32, blocked: &HashSet<Hex>) -> HashSet<Hex> {
        let mut out: HashSet<Hex> = self.bfs(from, max_steps, blocked).into_keys().collect();
        out.remove(&from);
        out
    }

    fn bfs(&self, from: Hex, max_steps: u32, blocked: &HashSet<Hex>) -> HashMap<Hex, u32> {
        let mut dist = HashMap::from([(from, 0)]);
        let mut queue = VecDeque::from([from]);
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
        let to_target = self.bfs(target, u32::MAX, blocked);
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
        Board {
            floor: (0..len).map(|q| Hex::new(q, 0)).collect(),
        }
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
    fn dungeon_is_one_connected_area_of_playable_size() {
        let board = Board::dungeon();
        assert!(
            (60..=120).contains(&board.floor.len()),
            "{} hexes",
            board.floor.len()
        );
        let start = *board.floor.iter().next().unwrap();
        let reached = board.reachable(start, u32::MAX, &HashSet::new());
        assert_eq!(reached.len() + 1, board.floor.len());
    }
}
