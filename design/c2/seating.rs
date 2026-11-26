//! Who owns which explorer, and what the local screen may do about it. Pure domain: no sockets,
//! no macroquad, no wire types. Local play uses it too, with one player who owns everyone.
//! The table is DATA (explorer id -> player), not a rule recomputed from ids, so a disconnect
//! is one edit and the table travels in every snapshot unchanged.

use std::collections::BTreeMap;

use crate::game::{Game, Phase, UnitId};

/// The most people in one game: one per explorer, so nobody holds two unless someone leaves.
pub const MAX_PLAYERS: usize = crate::game::EXPLORERS; // EXPLORERS becomes `pub const`

/// Stable for the life of one game. The host is always `PlayerId(0)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PlayerId(pub u8);

impl PlayerId {
    pub const HOST: PlayerId = PlayerId(0);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Player {
    pub id: PlayerId,
    pub name: String,
}

/// Players in join order, and who owns each explorer that started this game.
/// Invariant (checked by `new`, so a decoded snapshot cannot break it): `players` is non-empty,
/// `players[0]` is the host, ids are unique, and every owner in `owner` is in `players`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seating {
    players: Vec<Player>,
    owner: BTreeMap<UnitId, PlayerId>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SeatingError {
    NoHost,
    DuplicatePlayer(PlayerId),
    UnknownOwner(PlayerId),
}

/// What the local machine may do right now. Derived on every machine from the same snapshot,
/// so the HUD cannot disagree with the host about whose turn it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    /// Your explorer is active: dice, End button and board clicks work.
    Yours,
    /// Another player's explorer is active.
    Waiting { player: String },
    /// An enemy is acting.
    Enemies,
    /// Victory or Defeat. Only the host can start the next game.
    Over { can_restart: bool },
}

impl Control {
    pub fn is_yours(&self) -> bool {
        matches!(self, Control::Yours)
    }
}

impl Seating {
    pub fn new(
        players: Vec<Player>,
        owner: BTreeMap<UnitId, PlayerId>,
    ) -> Result<Seating, SeatingError> {
        todo!("check the invariant above")
    }

    /// One player who owns every explorer in `explorers`. Used by `Session::local`.
    pub fn solo(name: &str, explorers: &[UnitId]) -> Seating {
        todo!("deal(vec![host], explorers)")
    }

    /// Deals explorers (in id order, which is deal order) to players in join order, starting over
    /// at the first player when explorers outnumber players: 4 explorers, 3 players ->
    /// [p0, p1, p2, p0]. `players` must be non-empty and at most MAX_PLAYERS.
    pub fn deal(players: Vec<Player>, explorers: &[UnitId]) -> Seating {
        todo!("zip(explorers sorted, players.cycle())")
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn player(&self, id: PlayerId) -> Option<&Player> {
        todo!()
    }

    pub fn owner_of(&self, explorer: UnitId) -> Option<&Player> {
        todo!()
    }

    /// A joiner left mid-game: every explorer they owned goes to the host, and they leave the
    /// player list. Idempotent: dropping someone already gone changes nothing. Dropping the host
    /// is a bug in the caller (the session ends instead) and returns false without changes.
    pub fn drop_player(&mut self, id: PlayerId) -> bool {
        todo!()
    }

    /// THE ownership rule. True when `who` owns the explorer whose activation is current.
    /// The host calls it before applying a command; every client calls it to draw the HUD.
    pub fn may_act(&self, game: &Game, who: PlayerId) -> bool {
        match game.phase {
            Phase::ExplorerActivation { unit, .. } => {
                self.owner.get(&unit).is_some_and(|&p| p == who)
            }
            Phase::EnemyActivation { .. } | Phase::Victory | Phase::Defeat => false,
        }
    }

    pub fn control(&self, game: &Game, me: PlayerId) -> Control {
        todo!("Yours if may_act; Waiting{{owner name}}; Enemies; Over{{can_restart: me == HOST}}")
    }

    /// "Sam" when two or more players are seated, else None (solo play shows no owner names).
    pub fn label_owner(&self, explorer: UnitId) -> Option<&str> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    // deal: 4 explorers x {1,2,3,4} players matches the round-robin table above
    // may_act: false for the wrong player, false in EnemyActivation/Victory/Defeat
    // drop_player: explorers move to host; second call is a no-op; host is refused
    // new: rejects an owner who is not a player
}
