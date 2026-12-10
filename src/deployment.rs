//! Where each side starts on a fresh board. Explorers bunch at one far end. Each enemy group
//! keeps at least the spawn gap from the explorers and is centred near the hex farthest from
//! every unit placed so far. Pure; it picks hexes, and game.rs creates the units on them.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use crate::board::{Board, Footing, Terrain, Traffic};
use crate::hex::Hex;
use crate::rng::Rng;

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
    /// No enemy starts in sight of an explorer this close.
    pub min_unseen_distance: u32,
}

const MAX_CENTER_SLACK: u32 = 3;

impl Deployment {
    pub fn place(
        board: &Board,
        explorers: usize,
        group_sizes: &[usize],
        gap: SpawnGap,
        rng: &mut impl Rng,
    ) -> Deployment {
        let explorers = place_explorers(board, explorers);
        let groups = place_groups(board, &explorers, group_sizes, gap, rng);
        Deployment { explorers, groups }
    }
}

fn place_explorers(board: &Board, count: usize) -> Vec<Hex> {
    let from_far_end = board.walk_distances(&[find_far_end(board)], u32::MAX, &Traffic::default());
    take_nearest(&from_far_end, count).unwrap_or_else(|| {
        panic!(
            "{} open hexes cannot fit {count} explorers",
            from_far_end.len()
        )
    })
}

fn find_far_end(board: &Board) -> Hex {
    let first_open = board
        .cells()
        .find(|(_, c)| c.terrain == Terrain::Open)
        .map(|(h, _)| h)
        .expect("a board with open floor");
    let from_first_open = board.walk_distances(&[first_open], u32::MAX, &Traffic::default());
    let (&far_end, _) = from_first_open
        .iter()
        .max_by_key(|&(&h, &d)| (d, Reverse(h)))
        .unwrap();
    far_end
}

fn place_groups(
    board: &Board,
    explorers: &[Hex],
    sizes: &[usize],
    gap: SpawnGap,
    rng: &mut impl Rng,
) -> Vec<Vec<Hex>> {
    let no_traffic = Traffic::default();
    let distance_to_explorers = board.walk_distances(explorers, u32::MAX, &no_traffic);
    let mut distance_to_units = distance_to_explorers.clone();
    let mut off_limits: HashSet<Hex> = distance_to_explorers
        .iter()
        .filter(|&(_, &d)| d < gap.min_enemy_distance)
        .map(|(&h, _)| h)
        .collect();
    let in_sight: HashSet<Hex> = distance_to_explorers
        .keys()
        .copied()
        .filter(|&h| {
            explorers
                .iter()
                .any(|&e| h.distance(e) < gap.min_unseen_distance && board.has_line_of_sight(h, e))
        })
        .collect();
    let mut groups = Vec::new();
    for &size in sizes {
        let off_limits_or_seen: HashSet<Hex> = off_limits.union(&in_sight).copied().collect();
        let mut place = |off_limits: &HashSet<Hex>| {
            let possible_centers: Vec<Hex> = distance_to_units
                .keys()
                .copied()
                .filter(|h| {
                    !off_limits.contains(h) && distance_to_explorers[h] >= gap.min_center_distance
                })
                .collect();
            let center = pick_center(&possible_centers, &distance_to_units, rng)?;
            grow_group(board, center, size, off_limits)
        };
        // Better a group in sight than too few groups.
        let Some(group) = place(&off_limits_or_seen).or_else(|| place(&off_limits)) else {
            break;
        };
        for (h, d) in board.walk_distances(&group, u32::MAX, &no_traffic) {
            distance_to_units
                .entry(h)
                .and_modify(|old| *old = (*old).min(d));
        }
        off_limits.extend(&group);
        groups.push(group);
    }
    groups
}

