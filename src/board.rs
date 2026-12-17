//! The map as the rules see it: open and blocked hexes, cover edges, walking distances,
//! reachable hexes and line of sight. Knows nothing about units; game.rs passes in who stands
//! where as `Traffic`. Also whether a target is in cover from an attacker. Pure, no drawing.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

use crate::hex::{Edge, Hex};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Terrain {
    Open,
    Blocked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Cell {
    pub terrain: Terrain,
    pub piece: u8,
}

#[derive(Clone)]
pub struct Board {
    cells: BTreeMap<Hex, Cell>,
    cover: BTreeSet<Edge>,
}

/// How a board is written down: JSON object keys must be strings, so cells go as pairs, and
/// reading one back goes through the cover check in `Board::try_new`.
#[derive(Serialize, Deserialize)]
struct BoardParts {
    cells: Vec<(Hex, Cell)>,
    cover: Vec<Edge>,
}

impl Serialize for Board {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        BoardParts {
            cells: self.cells().collect(),
            cover: self.cover_edges().collect(),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for Board {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Board, D::Error> {
        let parts = BoardParts::deserialize(d)?;
        Board::try_new(parts.cells, parts.cover).map_err(D::Error::custom)
    }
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

impl Extend<(Hex, Footing)> for Traffic {
    fn extend<I: IntoIterator<Item = (Hex, Footing)>>(&mut self, iter: I) {
        self.0.extend(iter);
    }
}

impl Traffic {
    pub fn footing(&self, hex: Hex) -> Footing {
        self.0.get(&hex).copied().unwrap_or(Footing::Free)
    }
}

impl Board {
    /// Later cell entries for the same hex win. Panics unless every cover edge separates two
    /// Open cells.
    pub fn new(
        cells: impl IntoIterator<Item = (Hex, Cell)>,
        cover: impl IntoIterator<Item = Edge>,
    ) -> Board {
        Board::try_new(cells, cover).unwrap_or_else(|e| panic!("{e}"))
    }

    /// `new` without the panic: the error names the first cover edge that does not separate two
    /// Open cells.
    pub fn try_new(
        cells: impl IntoIterator<Item = (Hex, Cell)>,
        cover: impl IntoIterator<Item = Edge>,
    ) -> Result<Board, String> {
        let cells: BTreeMap<Hex, Cell> = cells.into_iter().collect();
        let cover: BTreeSet<Edge> = cover.into_iter().collect();
        for e in &cover {
            for h in e.hexes() {
                if !cells.get(&h).is_some_and(|c| c.terrain == Terrain::Open) {
                    return Err(format!("cover {e:?} faces {h:?}"));
                }
            }
        }
        Ok(Board { cells, cover })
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

    pub fn reachable(&self, from: Hex, max_distance: u32, traffic: &Traffic) -> HashSet<Hex> {
        self.walk_distances(&[from], max_distance, traffic)
            .into_keys()
            .filter(|&h| h != from && self.stoppable(h, traffic))
            .collect()
    }

    pub(crate) fn walk_distances(
        &self,
        from: &[Hex],
        max_distance: u32,
        traffic: &Traffic,
    ) -> HashMap<Hex, u32> {
        let mut dist: HashMap<Hex, u32> = from.iter().map(|&h| (h, 0)).collect();
        let mut queue: VecDeque<Hex> = from.iter().copied().collect();
        while let Some(cur) = queue.pop_front() {
            let d = dist[&cur];
            if d == max_distance {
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
        from.hexes_between_on_each_side(to)
            .into_iter()
            .any(|mut line| line.all(|h| self.terrain(h) == Some(Terrain::Open)))
    }

    /// True when the line from `attacker` to `target` touches or crosses a cover edge that is
    /// not a side of the attacker's own hex. Not symmetric: swapping the two can move a cover
    /// edge onto or off the attacker's hex.
    pub fn in_cover(&self, attacker: Hex, target: Hex) -> bool {
        let walks = attacker.hexes_between_on_each_side(target).map(|line| {
            std::iter::once(attacker)
                .chain(line)
                .chain([target])
                .collect::<Vec<Hex>>()
        });
        let crossed = walks
            .iter()
            .flat_map(|w| w.windows(2).map(|p| (p[0], p[1])));
        // Where the line runs along a border, the two walks pass either side of it.
        let along = walks[0].iter().copied().zip(walks[1].iter().copied());
        crossed.chain(along).any(|(a, b)| {
            a != attacker
                && b != attacker
                && Edge::try_between(a, b).is_some_and(|e| self.cover.contains(&e))
        })
    }

    /// The hex within `max_distance` of `from` that is closest by walking distance to any of
    /// `targets`. Returns `from` when no reachable hex gets any closer.
    pub fn step_toward(
        &self,
        from: Hex,
        targets: &[Hex],
        max_distance: u32,
        traffic: &Traffic,
    ) -> Hex {
        self.step_toward_by(from, targets, max_distance, traffic, traffic)
    }

    /// `step_toward` where the mover's own path and stop follow `route`, while its distance to
    /// the targets is still walked through `traffic`.
    pub fn step_toward_by(
        &self,
        from: Hex,
        targets: &[Hex],
        max_distance: u32,
        traffic: &Traffic,
        route: &Traffic,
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
            .reachable(from, max_distance, route)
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
    use crate::ability::EXPLORER_ATTACK;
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
                    .filter(|&&b| EXPLORER_ATTACK.table.max_distance().covers(a.distance(b)))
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

    fn line_with_cover(a: Hex, b: Hex) -> Board {
        Board::new(line_cells(8), [Edge::between(a, b)])
    }

    #[test]
    fn cover_between_attacker_and_target_puts_the_target_in_cover() {
        let h = Hex::new;
        assert!(line_with_cover(h(1, 0), h(2, 0)).in_cover(h(0, 0), h(4, 0)));
        assert!(line_with_cover(h(3, 0), h(4, 0)).in_cover(h(0, 0), h(4, 0)));
    }

    #[test]
    fn cover_beyond_the_target_does_nothing() {
        let h = Hex::new;
        assert!(!line_with_cover(h(4, 0), h(5, 0)).in_cover(h(0, 0), h(4, 0)));
        assert!(!line_board(8).in_cover(h(0, 0), h(4, 0)));
    }

    #[test]
    fn cover_on_a_side_of_the_attackers_hex_does_nothing() {
        let h = Hex::new;
        let board = line_with_cover(h(1, 0), h(2, 0));
        assert!(!board.in_cover(h(1, 0), h(4, 0)));
        assert!(
            board.in_cover(h(4, 0), h(1, 0)),
            "the same edge shelters a target standing on it"
        );
    }

    #[test]
    fn a_neighbour_is_never_in_cover() {
        let h = Hex::new;
        let board = line_with_cover(h(1, 0), h(2, 0));
        assert!(!board.in_cover(h(1, 0), h(2, 0)));
        assert!(!board.in_cover(h(2, 0), h(1, 0)));
    }

    #[test]
    fn a_line_along_a_border_touches_the_cover_on_it_and_beside_it() {
        let (from, to) = (Hex::new(0, 0), Hex::new(2, -1));
        let sides = [Hex::new(1, 0), Hex::new(1, -1)];
        let with = |a: Hex, b: Hex| {
            let hexes = [from, to, sides[0], sides[1]].map(|h| {
                (
                    h,
                    Cell {
                        terrain: Terrain::Open,
                        piece: 0,
                    },
                )
            });
            Board::new(hexes, [Edge::between(a, b)])
        };
        assert!(with(sides[0], sides[1]).in_cover(from, to), "along it");
        assert!(with(sides[0], to).in_cover(from, to), "one side");
        assert!(with(sides[1], to).in_cover(from, to), "the other side");
        assert!(!with(from, sides[0]).in_cover(from, to), "attacker's hex");
    }

    #[test]
    fn cover_facing_void_is_rejected() {
        let board = Board::try_new(
            line_cells(6),
            [Edge::between(Hex::new(5, 0), Hex::new(6, 0))],
        );
        assert!(board.is_err());
    }

    #[test]
    fn cover_facing_a_blocked_hex_is_rejected() {
        let mut cells: Vec<(Hex, Cell)> = line_cells(3).collect();
        cells[2].1.terrain = Terrain::Blocked;
        let board = Board::try_new(cells, [Edge::between(Hex::new(1, 0), Hex::new(2, 0))]);
        assert!(board.is_err());
    }

    #[test]
    fn a_board_reads_back_whole_and_refuses_bad_cover() {
        let board = map::generate(&mut Lcg(3));
        let json = serde_json::to_string(&board).unwrap();
        let back: Board = serde_json::from_str(&json).unwrap();
        assert!(back.cells().eq(board.cells()));
        assert!(back.cover_edges().eq(board.cover_edges()));

        let open = r#"{"terrain":"Open","piece":0}"#;
        let blocked = r#"{"terrain":"Blocked","piece":0}"#;
        let hex = |q: i32| format!(r#"{{"q":{q},"r":0}}"#);
        let with = |second: &str| {
            let cells = format!("[[{},{open}],[{},{second}]]", hex(0), hex(1));
            format!(r#"{{"cells":{cells},"cover":[[{},{}]]}}"#, hex(0), hex(1))
        };
        assert!(serde_json::from_str::<Board>(&with(open)).is_ok());
        assert!(serde_json::from_str::<Board>(&with(blocked)).is_err());
    }
}
