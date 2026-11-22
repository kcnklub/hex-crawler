//! The explorer's seat. A policy reads an immutable view and returns one decision.

use std::cmp::Reverse;
use std::fmt;

use crate::game::{Die, Game, Kind, Phase, Unit, UnitId};
use crate::hex::Hex;
use crate::rng::{Pcg, Rng};

/// One game-meaningful explorer action. Die selection is UI state and does not appear here.
/// `Ord` is the legal list's order: by variant, then die, then target.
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

/// What a policy sees on the explorer's activation. Constructible only in that phase, so `unit`
/// and `dice` need no Option. `legal` is every decision the game will accept, sorted, `End`
/// always last: a policy never needs to touch a hash-ordered collection.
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
        // Dice with equal faces yield equal-effect decisions under different `die`. Both stay,
        // since which die is spent is itself something a policy can get wrong.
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

/// The explorer's brain. `&self` plus `Sync` means one instance serves every thread and no game
/// can leave state behind for the next: a policy's only inputs are the turn and its own rng
/// stream, so its decisions are a pure function of (seed, policy, game history).
/// It cannot mutate the game (shared borrow), cannot see future dice (the game stream is owned by
/// the runner), and cannot skip validation (the runner applies and judges every decision).
pub trait Policy: Sync {
    /// Stable, unique, lowercase: it appears in the report and in replay commands.
    fn name(&self) -> &'static str;

    fn decide(&self, turn: &Turn<'_>, rng: &mut Pcg) -> Decision;

    /// A fuzz policy may return decisions the game rejects. Its rejections are not failures, but
    /// they must leave the game untouched.
    fn fuzz(&self) -> bool {
        false
    }
}

/// The one registry. The CLI's `--policy` names, `Batch::new`, and the report all derive from it.
pub const POLICIES: &[&dyn Policy] = &[&Random, &Greedy, &Idle, &Chaos];

pub fn by_name(name: &str) -> Option<&'static dyn Policy> {
    POLICIES.iter().copied().find(|p| p.name() == name)
}

/// Uniform over the legal list. Finds crashes: it reaches odd positions and odd die choices.
pub struct Random;

impl Policy for Random {
    fn name(&self) -> &'static str {
        "random"
    }

    fn decide(&self, turn: &Turn<'_>, rng: &mut Pcg) -> Decision {
        *rng.choose(&turn.legal).expect("End is always legal")
    }
}

/// A competent baseline for difficulty numbers. Deterministic; ignores its rng.
pub struct Greedy;

impl Policy for Greedy {
    fn name(&self) -> &'static str {
        "greedy"
    }

    fn decide(&self, turn: &Turn<'_>, _: &mut Pcg) -> Decision {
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
        // Moves spend the lowest face, keeping 3+ dice for attacks.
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
}

/// Always ends. Measures the drones alone and exercises their pathing in volume.
pub struct Idle;

impl Policy for Idle {
    fn name(&self) -> &'static str {
        "idle"
    }

    fn decide(&self, _: &Turn<'_>, _: &mut Pcg) -> Decision {
        Decision::End
    }
}

/// Issues arbitrary decisions, many of them illegal, to probe the game's rejection paths:
/// missing dice, off-board hexes, dead or friendly ids. A third of its decisions end the
/// activation, so activations stay short.
pub struct Chaos;

impl Policy for Chaos {
    fn name(&self) -> &'static str {
        "chaos"
    }

    fn decide(&self, turn: &Turn<'_>, rng: &mut Pcg) -> Decision {
        match rng.below(6) {
            0 | 1 => Decision::End,
            2 => Decision::Move {
                die: rng.below(8) as usize,
                to: Hex::new(rng.below(60) as i32 - 30, rng.below(60) as i32 - 30),
            },
            3 => Decision::Attack { die: rng.below(8) as usize, target: rng.below(12) },
            _ => *rng.choose(&turn.legal).expect("End is always legal"),
        }
    }

    fn fuzz(&self) -> bool {
        true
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
        let names: BTreeSet<&str> = POLICIES.iter().map(|p| p.name()).collect();
        assert_eq!(names.len(), POLICIES.len());
        for p in POLICIES {
            assert!(p.name().chars().all(|c| c.is_ascii_lowercase()), "{}", p.name());
            assert_eq!(by_name(p.name()).map(|q| q.name()), Some(p.name()));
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
            for p in POLICIES.iter().filter(|p| !p.fuzz()) {
                let d = p.decide(&turn, &mut Pcg::seeded(seed as u64));
                assert!(turn.legal.contains(&d), "{} chose {d} on seed {seed}", p.name());
            }
        }
    }
}
