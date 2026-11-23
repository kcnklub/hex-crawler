use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::{Add, Sub};

use crate::rng::Rng;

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

#[cfg(test)]
pub fn connected(hexes: &BTreeSet<Hex>) -> bool {
    let Some(&start) = hexes.first() else {
        return true;
    };
    let (mut seen, mut stack) = (BTreeSet::from([start]), vec![start]);
    while let Some(h) = stack.pop() {
        for n in h.neighbors() {
            if hexes.contains(&n) && seen.insert(n) {
                stack.push(n);
            }
        }
    }
    seen.len() == hexes.len()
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Terrain {
    Open,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cell {
    pub terrain: Terrain,
    pub piece: u8,
}

/// The border between two neighbouring hexes. Each physical border has exactly one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Edge {
    lo: Hex,
    hi: Hex,
}

impl Edge {
    /// Panics unless `a` and `b` are neighbours.
    pub fn between(a: Hex, b: Hex) -> Edge {
        assert_eq!(a.distance(b), 1, "{a:?} and {b:?} share no border");
        Edge {
            lo: a.min(b),
            hi: a.max(b),
        }
    }

    pub fn hexes(self) -> [Hex; 2] {
        [self.lo, self.hi]
    }
}

pub struct Board {
    cells: BTreeMap<Hex, Cell>,
    cover: BTreeSet<Edge>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Footing {
    Free,
    PassOnly,
    Wall,
}

#[derive(Clone, Debug, Default)]
pub struct Traffic(HashMap<Hex, Footing>);

impl FromIterator<(Hex, Footing)> for Traffic {
    fn from_iter<I: IntoIterator<Item = (Hex, Footing)>>(iter: I) -> Traffic {
        Traffic(iter.into_iter().collect())
    }
}

impl Traffic {
    pub fn footing(&self, hex: Hex) -> Footing {
        self.0.get(&hex).copied().unwrap_or(Footing::Free)
    }
}

/// Where each side starts: distinct open hexes in one walkable area.
#[derive(Debug)]
pub struct Deployment {
    pub explorers: Vec<Hex>,
    pub groups: Vec<Vec<Hex>>,
}

#[derive(Clone, Copy, Debug)]
pub struct SpawnGap {
    pub min_center_distance: u32,
    pub min_enemy_distance: u32,
}

const MAX_CENTER_SLACK: u32 = 3;

impl Board {
    /// Later cell entries for the same hex win. Panics unless every cover edge separates two
    /// Open cells.
    pub fn new(
        cells: impl IntoIterator<Item = (Hex, Cell)>,
        cover: impl IntoIterator<Item = Edge>,
    ) -> Board {
        let cells: BTreeMap<Hex, Cell> = cells.into_iter().collect();
        let cover: BTreeSet<Edge> = cover.into_iter().collect();
        for e in &cover {
            for h in e.hexes() {
                assert!(
                    cells.get(&h).is_some_and(|c| c.terrain == Terrain::Open),
                    "cover {e:?} faces {h:?}"
                );
            }
        }
        Board { cells, cover }
    }

    pub fn terrain(&self, hex: Hex) -> Option<Terrain> {
        self.cells.get(&hex).map(|c| c.terrain)
    }

    /// Every board hex, blocked hexes included, in `Hex` order.
    pub fn cells(&self) -> impl Iterator<Item = (Hex, Cell)> + '_ {
        self.cells.iter().map(|(&h, &c)| (h, c))
    }

    /// Every cover edge once, in `Edge` order.
    pub fn cover_edges(&self) -> impl Iterator<Item = Edge> + '_ {
        self.cover.iter().copied()
    }

    #[cfg(test)]
    pub fn cover_between(&self, a: Hex, b: Hex) -> bool {
        self.cover.contains(&Edge::between(a, b))
    }

    pub fn deployment(
        &self,
        explorers: usize,
        groups: &[usize],
        gap: SpawnGap,
        rng: &mut impl Rng,
    ) -> Deployment {
        let explorers = self.place_explorers(explorers);
        let groups = self.place_groups(&explorers, groups, gap, rng);
        Deployment { explorers, groups }
    }

    fn place_explorers(&self, count: usize) -> Vec<Hex> {
        let from_far_end =
            self.walk_distances(&[self.find_far_end()], u32::MAX, &Traffic::default());
        take_nearest(&from_far_end, count).unwrap_or_else(|| {
            panic!(
                "{} open hexes cannot fit {count} explorers",
                from_far_end.len()
            )
        })
    }

    fn find_far_end(&self) -> Hex {
        let first_open = self
            .cells()
            .find(|(_, c)| c.terrain == Terrain::Open)
            .map(|(h, _)| h)
            .expect("a board with open floor");
        let from_first_open = self.walk_distances(&[first_open], u32::MAX, &Traffic::default());
        let (&far_end, _) = from_first_open
            .iter()
            .max_by_key(|&(&h, &d)| (d, Reverse(h)))
            .unwrap();
        far_end
    }

    fn place_groups(
        &self,
        explorers: &[Hex],
        sizes: &[usize],
        gap: SpawnGap,
        rng: &mut impl Rng,
    ) -> Vec<Vec<Hex>> {
        let no_traffic = Traffic::default();
        let distance_to_explorers = self.walk_distances(explorers, u32::MAX, &no_traffic);
        let mut distance_to_units = distance_to_explorers.clone();
        let mut off_limits: HashSet<Hex> = distance_to_explorers
            .iter()
            .filter(|&(_, &d)| d < gap.min_enemy_distance)
            .map(|(&h, _)| h)
            .collect();
        let mut groups = Vec::new();
        for &size in sizes {
            let possible_centers: Vec<Hex> = distance_to_units
                .keys()
                .copied()
                .filter(|h| {
                    !off_limits.contains(h) && distance_to_explorers[h] >= gap.min_center_distance
                })
                .collect();
            let Some(center) = pick_center(&possible_centers, &distance_to_units, rng) else {
                break;
            };
            let Some(group) = self.grow_group(center, size, &off_limits) else {
                break;
            };
            for (h, d) in self.walk_distances(&group, u32::MAX, &no_traffic) {
                distance_to_units
                    .entry(h)
                    .and_modify(|old| *old = (*old).min(d));
            }
            off_limits.extend(&group);
            groups.push(group);
        }
        groups
    }

    fn grow_group(&self, center: Hex, size: usize, off_limits: &HashSet<Hex>) -> Option<Vec<Hex>> {
        let walls: Traffic = off_limits.iter().map(|&h| (h, Footing::Wall)).collect();
        take_nearest(&self.walk_distances(&[center], u32::MAX, &walls), size)
    }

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
        Board::new(
            floor.into_iter().map(|h| {
                (
                    h,
                    Cell {
                        terrain: Terrain::Open,
                        piece: 0,
                    },
                )
            }),
            [],
        )
    }

    fn passable(&self, hex: Hex, traffic: &Traffic) -> bool {
        self.terrain(hex) == Some(Terrain::Open) && traffic.footing(hex) != Footing::Wall
    }

    fn stoppable(&self, hex: Hex, traffic: &Traffic) -> bool {
        self.terrain(hex) == Some(Terrain::Open) && traffic.footing(hex) == Footing::Free
    }

    pub fn reachable(&self, from: Hex, max_steps: u32, traffic: &Traffic) -> HashSet<Hex> {
        self.walk_distances(&[from], max_steps, traffic)
            .into_keys()
            .filter(|&h| h != from && self.stoppable(h, traffic))
            .collect()
    }

    fn walk_distances(&self, from: &[Hex], max_steps: u32, traffic: &Traffic) -> HashMap<Hex, u32> {
        let mut dist: HashMap<Hex, u32> = from.iter().map(|&h| (h, 0)).collect();
        let mut queue: VecDeque<Hex> = from.iter().copied().collect();
        while let Some(cur) = queue.pop_front() {
            let d = dist[&cur];
            if d == max_steps {
                continue;
            }
            for n in cur.neighbors() {
                if self.passable(n, traffic) && !dist.contains_key(&n) {
                    dist.insert(n, d + 1);
                    queue.push_back(n);
                }
            }
        }
        dist
    }

    /// True when the straight line between the centres of `from` and `to` crosses only Open
    /// hexes. Blocked hexes and void block sight. Units and cover do not. The two end hexes are
    /// not checked, so neighbours always see each other. Where the line runs exactly along a
    /// border, one open side is enough, so sight is the same in both directions.
    pub fn has_line_of_sight(&self, from: Hex, to: Hex) -> bool {
        NUDGE_TO_EACH_SIDE.into_iter().any(|nudge| {
            hexes_between(from, to, nudge).all(|h| self.terrain(h) == Some(Terrain::Open))
        })
    }

    /// The hex within `max_steps` of `from` that is closest by walking distance to any of
    /// `targets`. Returns `from` when no reachable hex gets any closer.
    pub fn step_toward(
        &self,
        from: Hex,
        targets: &[Hex],
        max_steps: u32,
        traffic: &Traffic,
    ) -> Hex {
        let to_target = self.walk_distances(targets, u32::MAX, traffic);
        let score = |h: Hex| {
            (
                to_target.get(&h).copied().unwrap_or(u32::MAX),
                targets
                    .iter()
                    .map(|&t| h.distance(t))
                    .min()
                    .unwrap_or(u32::MAX),
            )
        };
        let mut best = from;
        let mut candidates: Vec<Hex> = self
            .reachable(from, max_steps, traffic)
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

const NUDGE_TO_EACH_SIDE: [(f32, f32); 2] = [(1e-3, 2e-3), (-1e-3, -2e-3)];

fn hexes_between(from: Hex, to: Hex, (nudge_q, nudge_r): (f32, f32)) -> impl Iterator<Item = Hex> {
    let n = from.distance(to);
    let (q0, r0) = (from.q as f32 + nudge_q, from.r as f32 + nudge_r);
    let (dq, dr) = ((to.q - from.q) as f32, (to.r - from.r) as f32);
    (1..n).map(move |i| {
        let t = i as f32 / n as f32;
        cube_round(q0 + dq * t, r0 + dr * t)
    })
}

fn pick_center(
    possible_centers: &[Hex],
    distance_to_units: &HashMap<Hex, u32>,
    rng: &mut impl Rng,
) -> Option<Hex> {
    let farthest = possible_centers
        .iter()
        .map(|h| distance_to_units[h])
        .max()?;
    let slack = MAX_CENTER_SLACK.min(farthest / 5);
    let mut farthest_centers: Vec<Hex> = possible_centers
        .iter()
        .copied()
        .filter(|h| distance_to_units[h] + slack >= farthest)
        .collect();
    farthest_centers.sort();
    rng.choose(&farthest_centers).copied()
}

fn take_nearest(distances: &HashMap<Hex, u32>, count: usize) -> Option<Vec<Hex>> {
    if distances.len() < count {
        return None;
    }
    let mut hexes: Vec<Hex> = distances.keys().copied().collect();
    hexes.sort_by_key(|h| (distances[h], *h));
    hexes.truncate(count);
    Some(hexes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attack::MAX_ATTACK_DISTANCE;
    use crate::map;
    use crate::rng::doubles::Lcg;

    fn line_cells(len: i32) -> impl Iterator<Item = (Hex, Cell)> {
        (0..len).map(|q| {
            (
                Hex::new(q, 0),
                Cell {
                    terrain: Terrain::Open,
                    piece: 0,
                },
            )
        })
    }

    fn line_board(len: i32) -> Board {
        Board::new(line_cells(len), [])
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
        let got = board.reachable(Hex::new(0, 0), 3, &Traffic::default());
        let want: HashSet<Hex> = (1..=3).map(|q| Hex::new(q, 0)).collect();
        assert_eq!(got, want);
    }

    #[test]
    fn reachable_cannot_pass_through_walls() {
        let board = line_board(10);
        let traffic = Traffic::from_iter([(Hex::new(2, 0), Footing::Wall)]);
        let got = board.reachable(Hex::new(0, 0), 5, &traffic);
        assert_eq!(got, HashSet::from([Hex::new(1, 0)]));
    }

    #[test]
    fn reachable_passes_through_pass_only_without_stopping() {
        let board = line_board(10);
        let traffic = Traffic::from_iter([(Hex::new(2, 0), Footing::PassOnly)]);
        let got = board.reachable(Hex::new(0, 0), 3, &traffic);
        assert_eq!(got, HashSet::from([Hex::new(1, 0), Hex::new(3, 0)]));
    }

    #[test]
    fn step_toward_closes_distance_and_stops_short_of_a_walled_target() {
        let board = line_board(10);
        let target = Hex::new(5, 0);
        let blocked = Traffic::from_iter([(target, Footing::Wall)]);
        assert_eq!(
            board.step_toward(Hex::new(0, 0), &[target], 2, &blocked),
            Hex::new(2, 0)
        );
        assert_eq!(
            board.step_toward(Hex::new(3, 0), &[target], 2, &blocked),
            Hex::new(4, 0)
        );
    }

    #[test]
    fn blocked_hexes_stop_movement() {
        let board = Board::new(
            (0..6).map(|q| {
                let terrain = if q == 2 {
                    Terrain::Blocked
                } else {
                    Terrain::Open
                };
                (Hex::new(q, 0), Cell { terrain, piece: 0 })
            }),
            [],
        );
        let got = board.reachable(Hex::new(0, 0), 5, &Traffic::default());
        assert_eq!(got, HashSet::from([Hex::new(1, 0)]));
    }

    #[test]
    fn an_edge_is_the_same_from_either_side() {
        for q in -2..3 {
            for r in -2..3 {
                let h = Hex::new(q, r);
                for n in h.neighbors() {
                    assert_eq!(Edge::between(h, n), Edge::between(n, h));
                    assert_eq!(
                        Edge::between(h, n).hexes(),
                        if h < n { [h, n] } else { [n, h] }
                    );
                }
                let sides: HashSet<Edge> = h
                    .neighbors()
                    .map(|n| Edge::between(h, n))
                    .into_iter()
                    .collect();
                assert_eq!(sides.len(), 6);
            }
        }
    }

    #[test]
    #[should_panic(expected = "share no border")]
    fn an_edge_needs_neighbours() {
        Edge::between(Hex::new(0, 0), Hex::new(2, 0));
    }

    #[test]
    fn cover_stands_between_hexes_but_never_blocks_movement() {
        let h = Hex::new;
        let board = Board::new(
            line_cells(6),
            [
                Edge::between(h(1, 0), h(2, 0)),
                Edge::between(h(3, 0), h(4, 0)),
            ],
        );
        let none = Traffic::default();
        assert_eq!(
            board.reachable(h(0, 0), 5, &none),
            line_board(6).reachable(h(0, 0), 5, &none)
        );
        assert_eq!(board.step_toward(h(0, 0), &[h(5, 0)], 5, &none), h(5, 0));
        assert!(board.cover_between(h(2, 0), h(1, 0)));
        assert!(!board.cover_between(h(2, 0), h(3, 0)));
    }

    #[test]
    fn sight_runs_down_an_open_corridor() {
        assert!(line_board(10).has_line_of_sight(Hex::new(0, 0), Hex::new(9, 0)));
    }

    #[test]
    fn a_blocked_hex_between_blocks_sight() {
        let board = Board::new(
            (0..6).map(|q| {
                let terrain = if q == 3 {
                    Terrain::Blocked
                } else {
                    Terrain::Open
                };
                (Hex::new(q, 0), Cell { terrain, piece: 0 })
            }),
            [],
        );
        assert!(!board.has_line_of_sight(Hex::new(0, 0), Hex::new(5, 0)));
        assert!(board.has_line_of_sight(Hex::new(0, 0), Hex::new(2, 0)));
    }

    #[test]
    fn void_between_blocks_sight() {
        let hook = (0..7)
            .flat_map(|q| [Hex::new(q, 0), Hex::new(q, -2)])
            .chain([Hex::new(6, -1)]);
        let board = Board::new(
            hook.map(|h| {
                (
                    h,
                    Cell {
                        terrain: Terrain::Open,
                        piece: 0,
                    },
                )
            }),
            [],
        );
        assert!(!board.has_line_of_sight(Hex::new(0, 0), Hex::new(0, -2)));
    }

    #[test]
    fn cover_never_blocks_sight() {
        let h = Hex::new;
        let board = Board::new(
            line_cells(6),
            [
                Edge::between(h(1, 0), h(2, 0)),
                Edge::between(h(3, 0), h(4, 0)),
            ],
        );
        assert!(board.has_line_of_sight(h(0, 0), h(5, 0)));
    }

    #[test]
    fn neighbours_always_see_each_other() {
        let centre = Hex::new(0, 0);
        let ring = centre.neighbors();
        let board = Board::new(
            [(centre, Terrain::Open)]
                .into_iter()
                .chain(ring.map(|n| (n, Terrain::Blocked)))
                .map(|(h, terrain)| (h, Cell { terrain, piece: 0 })),
            [],
        );
        assert!(ring.iter().all(|&n| board.has_line_of_sight(centre, n)));
    }

    #[test]
    fn a_line_along_a_border_needs_only_one_open_side() {
        let (from, to) = (Hex::new(0, 0), Hex::new(2, -1));
        let sides = [Hex::new(1, 0), Hex::new(1, -1)];
        let around = |blocked: &[Hex]| {
            let hexes = [from, to, sides[0], sides[1]];
            Board::new(
                hexes.map(|h| {
                    (
                        h,
                        Cell {
                            terrain: if blocked.contains(&h) {
                                Terrain::Blocked
                            } else {
                                Terrain::Open
                            },
                            piece: 0,
                        },
                    )
                }),
                [],
            )
        };
        assert!(around(&[]).has_line_of_sight(from, to));
        assert!(around(&[sides[0]]).has_line_of_sight(from, to));
        assert!(around(&[sides[1]]).has_line_of_sight(from, to));
        assert!(!around(&sides).has_line_of_sight(from, to));
    }

    #[test]
    fn sight_is_the_same_both_ways_on_generated_maps() {
        for seed in 0..20 {
            let board = map::generate(&mut Lcg(seed));
            let open: Vec<Hex> = board
                .cells()
                .filter(|(_, c)| c.terrain == Terrain::Open)
                .map(|(h, _)| h)
                .collect();
            for &a in &open {
                for &b in open
                    .iter()
                    .filter(|&&b| a.distance(b) <= MAX_ATTACK_DISTANCE)
                {
                    assert_eq!(
                        board.has_line_of_sight(a, b),
                        board.has_line_of_sight(b, a),
                        "seed {seed}: {a:?} and {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    #[should_panic(expected = "faces")]
    fn cover_facing_void_is_rejected() {
        Board::new(
            line_cells(6),
            [Edge::between(Hex::new(5, 0), Hex::new(6, 0))],
        );
    }

    #[test]
    #[should_panic(expected = "faces")]
    fn cover_facing_a_blocked_hex_is_rejected() {
        let mut cells: Vec<(Hex, Cell)> = line_cells(3).collect();
        cells[2].1.terrain = Terrain::Blocked;
        Board::new(cells, [Edge::between(Hex::new(1, 0), Hex::new(2, 0))]);
    }
}
