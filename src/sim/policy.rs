use std::cmp::Reverse;
use std::fmt;

use crate::game::{DICE_PER_ACTIVATION, DRONES, Die, EXPLORERS, Game, Kind, Phase, Unit, UnitId};
use crate::hex::Hex;
use crate::rng::{Pcg, Rng};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    Move { die: usize, to: Hex },
    Attack { die: usize, target: UnitId },
    End,
}

impl fmt::Display for Decision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Decision::Move { die, to } => write!(f, "move die {die} -> ({},{})", to.q, to.r),
            Decision::Attack { die, target } => write!(f, "attack die {die} -> unit {target}"),
            Decision::End => write!(f, "end"),
        }
    }
}

/// `legal` is every decision the game will accept, sorted, `End` always last.
pub struct Turn<'a> {
    pub game: &'a Game,
    pub unit: &'a Unit,
    pub dice: &'a [Die],
    pub legal: Vec<Decision>,
}

impl<'a> Turn<'a> {
    /// None outside an explorer activation.
    pub fn new(game: &'a Game) -> Option<Turn<'a>> {
        let Phase::ExplorerActivation { unit, dice, .. } = &game.phase else {
            return None;
        };
        let unit = game.unit(*unit)?;
        let mut legal: Vec<Decision> = (0..dice.len())
            .flat_map(|die| {
                let moves = game.move_targets_with(die).into_iter().map(move |to| Decision::Move { die, to });
                let attacks = game.attack_targets_with(die).into_iter().map(move |target| Decision::Attack { die, target });
                moves.chain(attacks)
            })
            .collect();
        legal.push(Decision::End);
        legal.sort();
        Some(Turn { game, unit, dice, legal })
    }
}

/// A policy is a pure function of the turn and its rng, so it cannot carry state from one
/// decision, game or thread to the next.
#[derive(Clone, Copy, Debug)]
pub struct Policy {
    /// Stable, unique, lowercase.
    pub name: &'static str,
    pub decide: fn(&Turn<'_>, &mut Pcg) -> Decision,
    /// A fuzz policy may return decisions the game rejects. Its rejections are not failures, but
    /// they must leave the game untouched.
    pub fuzz: bool,
}

pub const RANDOM: Policy = Policy { name: "random", decide: random, fuzz: false };
pub const GREEDY: Policy = Policy { name: "greedy", decide: greedy, fuzz: false };
pub const IDLE: Policy = Policy { name: "idle", decide: idle, fuzz: false };
pub const CHAOS: Policy = Policy { name: "chaos", decide: chaos, fuzz: true };

pub const POLICIES: &[Policy] = &[RANDOM, GREEDY, IDLE, CHAOS];

pub fn by_name(name: &str) -> Option<Policy> {
    POLICIES.iter().copied().find(|p| p.name == name)
}

fn random(turn: &Turn<'_>, rng: &mut Pcg) -> Decision {
    *rng.choose(&turn.legal).expect("End is always legal")
}

fn greedy(turn: &Turn<'_>, _: &mut Pcg) -> Decision {
    let face = |die: usize| turn.dice[die].value;
    let hp = |id: UnitId| turn.game.unit(id).map_or(i32::MAX, |u| u.hp);
    let strike = turn
        .legal
        .iter()
        .filter_map(|d| match *d {
            Decision::Attack { die, target } => Some((die, target)),
            _ => None,
        })
        .max_by_key(|&(die, target)| (face(die), Reverse(hp(target)), Reverse(target)));
    if let Some((die, target)) = strike {
        return Decision::Attack { die, target };
    }

    let me = turn.unit.pos;
    let drone = turn.game.units.iter().filter(|u| u.kind == Kind::Drone).min_by_key(|u| (u.pos.distance(me), u.id));
    let cheapest = (0..turn.dice.len()).filter(|&i| !turn.dice[i].spent).min_by_key(|&i| (face(i), i));
    let (Some(drone), Some(die)) = (drone, cheapest) else {
        return Decision::End;
    };
    let closest = turn
        .legal
        .iter()
        .filter_map(|d| match *d {
            Decision::Move { die: d, to } if d == die => Some(to),
            _ => None,
        })
        .min_by_key(|&to| (to.distance(drone.pos), to));
    match closest {
        Some(to) if to.distance(drone.pos) < me.distance(drone.pos) => Decision::Move { die, to },
        _ => Decision::End,
    }
}

fn idle(_: &Turn<'_>, _: &mut Pcg) -> Decision {
    Decision::End
}

/// Chaos names die indices below twice the dice rolled, so half of them name no die.
const CHAOS_DICE: u32 = 2 * DICE_PER_ACTIVATION as u32;
/// Chaos aims at hexes with both coordinates in `-CHAOS_REACH..CHAOS_REACH`, wider than a
/// generated map, so some aims fall off the board.
const CHAOS_REACH: i32 = 30;
/// Chaos names unit ids below half again the units a game starts with, so some name no unit.
const CHAOS_IDS: u32 = (EXPLORERS + DRONES) as u32 * 3 / 2;

fn chaos(turn: &Turn<'_>, rng: &mut Pcg) -> Decision {
    let coordinate = |rng: &mut Pcg| rng.below(2 * CHAOS_REACH as u32) as i32 - CHAOS_REACH;
    match rng.below(6) {
        0 | 1 => Decision::End,
        2 => Decision::Move { die: rng.below(CHAOS_DICE) as usize, to: Hex::new(coordinate(rng), coordinate(rng)) },
        3 => Decision::Attack { die: rng.below(CHAOS_DICE) as usize, target: rng.below(CHAOS_IDS) },
        _ => *rng.choose(&turn.legal).expect("End is always legal"),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn openings() -> impl Iterator<Item = Game> {
        (0..50).map(|s| Game::new(&mut Pcg::seeded(s)))
    }

    #[test]
    fn names_are_unique_lowercase_and_found_by_name() {
        let names: BTreeSet<&str> = POLICIES.iter().map(|p| p.name).collect();
        assert_eq!(names.len(), POLICIES.len());
        for p in POLICIES {
            assert!(p.name.chars().all(|c| c.is_ascii_lowercase()), "{}", p.name);
            assert_eq!(by_name(p.name).map(|q| q.name), Some(p.name));
        }
        assert!(by_name("nosuch").is_none());
    }

    #[test]
    fn turn_exists_only_on_an_explorer_activation() {
        let mut saw_drone_opening = false;
        for mut game in openings() {
            let explorer = matches!(game.phase, Phase::ExplorerActivation { .. });
            saw_drone_opening |= !explorer;
            assert_eq!(Turn::new(&game).is_some(), explorer);
            game.phase = Phase::Victory;
            assert!(Turn::new(&game).is_none());
        }
        assert!(saw_drone_opening, "50 seeds should include a drone opening");
    }

    #[test]
    fn legal_is_sorted_ends_with_end_and_offers_every_die() {
        for game in openings() {
            let Some(turn) = Turn::new(&game) else { continue };
            assert!(turn.legal.is_sorted());
            assert_eq!(turn.legal.last(), Some(&Decision::End));
            let moving: BTreeSet<usize> = turn.legal.iter().filter_map(|d| if let Decision::Move { die, .. } = d { Some(*die) } else { None }).collect();
            let free = (0..turn.dice.len()).any(|die| !game.move_targets_with(die).is_empty());
            assert_eq!(moving.len(), if free { turn.dice.len() } else { 0 }, "any die pays a move");
        }
    }

    #[test]
    fn non_fuzz_policies_only_choose_legal_decisions() {
        for (seed, game) in openings().enumerate() {
            let Some(turn) = Turn::new(&game) else { continue };
            for p in POLICIES.iter().filter(|p| !p.fuzz) {
                let d = (p.decide)(&turn, &mut Pcg::seeded(seed as u64));
                assert!(turn.legal.contains(&d), "{} chose {d} on seed {seed}", p.name);
            }
        }
    }
}
