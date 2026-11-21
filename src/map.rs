//! Random maps assembled from a box of hand-authored pieces.

use std::collections::{BTreeMap, BTreeSet};

use crate::hex::{Board, Cell, Hex, Terrain};
use crate::rng::Rng;

/// Assembly stops once the map holds at least this many hexes, cover included. With 5 to 8
/// hex pieces that is about ten pieces, leaving two or three in the box.
const TARGET_HEXES: usize = 64;

/// A new piece must touch the map through at least this many open hexes on each side of the
/// seam. Two per side guarantees two disjoint open-open contacts, so one unit standing on a
/// seam never cuts the map (units block movement, allies too).
const MIN_SEAM: usize = 2;

/// One physical tile in the box.
///
/// Art legend: `.` open floor, `#` cover, space for nothing. Line index is axial `r`.
/// Character column `c` is doubled-width, so axial `q = (c - r) / 2` and `c - r` must be
/// even. Columns are proportional to on-screen x, so the art looks like the board does.
///
/// Authoring invariants, checked by `catalogue_pieces_are_well_formed`: the art parses, 5 to
/// 8 hexes, at least 4 open, and the open hexes stay connected after removing any one of
/// them. With the seam rule, that last one keeps every assembled map free of one-hex necks.
struct Piece {
    name: &'static str,
    art: &'static [&'static str],
}

/// The box. Each entry is used at most once per map, and generation shuffles it.
const CATALOGUE: &[Piece] = &[
    Piece { name: "Plinth", art: &[
        "  . .",
        " . # .",
        "  . .",
    ]},
    Piece { name: "Gantry", art: &[
        ". . .",
        " . . .",
    ]},
    Piece { name: "Causeway", art: &[
        ". . . .",
        " . . . .",
    ]},
    Piece { name: "Rampart", art: &[
        "# # #",
        " . . .",
        "  . .",
    ]},
    Piece { name: "Doorway", art: &[
        "  . . .",
        " # . . #",
    ]},
    Piece { name: "Stair", art: &[
        ". .",
        " . . .",
        "  . . #",
    ]},
    Piece { name: "Wedge", art: &[
        ". . .",
        " . .",
        "  .",
    ]},
    Piece { name: "Bastion", art: &[
        "  # .",
        " . . .",
        "  . . #",
    ]},
    Piece { name: "Bulwark", art: &[
        ". . . #",
        " . . #",
    ]},
    Piece { name: "Cloister", art: &[
        "  . .",
        " . . .",
        "  # #",
    ]},
    Piece { name: "Spur", art: &[
        "#",
        " . .",
        "  . .",
        "   . .",
    ]},
    Piece { name: "Gatehouse", art: &[
        "  . .",
        " # . . #",
        "  . .",
    ]},
];

impl Piece {
    /// Cells in authoring coordinates. Panics with the piece name and position on malformed
    /// art; the catalogue test parses every piece, so a typo fails `cargo test`, not the game.
    fn cells(&self) -> Vec<(Hex, Terrain)> {
        let mut out = Vec::new();
        for (r, line) in self.art.iter().enumerate() {
            for (c, ch) in line.chars().enumerate() {
                let terrain = match ch {
                    ' ' => continue,
                    '.' => Terrain::Open,
                    '#' => Terrain::Cover,
                    _ => panic!("{}: {ch:?} at line {r} column {c}", self.name),
                };
                let (c, r) = (c as i32, r as i32);
                assert!((c - r).rem_euclid(2) == 0, "{}: line {r} column {c} is between hexes", self.name);
                out.push((Hex::new((c - r) / 2, r), terrain));
            }
        }
        out
    }
}

/// A random map assembled from the catalogue. Terminates with a valid board for every RNG,
/// including one that always returns 0.
pub fn generate(rng: &mut impl Rng) -> Board {
    Board::new(assemble(rng).into_iter().enumerate().flat_map(|(i, cells)| {
        cells.into_iter().map(move |(h, terrain)| (h, Cell { terrain, piece: i as u8 }))
    }))
}

