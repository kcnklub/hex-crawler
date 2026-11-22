//! The explorer's seat. A policy reads an immutable view and returns one decision.

use std::fmt;

use crate::game::UnitId;
use crate::hex::Hex;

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
