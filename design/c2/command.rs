//! What a player can ask the game to do. Moved out of hud.rs so `net` does not depend on the
//! HUD. Callers of hud::Command migrate to command::Command in the same commit (no re-export).

use crate::ability::AbilityUse;
use crate::game::{Game, UnitId};
use crate::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    SelectDie(usize),
    EndActivation,
    Use(AbilityUse),
}

impl Command {
    /// Unchanged from today: invalid commands are ignored.
    pub fn apply(self, game: &mut Game, rng: &mut impl Rng) {
        todo!("body moves verbatim from hud.rs")
    }
}

/// Names the activation a command was issued for. A command whose stamp is not the current one
/// is dropped by the host. Without it, a double press of Space (or a click that lands while the
/// snapshot that ended the turn is still in flight) ends the NEXT activation too, and with two
/// explorers owned by one player that next activation is also theirs, so ownership alone would
/// not stop it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// Game::number of the session's current game (restart makes old commands stale).
    pub game_number: u32,
    pub round: u32,
    pub turn_index: u32,
    pub unit: UnitId,
}

impl Stamp {
    /// None when no explorer is active (nothing to stamp a command against).
    pub fn of(game: &Game, game_number: u32) -> Option<Stamp> {
        todo!("round.number, round.index, active_unit")
    }
}