/// Placed pieces in placement order, each rotated and translated onto the map.
///
/// One pass over the shuffled box makes "at most once" the loop's shape. Connectivity holds
/// by induction: each piece's open hexes are connected and every seam has an open contact.
fn assemble(rng: &mut impl Rng) -> Vec<Vec<(Hex, Terrain)>> {
    let mut order: Vec<usize> = (0..CATALOGUE.len()).collect();
    rng.shuffle(&mut order);
    let mut map: BTreeMap<Hex, Terrain> = BTreeMap::new();
    let mut placed = Vec::new();
    for i in order {
        if map.len() >= TARGET_HEXES {
            break;
        }
        let cells = CATALOGUE[i].cells();
        let spot = if map.is_empty() {
            let turns = rng.below(6) as u8;
            Some(cells.iter().map(|&(h, t)| (h.rotate(turns), t)).collect())
        } else {
            rng.choose(&placements(&cells, &map)).cloned()
        };
        // A piece with no legal spot stays in the box and the next one is tried.
        if let Some(spot) = spot {
            map.extend(spot.iter().copied());
            placed.push(spot);
        }
    }
    placed
}

/// Every legal spot for `piece` against `map`, sorted and deduplicated by resulting cells.
///
/// Any legal spot puts some open piece hex on a frontier hex, so mapping each open hex onto
/// each frontier hex under each turn enumerates them all. Dedup by cells, not by (turn,
/// offset), keeps symmetric pieces from being weighted up by their symmetries; sorting makes
/// `choose` reproducible.
fn placements(piece: &[(Hex, Terrain)], map: &BTreeMap<Hex, Terrain>) -> Vec<Vec<(Hex, Terrain)>> {
    let frontier: BTreeSet<Hex> = map
        .iter()
        .filter(|&(_, &t)| t == Terrain::Open)
        .flat_map(|(h, _)| h.neighbors())
        .filter(|n| !map.contains_key(n))
        .collect();
    let mut out = Vec::new();
    for turns in 0..6 {
        let rotated: Vec<(Hex, Terrain)> = piece.iter().map(|&(h, t)| (h.rotate(turns), t)).collect();
        let shifts: BTreeSet<Hex> = rotated
            .iter()
            .filter(|&&(_, t)| t == Terrain::Open)
            .flat_map(|&(anchor, _)| frontier.iter().map(move |&f| f - anchor))
            .collect();
        for shift in shifts {
            if rotated.iter().any(|&(h, _)| map.contains_key(&(h + shift))) {
                continue;
            }
            let mut cand: Vec<(Hex, Terrain)> = rotated.iter().map(|&(h, t)| (h + shift, t)).collect();
            if seam_width(&cand, map) >= MIN_SEAM {
                cand.sort();
                out.push(cand);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// min(distinct map-side hexes, distinct piece-side hexes) over open-open adjacent pairs.
/// Two per side implies two disjoint contacts: a contact graph with two touching hexes on
/// each side cannot be a star.
fn seam_width(cand: &[(Hex, Terrain)], map: &BTreeMap<Hex, Terrain>) -> usize {
    let (mut map_side, mut piece_side) = (BTreeSet::new(), BTreeSet::new());
    for &(h, _) in cand.iter().filter(|&&(_, t)| t == Terrain::Open) {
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
    use crate::rng::doubles::{Lcg, Script, Zero};

    const SEEDS: usize = 200;

    /// Seeds `0..SEEDS` in order, then the two degenerate doubles. Shared because generation
    /// is the slow part of this suite.
    static BOARDS: LazyLock<Vec<Board>> = LazyLock::new(|| {
        let mut out: Vec<Board> = (0..SEEDS as u64).map(|s| generate(&mut Lcg(s))).collect();
        out.push(generate(&mut Zero));
        out.push(generate(&mut Script(vec![])));
        out
    });

    fn connected(hexes: &BTreeSet<Hex>) -> bool {
        let Some(&start) = hexes.first() else { return true };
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

    fn open_hexes<'a>(cells: impl IntoIterator<Item = &'a (Hex, Terrain)>) -> BTreeSet<Hex> {
        cells.into_iter().filter(|(_, t)| *t == Terrain::Open).map(|&(h, _)| h).collect()
    }

    /// `cells` translated so its smallest hex is the origin, sorted. Translation preserves
    /// `Hex` order, so equal shapes normalise to equal vectors.
    fn normalised(mut cells: Vec<(Hex, Terrain)>) -> Vec<(Hex, Terrain)> {
        cells.sort();
        let base = cells[0].0;
        cells.iter().map(|&(h, t)| (h - base, t)).collect()
    }

    /// Catalogue entries whose shape, under some turn, is exactly `cells`.
    fn matching_pieces(cells: &[(Hex, Terrain)]) -> Vec<&'static str> {
        let want = normalised(cells.to_vec());
        CATALOGUE
            .iter()
            .filter(|p| (0..6).any(|t| normalised(p.cells().iter().map(|&(h, k)| (h.rotate(t), k)).collect()) == want))
            .map(|p| p.name)
            .collect()
    }

    #[test]
    fn catalogue_pieces_are_well_formed() {
        let mut names = HashSet::new();
        for p in CATALOGUE {
            assert!(names.insert(p.name), "{} appears twice", p.name);
            let cells = p.cells();
            let open = open_hexes(&cells);
            assert!((5..=8).contains(&cells.len()), "{}: {} hexes", p.name, cells.len());
            assert!(open.len() >= 4, "{}: {} open", p.name, open.len());
            for &h in &open {
                let mut rest = open.clone();
                rest.remove(&h);
                assert!(connected(&rest), "{}: removing {h:?} splits its floor", p.name);
            }
            assert_eq!(matching_pieces(&cells), vec![p.name], "{} is congruent to another piece", p.name);
        }
        let total: usize = CATALOGUE.iter().map(|p| p.cells().len()).sum();
        let largest = CATALOGUE.iter().map(|p| p.cells().len()).max().unwrap();
        assert!(total > TARGET_HEXES + largest, "the box holds only {total} hexes");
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
                assert!(connected(&rest), "a unit on {h:?} would cut the map");
            }
        }
    }

    #[test]
    fn pieces_are_used_at_most_once_and_never_overlap() {
        for board in BOARDS.iter() {
            let mut by_piece: BTreeMap<u8, Vec<(Hex, Terrain)>> = BTreeMap::new();
            for (h, c) in board.cells() {
                by_piece.entry(c.piece).or_default().push((h, c.terrain));
            }
            let mut used = HashSet::new();
            for cells in by_piece.values() {
                // An overlap would leave the earlier piece with missing cells, matching nothing.
                let [name] = matching_pieces(cells)[..] else { panic!("{cells:?} is no whole piece") };
                assert!(used.insert(name), "{name} used twice");
            }
        }
    }

    #[test]
    fn same_seed_same_board() {
        let again = generate(&mut Lcg(42));
        assert_eq!(BOARDS[42].cells().collect::<Vec<_>>(), again.cells().collect::<Vec<_>>());
    }

    #[test]
    fn distinct_seeds_give_many_distinct_boards() {
        let layouts: BTreeSet<Vec<(Hex, Terrain)>> =
            BOARDS[..SEEDS].iter().map(|b| b.cells().map(|(h, c)| (h, c.terrain)).collect()).collect();
        assert!(layouts.len() > SEEDS * 95 / 100, "only {} distinct layouts", layouts.len());
    }

    /// A drone moves 2 and zaps only when adjacent, so one that starts 4 or more steps from
    /// every explorer cannot zap on its first activation. The first drone sits at the far end:
    /// 7 or more steps means one explorer move (3) plus one drone move (2) cannot bring it into
    /// contact. Over 200 seeds the closest drone was 4 steps away and the first drone 8.
    #[test]
    fn generated_maps_deploy_both_sides_apart_on_open_floor() {
        let none = HashSet::new();
        for board in BOARDS.iter() {
            let d = board.deployment(4, 4);
            let spawns: Vec<Hex> = d.explorers.iter().chain(&d.drones).copied().collect();
            assert_eq!(spawns.iter().collect::<HashSet<_>>().len(), 8, "{d:?}");
            assert!(spawns.iter().all(|&h| board.terrain(h) == Some(Terrain::Open)), "{d:?}");
            let everywhere = board.reachable(d.explorers[0], u32::MAX, &none);
            assert!(spawns[1..].iter().all(|h| everywhere.contains(h)), "{d:?}");
            for &e in &d.explorers {
                let near = board.reachable(e, 3, &none);
                assert!(d.drones.iter().all(|z| !near.contains(z)), "a drone starts within 3 of {e:?}");
                assert!(!board.reachable(e, 6, &none).contains(&d.drones[0]), "first drone within 6 of {e:?}");
            }
        }
    }
}
