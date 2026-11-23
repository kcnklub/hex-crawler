use std::collections::{BTreeMap, BTreeSet};

use crate::hex::{Board, Cell, Edge, Hex, Terrain};
use crate::rng::Rng;

const TARGET_HEXES: usize = 64;

const MIN_SEAM: usize = 2;

struct Piece {
    name: &'static str,
    art: &'static [&'static str],
}

/// Line `l`, column `x` is the doubled axial point `(sq, sr) = ((x - l) / 2, l)`: twice a
/// hex centre, or the sum of the two hexes either side of a border. A hex step is 4 columns
/// by 2 lines. The parity of `(sq, sr)` says what sits there, and the glyph must match it:
///
///   (even, even)  hex            `.` Open, `#` Blocked
///   (odd,  even)  E/W border     `|`
///   (odd,  odd)   NE/SW border   `\`
///   (even, odd)   NW/SE border   `/`
///
/// Cover must stand between two Open hexes of the piece. Panics, naming the piece, on any
/// violation.
const CATALOGUE: &[Piece] = &[
    Piece {
        name: "Plinth",
        art: &[r"    .   .", r"", r"  .   #   .", r"", r"    .   ."],
    },
    Piece {
        name: "Gantry",
        art: &[r".   .   .", r" / \ / \ /", r"  .   .   ."],
    },
    Piece {
        name: "Causeway",
        art: &[r".   .   .   .", r"     / \ /", r"  .   .   .   ."],
    },
    Piece {
        name: "Rampart",
        art: &[r"#   #   #", r"", r"  . | . | .", r"", r"    .   ."],
    },
    Piece {
        name: "Doorway",
        art: &[r"    .   .   .", r"     / \ / \", r"  #   .   .   #"],
    },
    Piece {
        name: "Stair",
        art: &[r". | .", r"", r"  . | .   .", r"", r"    . | .   #"],
    },
    Piece {
        name: "Wedge",
        art: &[r".   .   .", r"", r"  .   .", r"   / \", r"    ."],
    },
    Piece {
        name: "Bastion",
        art: &[
            r"    #   .",
            r"",
            r"  . | .   .",
            r"     \ /",
            r"    .   .   #",
        ],
    },
    Piece {
        name: "Bulwark",
        art: &[r".   .   .   #", r" / \ / \", r"  .   .   #"],
    },
    Piece {
        name: "Cloister",
        art: &[r"    .   .", r"     / \", r"  . | . | .", r"", r"    #   #"],
    },
    Piece {
        name: "Spur",
        art: &[
            r"#",
            r"",
            r"  . | .",
            r"     \",
            r"    . | .",
            r"       \",
            r"      . | .",
        ],
    },
    Piece {
        name: "Gatehouse",
        art: &[
            r"    .   .",
            r"       \",
            r"  #   . | .   #",
            r"       /",
            r"    .   .",
        ],
    },
    Piece {
        name: "Redoubt",
        art: &[
            r"    .   .",
            r"     / \",
            r"  . | . | .",
            r"     \ /",
            r"    .   .",
        ],
    },
];

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Shape {
    cells: BTreeMap<Hex, Terrain>,
    cover: BTreeSet<Edge>,
}

const ORIGIN: Hex = Hex::new(0, 0);

impl Shape {
    fn moved(&self, turns: u8, shift: Hex) -> Shape {
        let f = |h: Hex| h.rotate(turns) + shift;
        let cells = self.cells.iter().map(|(&h, &t)| (f(h), t)).collect();
        let cover = self
            .cover
            .iter()
            .map(|e| {
                let [a, b] = e.hexes();
                Edge::between(f(a), f(b))
            })
            .collect();
        Shape { cells, cover }
    }

    fn open(&self) -> impl Iterator<Item = Hex> + '_ {
        self.cells
            .iter()
            .filter(|&(_, &t)| t == Terrain::Open)
            .map(|(&h, _)| h)
    }
}

impl Piece {
    fn shape(&self) -> Shape {
        let name = self.name;
        let (mut cells, mut cover) = (BTreeMap::new(), BTreeSet::new());
        for (l, line) in self.art.iter().enumerate() {
            for (x, ch) in line.chars().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let (x, l) = (x as i32, l as i32);
                assert!(
                    (x - l).rem_euclid(2) == 0,
                    "{name}: line {l} column {x} is between sites"
                );
                let (sq, sr) = ((x - l) / 2, l);
                let pair = |a: Hex, step: Hex| Edge::between(a, a + step);
                match (sq.rem_euclid(2), sr.rem_euclid(2), ch) {
                    (0, 0, '.') => {
                        cells.insert(Hex::new(sq / 2, sr / 2), Terrain::Open);
                    }
                    (0, 0, '#') => {
                        cells.insert(Hex::new(sq / 2, sr / 2), Terrain::Blocked);
                    }
                    (1, 0, '|') => {
                        cover.insert(pair(Hex::new((sq - 1) / 2, sr / 2), Hex::new(1, 0)));
                    }
                    (1, 1, '\\') => {
                        cover.insert(pair(Hex::new((sq - 1) / 2, (sr + 1) / 2), Hex::new(1, -1)));
                    }
                    (0, 1, '/') => {
                        cover.insert(pair(Hex::new(sq / 2, (sr - 1) / 2), Hex::new(0, 1)));
                    }
                    (pq, pr, _) => {
                        let site = ["hex", "NW/SE border", "E/W border", "NE/SW border"]
                            [(2 * pq + pr) as usize];
                        panic!("{name}: {ch:?} at line {l} column {x} does not fit a {site}")
                    }
                }
            }
        }
        for e in &cover {
            for h in e.hexes() {
                assert!(
                    cells.get(&h) == Some(&Terrain::Open),
                    "{name}: cover {e:?} faces {h:?}, not an open hex of the piece"
                );
            }
        }
        Shape { cells, cover }
    }
}

pub fn generate(rng: &mut impl Rng) -> Board {
    let placed = assemble(rng);
    let cells = placed.iter().enumerate().flat_map(|(i, s)| {
        s.cells.iter().map(move |(&h, &terrain)| {
            (
                h,
                Cell {
                    terrain,
                    piece: i as u8,
                },
            )
        })
    });
    let cover = placed.iter().flat_map(|s| s.cover.iter().copied());
    Board::new(cells, cover)
}

fn assemble(rng: &mut impl Rng) -> Vec<Shape> {
    let mut order: Vec<usize> = (0..CATALOGUE.len()).collect();
    rng.shuffle(&mut order);
    let mut map: BTreeMap<Hex, Terrain> = BTreeMap::new();
    let mut placed = Vec::new();
    for i in order {
        if map.len() >= TARGET_HEXES {
            break;
        }
        let shape = CATALOGUE[i].shape();
        let spot = if map.is_empty() {
            Some(shape.moved(rng.below(6) as u8, ORIGIN))
        } else {
            rng.choose(&placements(&shape, &map)).cloned()
        };
        if let Some(spot) = spot {
            map.extend(&spot.cells);
            placed.push(spot);
        }
    }
    placed
}

fn placements(piece: &Shape, map: &BTreeMap<Hex, Terrain>) -> Vec<Shape> {
    let frontier: BTreeSet<Hex> = map
        .iter()
        .filter(|&(_, &t)| t == Terrain::Open)
        .flat_map(|(h, _)| h.neighbors())
        .filter(|n| !map.contains_key(n))
        .collect();
    let mut out = BTreeSet::new();
    for turns in 0..6 {
        let rotated = piece.moved(turns, ORIGIN);
        let shifts: BTreeSet<Hex> = rotated
            .open()
            .flat_map(|anchor| frontier.iter().map(move |&f| f - anchor))
            .collect();
        for shift in shifts {
            if rotated
                .cells
                .keys()
                .any(|&h| map.contains_key(&(h + shift)))
            {
                continue;
            }
            let cand = rotated.moved(0, shift);
            if seam_width(&cand, map) >= MIN_SEAM {
                out.insert(cand);
            }
        }
    }
    out.into_iter().collect()
}

fn seam_width(cand: &Shape, map: &BTreeMap<Hex, Terrain>) -> usize {
    let (mut map_side, mut piece_side) = (BTreeSet::new(), BTreeSet::new());
    for h in cand.open() {
        for n in h.neighbors() {
            if map.get(&n) == Some(&Terrain::Open) {
                map_side.insert(n);
                piece_side.insert(h);
            }
        }
    }
    map_side.len().min(piece_side.len())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::LazyLock;

    use super::*;
    use crate::game::spawn_gap;
    use crate::hex::{Deployment, SpawnGap, Traffic, connected};
    use crate::rng::doubles::{Lcg, Script, Zero};
    use crate::view::wall_span;

    const SEEDS: usize = 200;

    static BOARDS: LazyLock<Vec<Board>> = LazyLock::new(|| {
        let mut out: Vec<Board> = (0..SEEDS as u64).map(|s| generate(&mut Lcg(s))).collect();
        out.push(generate(&mut Zero));
        out.push(generate(&mut Script(vec![])));
        out
    });

    fn open_hexes<'a>(cells: impl IntoIterator<Item = &'a (Hex, Terrain)>) -> BTreeSet<Hex> {
        cells
            .into_iter()
            .filter(|(_, t)| *t == Terrain::Open)
            .map(|&(h, _)| h)
            .collect()
    }

    fn normalised(s: &Shape) -> Shape {
        let base = *s.cells.keys().next().unwrap();
        s.moved(0, ORIGIN - base)
    }

    fn matching_pieces(s: &Shape) -> Vec<&'static str> {
        let want = normalised(s);
        CATALOGUE
            .iter()
            .filter(|p| (0..6).any(|t| normalised(&p.shape().moved(t, ORIGIN)) == want))
            .map(|p| p.name)
            .collect()
    }

    fn art(art: &'static [&'static str]) -> Shape {
        Piece { name: "test", art }.shape()
    }

    const RING: &[&str] = &[
        r"    .   .",
        r"     / \",
        r"  . | . | .",
        r"     \ /",
        r"    .   .",
    ];

    #[test]
    fn each_cover_glyph_names_the_border_it_pictures() {
        let h = Hex::new;
        let only = |a: &'static [&'static str]| -> Edge {
            let [e] = art(a).cover.into_iter().collect::<Vec<_>>()[..] else {
                panic!("{a:?} is not one cover glyph")
            };
            e
        };
        let bar = only(&[r". | ."]);
        let back = only(&[r"    .", r"   \", r"  ."]);
        let slash = only(&[r".", r" /", r"  ."]);
        assert_eq!(bar, Edge::between(h(0, 0), h(1, 0)));
        assert_eq!(back, Edge::between(h(0, 1), h(1, 0)));
        assert_eq!(slash, Edge::between(h(0, 0), h(0, 1)));
        let run = |e: Edge| {
            let (from, to) = wall_span(e);
            to - from
        };
        assert!(run(bar).x.abs() < 1e-5, "`|` stands upright in the art");
        assert!(
            run(back).x * run(back).z > 0.0,
            "`\\` falls left to right, art down being world +z"
        );
        assert!(run(slash).x * run(slash).z < 0.0, "`/` rises left to right");
    }

    #[test]
    fn a_ringed_hex_has_cover_on_all_six_sides() {
        let ring = art(RING);
        let centre = Hex::new(1, 1);
        let want: BTreeSet<Edge> = centre.neighbors().map(|n| Edge::between(centre, n)).into();
        assert_eq!(ring.cover, want);
        assert_eq!(ring.cells.len(), 7);
    }

    #[test]
    #[should_panic(expected = "does not fit a NW/SE border")]
    fn a_glyph_on_the_wrong_border_panics() {
        art(&[r".", r" \", r"  ."]);
    }

    #[test]
    #[should_panic(expected = "not an open hex of the piece")]
    fn cover_beside_a_blocked_hex_panics() {
        art(&[r"    .   .   .", r"", r"  # | .   .   #"]);
    }

    #[test]
    #[should_panic(expected = "not an open hex of the piece")]
    fn cover_facing_outside_the_piece_panics() {
        art(&[r". |"]);
    }

    #[test]
    fn moving_a_shape_keeps_its_cover_between_its_own_open_hexes() {
        for s in CATALOGUE.iter().map(|p| p.shape()).chain([art(RING)]) {
            for t in 0..6 {
                for shift in [ORIGIN, Hex::new(3, -2), Hex::new(-5, 7)] {
                    let m = s.moved(t, shift);
                    let open: BTreeSet<Hex> = m.open().collect();
                    assert!(
                        m.cover
                            .iter()
                            .all(|e| e.hexes().iter().all(|h| open.contains(h))),
                        "{m:?}"
                    );
                    assert_eq!(m.cover.len(), s.cover.len());
                    assert_eq!(normalised(&m.moved(6 - t, ORIGIN)), normalised(&s));
                }
            }
        }
    }

    #[test]
    fn catalogue_pieces_are_well_formed() {
        let mut names = HashSet::new();
        for p in CATALOGUE {
            assert!(names.insert(p.name), "{} appears twice", p.name);
            let shape = p.shape();
            let open: BTreeSet<Hex> = shape.open().collect();
            let cells = &shape.cells;
            assert!(
                (5..=8).contains(&cells.len()),
                "{}: {} hexes",
                p.name,
                cells.len()
            );
            assert!(open.len() >= 4, "{}: {} open", p.name, open.len());
            for &h in &open {
                let mut rest = open.clone();
                rest.remove(&h);
                assert!(
                    connected(&rest),
                    "{}: removing {h:?} splits its floor",
                    p.name
                );
            }
            assert_eq!(
                matching_pieces(&shape),
                vec![p.name],
                "{} is congruent to another piece",
                p.name
            );
        }
        let shapes: Vec<Shape> = CATALOGUE.iter().map(|p| p.shape()).collect();
        assert!(
            shapes.iter().filter(|s| !s.cover.is_empty()).count() * 3 >= CATALOGUE.len() * 2,
            "most pieces carry cover"
        );
        assert!(
            shapes.iter().any(|s| s.open().any(|h| h
                .neighbors()
                .iter()
                .all(|&n| s.cover.contains(&Edge::between(h, n))))),
            "some hex is covered on all six sides"
        );
        let total: usize = shapes.iter().map(|s| s.cells.len()).sum();
        let largest = shapes.iter().map(|s| s.cells.len()).max().unwrap();
        assert!(
            total > TARGET_HEXES + largest,
            "the box holds only {total} hexes"
        );
    }

    #[test]
    fn generated_maps_are_sized_and_no_single_hex_cuts_the_floor() {
        for board in BOARDS.iter() {
            let cells: Vec<(Hex, Terrain)> = board.cells().map(|(h, c)| (h, c.terrain)).collect();
            assert!(cells.len() >= TARGET_HEXES, "{} hexes", cells.len());
            let open = open_hexes(&cells);
            assert!(connected(&open));
            for &h in &open {
                let mut rest = open.clone();
                rest.remove(&h);
                assert!(
                    connected(&rest),
                    "a hostile unit on {h:?} would cut the map"
                );
            }
        }
    }

    #[test]
    fn pieces_are_used_at_most_once_and_never_overlap() {
        for board in BOARDS.iter() {
            let piece_of: BTreeMap<Hex, u8> = board.cells().map(|(h, c)| (h, c.piece)).collect();
            let mut by_piece: BTreeMap<u8, Shape> = BTreeMap::new();
            for (h, c) in board.cells() {
                by_piece
                    .entry(c.piece)
                    .or_default()
                    .cells
                    .insert(h, c.terrain);
            }
            for e in board.cover_edges() {
                by_piece
                    .get_mut(&piece_of[&e.hexes()[0]])
                    .unwrap()
                    .cover
                    .insert(e);
            }
            let mut used = HashSet::new();
            for shape in by_piece.values() {
                let [name] = matching_pieces(shape)[..] else {
                    panic!("{shape:?} is no whole piece")
                };
                assert!(used.insert(name), "{name} used twice");
            }
        }
    }

    #[test]
    fn generated_maps_carry_cover_between_open_hexes_of_one_piece() {
        let mut with_cover = 0;
        for board in BOARDS.iter() {
            let cells: BTreeMap<Hex, Cell> = board.cells().collect();
            for e in board.cover_edges() {
                let [a, b] = e.hexes().map(|h| cells[&h]);
                assert!(
                    a.terrain == Terrain::Open && b.terrain == Terrain::Open,
                    "cover {e:?} faces a blocked hex"
                );
                assert_eq!(a.piece, b.piece, "cover {e:?} spans a seam");
            }
            with_cover += usize::from(board.cover_edges().next().is_some());
        }
        assert!(
            with_cover > BOARDS.len() * 9 / 10,
            "only {with_cover} of {} boards carry cover",
            BOARDS.len()
        );
    }

    #[test]
    fn same_seed_same_board() {
        let again = generate(&mut Lcg(42));
        assert_eq!(
            BOARDS[42].cells().collect::<Vec<_>>(),
            again.cells().collect::<Vec<_>>()
        );
        assert_eq!(
            BOARDS[42].cover_edges().collect::<Vec<_>>(),
            again.cover_edges().collect::<Vec<_>>()
        );
    }

    #[test]
    fn distinct_seeds_give_many_distinct_boards() {
        let layouts: BTreeSet<Shape> = BOARDS[..SEEDS]
            .iter()
            .map(|b| Shape {
                cells: b.cells().map(|(h, c)| (h, c.terrain)).collect(),
                cover: b.cover_edges().collect(),
            })
            .collect();
        assert!(
            layouts.len() > SEEDS * 95 / 100,
            "only {} distinct layouts",
            layouts.len()
        );
    }

    fn deployments(groups: &[usize]) -> impl Iterator<Item = (&'static Board, Deployment)> + '_ {
        BOARDS
            .iter()
            .zip(0..)
            .map(move |(b, s)| (b, b.deployment(4, groups, spawn_gap(), &mut Lcg(s))))
    }

    fn assert_spawns_open_reachable_and_distinct(board: &Board, d: &Deployment) {
        let spawns: Vec<Hex> = d
            .explorers
            .iter()
            .chain(d.groups.iter().flatten())
            .copied()
            .collect();
        assert_eq!(
            spawns.iter().collect::<HashSet<_>>().len(),
            spawns.len(),
            "{d:?}"
        );
        assert!(
            spawns
                .iter()
                .all(|&h| board.terrain(h) == Some(Terrain::Open)),
            "{d:?}"
        );
        let everywhere = board.reachable(d.explorers[0], u32::MAX, &Traffic::default());
        assert!(spawns[1..].iter().all(|h| everywhere.contains(h)), "{d:?}");
        for g in &d.groups {
            assert!(
                connected(&g.iter().copied().collect()),
                "group {g:?} is split"
            );
        }
    }

    fn assert_groups_keep_spawn_gap(board: &Board, d: &Deployment) {
        let none = Traffic::default();
        let SpawnGap {
            min_center_distance,
            min_enemy_distance,
        } = spawn_gap();
        for &e in &d.explorers {
            let too_close_for_enemies = board.reachable(e, min_enemy_distance - 1, &none);
            assert!(
                d.groups
                    .iter()
                    .flatten()
                    .all(|z| !too_close_for_enemies.contains(z)),
                "a drone can zap {e:?} on its first activation"
            );
            let too_close_for_centers = board.reachable(e, min_center_distance - 1, &none);
            assert!(
                d.groups
                    .iter()
                    .all(|g| !too_close_for_centers.contains(&g[0])),
                "a group reaches {e:?} in one exchange"
            );
        }
    }

    #[test]
    fn generated_maps_deploy_both_sides_apart_on_open_floor() {
        let mut full = 0;
        for (board, d) in deployments(&[4; 4]) {
            assert_eq!(d.explorers.len(), 4);
            assert!(
                (2..=4).contains(&d.groups.len()),
                "{} groups",
                d.groups.len()
            );
            assert!(d.groups.iter().all(|g| g.len() == 4), "{d:?}");
            assert_spawns_open_reachable_and_distinct(board, &d);
            assert_groups_keep_spawn_gap(board, &d);
            full += usize::from(d.groups.len() == 4);
        }
        assert!(
            full >= BOARDS.len() * 95 / 100,
            "only {full} of {} boards fit 4 groups",
            BOARDS.len()
        );
    }

    #[test]
    fn deployment_places_several_groups_disjoint_and_contiguous() {
        for (board, d) in deployments(&[3, 2]) {
            assert_eq!(
                d.groups.iter().map(Vec::len).collect::<Vec<_>>(),
                vec![3, 2]
            );
            assert_spawns_open_reachable_and_distinct(board, &d);
        }
    }

    #[test]
    fn deployment_stops_when_no_safe_room() {
        for (board, d) in deployments(&[4; 20]) {
            assert!(
                (1..20).contains(&d.groups.len()),
                "{} groups",
                d.groups.len()
            );
            assert!(d.groups.iter().all(|g| g.len() == 4), "{d:?}");
            assert_spawns_open_reachable_and_distinct(board, &d);
            assert_groups_keep_spawn_gap(board, &d);
        }
    }

    #[test]
    fn group_center_varies_with_rng_on_some_board() {
        let varies = |b: &Board| {
            (0..8)
                .map(|s| b.deployment(4, &[4], spawn_gap(), &mut Lcg(s)).groups[0][0])
                .collect::<HashSet<_>>()
                .len()
                > 1
        };
        assert!(BOARDS.iter().any(varies));
    }
}