fn grow_group(
    board: &Board,
    center: Hex,
    size: usize,
    off_limits: &HashSet<Hex>,
) -> Option<Vec<Hex>> {
    let walls: Traffic = off_limits.iter().map(|&h| (h, Footing::Wall)).collect();
    take_nearest(&board.walk_distances(&[center], u32::MAX, &walls), size)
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
    use crate::game::{Kind, spawn_gap};
    use crate::hex::connected;
    use crate::map::BOARDS;
    use crate::rng::doubles::Lcg;

    fn gap() -> SpawnGap {
        spawn_gap(&[Kind::Explorer], &[Kind::DRONE])
    }

    fn deployments(
        groups: &[usize],
        gap: SpawnGap,
    ) -> impl Iterator<Item = (&'static Board, Deployment)> + '_ {
        BOARDS
            .iter()
            .zip(0..)
            .map(move |(b, s)| (b, Deployment::place(b, 4, groups, gap, &mut Lcg(s))))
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

    fn every_enemy_starts_out_of_sight(board: &Board, d: &Deployment, gap: SpawnGap) -> bool {
        let reach = gap.min_unseen_distance;
        d.groups.iter().flatten().all(|&z| {
            !d.explorers
                .iter()
                .any(|&e| z.distance(e) < reach && board.has_line_of_sight(z, e))
        })
    }

    fn assert_groups_keep_spawn_gap(board: &Board, d: &Deployment, gap: SpawnGap) {
        let none = Traffic::default();
        let SpawnGap {
            min_center_distance,
            min_enemy_distance,
            ..
        } = gap;
        for &e in &d.explorers {
            let too_close_for_enemies = board.reachable(e, min_enemy_distance - 1, &none);
            assert!(
                d.groups
                    .iter()
                    .flatten()
                    .all(|z| !too_close_for_enemies.contains(z)),
                "an enemy can reach {e:?} with one move"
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

    /// Places four groups of four on every generated board. Each group keeps `gap`, at least
    /// `min_percent_fitting_four` of the boards fit all four, and nearly every board starts every
    /// enemy out of sight.
    fn assert_deploys_apart(gap: SpawnGap, min_percent_fitting_four: usize) {
        let (mut unseen, mut by_groups) = (0, [0_usize; 5]);
        for (board, d) in deployments(&[4; 4], gap) {
            assert_eq!(d.explorers.len(), 4);
            assert!(
                (2..=4).contains(&d.groups.len()),
                "{} groups",
                d.groups.len()
            );
            assert!(d.groups.iter().all(|g| g.len() == 4), "{d:?}");
            assert_spawns_open_reachable_and_distinct(board, &d);
            assert_groups_keep_spawn_gap(board, &d, gap);
            by_groups[d.groups.len()] += 1;
            unseen += usize::from(every_enemy_starts_out_of_sight(board, &d, gap));
        }
        let counts = format!(
            "of {} boards, {} fit 2 groups, {} fit 3, {} fit 4, {unseen} start every enemy unseen",
            BOARDS.len(),
            by_groups[2],
            by_groups[3],
            by_groups[4]
        );
        assert!(unseen >= BOARDS.len() * 90 / 100, "{counts}");
        assert!(
            by_groups[4] >= BOARDS.len() * min_percent_fitting_four / 100,
            "{counts}"
        );
    }

    #[test]
    fn generated_maps_deploy_both_sides_apart_on_open_floor() {
        assert_deploys_apart(gap(), 95);
    }

    /// Ur-Ghuls move a hex further, so their wider gap leaves some boards room for three groups.
    /// A game already deals two to four groups, so three still plays as a normal game.
    #[test]
    fn groups_keep_the_wider_ur_ghul_gap() {
        assert_deploys_apart(
            spawn_gap(&[Kind::Explorer], &[Kind::DRONE, Kind::UR_GHUL]),
            90,
        );
    }

    #[test]
    fn deployment_places_several_groups_disjoint_and_contiguous() {
        for (board, d) in deployments(&[3, 2], gap()) {
            assert_eq!(
                d.groups.iter().map(Vec::len).collect::<Vec<_>>(),
                vec![3, 2]
            );
            assert_spawns_open_reachable_and_distinct(board, &d);
        }
    }

    #[test]
    fn deployment_stops_when_no_safe_room() {
        for (board, d) in deployments(&[4; 20], gap()) {
            assert!(
                (1..20).contains(&d.groups.len()),
                "{} groups",
                d.groups.len()
            );
            assert!(d.groups.iter().all(|g| g.len() == 4), "{d:?}");
            assert_spawns_open_reachable_and_distinct(board, &d);
            assert_groups_keep_spawn_gap(board, &d, gap());
        }
    }

    #[test]
    fn group_center_varies_with_rng_on_some_board() {
        let varies = |b: &Board| {
            (0..8)
                .map(|s| Deployment::place(b, 4, &[4], gap(), &mut Lcg(s)).groups[0][0])
                .collect::<HashSet<_>>()
                .len()
                > 1
        };
        assert!(BOARDS.iter().any(varies));
    }
}
