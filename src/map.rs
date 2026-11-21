use std::collections::{BTreeMap, BTreeSet};

use crate::hex::{Board, Cell, Hex, Terrain};
use crate::rng::Rng;

const TARGET_HEXES: usize = 64;

const MIN_SEAM: usize = 2;

struct Piece {
    name: &'static str,
    art: &'static [&'static str],
}

const CATALOGUE: &[Piece] = &[
    Piece { name: "Plinth", art: &[
        r"    .   .",
        r"",
        r"  .   #   .",
        r"",
        r"    .   .",
    ]},
    Piece { name: "Gantry", art: &[
        r".   .   .",
        r"",
        r"  .   .   .",
    ]},
    Piece { name: "Causeway", art: &[
        r".   .   .   .",
        r"",
        r"  .   .   .   .",
    ]},
    Piece { name: "Rampart", art: &[
        r"#   #   #",
        r"",
        r"  .   .   .",
        r"",
        r"    .   .",
    ]},
    Piece { name: "Doorway", art: &[
        r"    .   .   .",
        r"",
        r"  #   .   .   #",
    ]},
    Piece { name: "Stair", art: &[
        r".   .",
        r"",
        r"  .   .   .",
        r"",
        r"    .   .   #",
    ]},
    Piece { name: "Wedge", art: &[
        r".   .   .",
        r"",
        r"  .   .",
        r"",
        r"    .",
    ]},
    Piece { name: "Bastion", art: &[
        r"    #   .",
        r"",
        r"  .   .   .",
        r"",
        r"    .   .   #",
    ]},
    Piece { name: "Bulwark", art: &[
        r".   .   .   #",
        r"",
        r"  .   .   #",
    ]},
    Piece { name: "Cloister", art: &[
        r"    .   .",
        r"",
        r"  .   .   .",
        r"",
        r"    #   #",
    ]},
    Piece { name: "Spur", art: &[
        r"#",
        r"",
        r"  .   .",
        r"",
        r"    .   .",
        r"",
        r"      .   .",
    ]},
    Piece { name: "Gatehouse", art: &[
        r"    .   .",
        r"",
        r"  #   .   .   #",
        r"",
        r"    .   .",
    ]},
];

impl Piece {
    /// Line `l`, column `x` is the doubled axial point `((x - l) / 2, l)`: twice a hex centre
    /// when both coordinates are even. A hex step is 4 columns by 2 lines, about square in a
    /// terminal, so the art is a faithful picture. Panics, naming the piece, on a glyph
    /// anywhere else.
    fn cells(&self) -> Vec<(Hex, Terrain)> {
        let mut out = Vec::new();
        for (l, line) in self.art.iter().enumerate() {
            for (x, ch) in line.chars().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let (x, l) = (x as i32, l as i32);
                assert!((x - l).rem_euclid(2) == 0, "{}: line {l} column {x} is between sites", self.name);
                let (sq, sr) = ((x - l) / 2, l);
                let terrain = match (sq.rem_euclid(2), sr.rem_euclid(2), ch) {
                    (0, 0, '.') => Terrain::Open,
                    (0, 0, '#') => Terrain::Blocked,
                    _ => panic!("{}: {ch:?} at line {l} column {x} is not a hex", self.name),
                };
                out.push((Hex::new(sq / 2, sr / 2), terrain));
            }
        }
        out
    }
}

pub fn generate(rng: &mut impl Rng) -> Board {
    Board::new(assemble(rng).into_iter().enumerate().flat_map(|(i, cells)| {
        cells.into_iter().map(move |(h, terrain)| (h, Cell { terrain, piece: i as u8 }))
    }))
}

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
        if let Some(spot) = spot {
            map.extend(spot.iter().copied());
            placed.push(spot);
        }
    }
    placed
}

fn placements(piece: &[(Hex, Terrain)], map: &BTreeMap<Hex, Terrain>) -> Vec<Vec<(Hex, Terrain)>> {
    let frontier: BTreeSet<Hex> = map
        .iter()
        .filter(|&(_, &t)| t == Terrain::Open)
        .flat_map(|(h, _)| h.neighbors())
        .filter(|n| !map.contains_key(n))
        .collect();
    let mut out = BTreeSet::new();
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
                out.insert(cand);
            }
        }
    }
    out.into_iter().collect()
}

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
    use crate::game::{Kind, stats};
    use crate::rng::doubles::{Lcg, Script, Zero};

    const SEEDS: usize = 200;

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

    fn normalised(mut cells: Vec<(Hex, Terrain)>) -> Vec<(Hex, Terrain)> {
        cells.sort();
        let base = cells[0].0;
        cells.iter().map(|&(h, t)| (h - base, t)).collect()
    }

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

    #[test]
    fn generated_maps_deploy_both_sides_apart_on_open_floor() {
        let none = HashSet::new();
        let (explorer_move, drone_move) = (stats(Kind::Explorer).move_hexes, stats(Kind::Drone).move_hexes);
        let zap_reach = drone_move + 1;
        let one_exchange = explorer_move + drone_move + 1;
        for board in BOARDS.iter() {
            let d = board.deployment(4, 4);
            let spawns: Vec<Hex> = d.explorers.iter().chain(&d.drones).copied().collect();
            assert_eq!(spawns.iter().collect::<HashSet<_>>().len(), 8, "{d:?}");
            assert!(spawns.iter().all(|&h| board.terrain(h) == Some(Terrain::Open)), "{d:?}");
            let everywhere = board.reachable(d.explorers[0], u32::MAX, &none);
            assert!(spawns[1..].iter().all(|h| everywhere.contains(h)), "{d:?}");
            for &e in &d.explorers {
                let near = board.reachable(e, zap_reach, &none);
                assert!(d.drones.iter().all(|z| !near.contains(z)), "a drone can zap {e:?} on its first activation");
                assert!(!board.reachable(e, one_exchange, &none).contains(&d.drones[0]), "first drone reaches {e:?} in one exchange");
            }
        }
    }
}
