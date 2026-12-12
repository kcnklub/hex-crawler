//! Hex grid maths: axial coordinates, neighbours, distance, rotation, conversion to and from
//! flat 2D positions, the border between two hexes (`Edge`), and the lines line of sight
//! follows. Pure; knows nothing about boards or units.

#[cfg(test)]
use std::collections::BTreeSet;
use std::ops::{Add, Sub};

use serde::{Deserialize, Serialize};

const SQRT3: f32 = 1.732_050_8;

/// Axial coordinates on a pointy-top hex grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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

    pub fn hexes_between_on_each_side(self, to: Hex) -> [impl Iterator<Item = Hex>; 2] {
        NUDGE_TO_EACH_SIDE.map(|nudge| line(self, to, nudge))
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

/// The border between two neighbouring hexes. Each physical border has exactly one value.
/// Read back through `try_between`, so a snapshot cannot hold a border between non-neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(into = "[Hex; 2]", try_from = "[Hex; 2]")]
pub struct Edge {
    lo: Hex,
    hi: Hex,
}

impl Edge {
    /// `None` unless `a` and `b` are neighbours.
    pub fn try_between(a: Hex, b: Hex) -> Option<Edge> {
        (a.distance(b) == 1).then(|| Edge {
            lo: a.min(b),
            hi: a.max(b),
        })
    }

    /// Panics unless `a` and `b` are neighbours.
    pub fn between(a: Hex, b: Hex) -> Edge {
        Edge::try_between(a, b).unwrap_or_else(|| panic!("{a:?} and {b:?} share no border"))
    }

    pub fn hexes(self) -> [Hex; 2] {
        [self.lo, self.hi]
    }
}

impl From<Edge> for [Hex; 2] {
    fn from(e: Edge) -> [Hex; 2] {
        e.hexes()
    }
}

impl TryFrom<[Hex; 2]> for Edge {
    type Error = String;
    fn try_from([a, b]: [Hex; 2]) -> Result<Edge, String> {
        Edge::try_between(a, b).ok_or_else(|| format!("{a:?} and {b:?} share no border"))
    }
}

const NUDGE_TO_EACH_SIDE: [(f32, f32); 2] = [(1e-3, 2e-3), (-1e-3, -2e-3)];

fn line(from: Hex, to: Hex, (nudge_q, nudge_r): (f32, f32)) -> impl Iterator<Item = Hex> {
    let n = from.distance(to);
    let (q0, r0) = (from.q as f32 + nudge_q, from.r as f32 + nudge_r);
    let (dq, dr) = ((to.q - from.q) as f32, (to.r - from.r) as f32);
    (1..n).map(move |i| {
        let t = i as f32 / n as f32;
        cube_round(q0 + dq * t, r0 + dr * t)
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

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
    fn an_edge_reads_back_only_between_neighbours() {
        let edge = Edge::between(Hex::new(1, 0), Hex::new(0, 0));
        let json = serde_json::to_string(&edge).unwrap();
        assert_eq!(serde_json::from_str::<Edge>(&json).unwrap(), edge);
        let apart = r#"[{"q":0,"r":0},{"q":2,"r":0}]"#;
        assert!(serde_json::from_str::<Edge>(apart).is_err());
    }
}
