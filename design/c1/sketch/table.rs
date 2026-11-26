//! Who sits at the table, which explorers each player owns, and who may act right now.
//! Pure: no sockets, no drawing, no clock. The host owns the one live `Table`; every joiner
//! holds the host's latest copy of it, swapped in whole.
//!
//! The single ownership rule is `Table::controller`. The client gate (`control_for(me)`) and
//! the host's re-validation (`controller() == Some(sender)`) both read it, so they cannot
//! disagree.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::game::{Game, Phase, Side, UnitId, stats};
use crate::rng::Rng;

pub const MAX_NAME_LEN: usize = 16;

/// A player's display name and identity at the table. Trimmed, 1 to `MAX_NAME_LEN` chars,
/// no control characters. Two names are the same player when they match ignoring case,
/// which is what lets a dropped friend rejoin and get their explorers back.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PlayerName(String);

impl PlayerName {
    pub fn parse(s: &str) -> Option<PlayerName> {
        todo!("trim; reject empty, > MAX_NAME_LEN chars, or any char::is_control")
    }

    /// `USER` (Linux) or `USERNAME` (Windows), cut to `MAX_NAME_LEN`, else "Player".
    pub fn from_env() -> PlayerName {
        todo!()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn same_player(&self, other: &PlayerName) -> bool {
        self.0.eq_ignore_ascii_case(&other.0) // TODO: to_lowercase for non-ASCII names
    }
}

impl TryFrom<String> for PlayerName {
    type Error = &'static str;
    fn try_from(s: String) -> Result<PlayerName, &'static str> {
        PlayerName::parse(&s).ok_or("not a player name")
    }
}

impl From<PlayerName> for String {
    fn from(n: PlayerName) -> String {
        n.0
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub name: PlayerName,
    /// False once their connection drops mid-game. Their explorers fall to the host until
    /// they rejoin under the same name. Never false in the lobby: leaving the lobby removes
    /// the player.
    pub connected: bool,
}

/// Explorer unit id to the player who plays it. Filled once per deal; dead explorers keep
/// their entry (harmless, never active again).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Seats(BTreeMap<UnitId, PlayerName>);

impl Seats {
    pub fn owner(&self, unit: UnitId) -> Option<&PlayerName> {
        self.0.get(&unit)
    }

    /// The explorers `player` plays, by id. For the lobby/HUD "you play JD 1 and EL 3".
    pub fn of<'a>(&'a self, player: &'a PlayerName) -> impl Iterator<Item = UnitId> + 'a {
        self.0
            .iter()
            .filter(move |(_, p)| p.same_player(player))
            .map(|(&u, _)| u)
    }
}

/// One game in progress and who plays what in it.
#[derive(Serialize, Deserialize)]
pub struct Deal {
    /// Counts deals at this table from 1. A change tells every window "new board": main.rs
    /// re-frames the camera on it.
    pub number: u32,
    pub game: Game,
    pub seats: Seats,
}

/// The whole shared state of a hosted table. This is the snapshot: the host serializes it
/// and joiners replace theirs with it. Nothing else crosses the wire host to joiner.
#[derive(Serialize, Deserialize)]
pub struct Table {
    /// Join order. `players[0]` is the host and is always connected.
    players: Vec<Player>,
    /// `None` is the lobby.
    deal: Option<Deal>,
}

/// What this window's player may do this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control<'a> {
    /// Your explorer's activation, or your table to start / restart.
    You,
    /// Someone else's turn to act. The HUD says "Waiting for <name>".
    Waiting(&'a PlayerName),
    /// Enemies are acting; nobody clicks.
    Nobody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A connected player already uses this name (ignoring case).
    NameTaken,
}

impl Refusal {
    pub fn reason(&self) -> &'static str {
        match self {
            Refusal::NameTaken => "someone at the table already has that name",
        }
    }
}

impl Table {
    pub fn new(host: PlayerName) -> Table {
        Table {
            players: vec![Player { name: host, connected: true }],
            deal: None,
        }
    }

    pub fn host(&self) -> &PlayerName {
        &self.players[0].name
    }

    pub fn players(&self) -> &[Player] {
        &self.players
    }

    pub fn deal(&self) -> Option<&Deal> {
        self.deal.as_ref()
    }

    /// Host only (enforced by `session`: joiners never hold a `&mut Table` they act on,
    /// except die-selection prediction through `game_mut`).
    pub fn game_mut(&mut self) -> Option<&mut Game> {
        self.deal.as_mut().map(|d| &mut d.game)
    }

    /// A player arrives (a new joiner's hello). Idempotent:
    /// - name of a disconnected player: marks them connected again; they get their seats back
    /// - name of a connected player: `NameTaken`
    /// - new name: appended in join order. Mid-game they hold no seats and watch until the
    ///   next deal.
    pub fn seat(&mut self, name: PlayerName) -> Result<(), Refusal> {
        todo!()
    }

    /// A player's connection closed. In the lobby they are removed; mid-game they are marked
    /// disconnected so they can rejoin. Calling it twice is harmless. Never called for the
    /// host (the host leaving ends the table).
    pub fn leave(&mut self, name: &PlayerName) {
        todo!()
    }

    /// Lobby Start and post-game restart are the same operation. Drops disconnected players,
    /// builds `Game::new(rng)`, and deals its explorers in ascending id order to the
    /// connected players in join order, round-robin. 1 player: all four. 3 players: host
    /// gets two. More players than explorers: the late ones watch.
    pub fn deal_new_game(&mut self, rng: &mut impl Rng) {
        // let game = Game::new(rng);
        // let explorers = sorted ids of units with stats(kind).side() == Side::Explorers;
        // let seats = explorers.zip(players.iter().map(|p| p.name.clone()).cycle());
        // self.deal = Some(Deal { number: prev + 1, game, seats });
        todo!()
    }

    /// The one rule for who may act now.
    /// - lobby, Victory, Defeat: the host (Start / R)
    /// - explorer activation: that explorer's owner if connected, else the host
    /// - enemy activation: nobody
    pub fn controller(&self) -> Option<&PlayerName> {
        let Some(deal) = &self.deal else {
            return Some(self.host());
        };
        match &deal.game.phase {
            Phase::Victory | Phase::Defeat => Some(self.host()),
            Phase::EnemyActivation { .. } => None,
            Phase::ExplorerActivation { unit, .. } => {
                let owner = deal.seats.owner(*unit);
                let present = owner.filter(|o| self.is_connected(o));
                Some(present.unwrap_or(self.host()))
            }
        }
    }

    pub fn control_for(&self, me: &PlayerName) -> Control<'_> {
        match self.controller() {
            Some(p) if p.same_player(me) => Control::You,
            Some(p) => Control::Waiting(p),
            None => Control::Nobody,
        }
    }

    fn is_connected(&self, name: &PlayerName) -> bool {
        self.players
            .iter()
            .any(|p| p.connected && p.name.same_player(name))
    }
}

#[cfg(test)]
mod tests {
    // Behavior the caller sees, through Table's public methods only:
    // - deal with 1..=5 connected players: seat owners round-robin in join order, host first
    // - controller per phase: lobby -> host, enemy -> None, over -> host, explorer -> owner
    // - owner leaves mid-game -> controller is the host; same name seats again -> owner back
    // - seat with a connected player's name (any case) -> NameTaken, table unchanged
    // - leave in lobby removes; leave twice is a no-op
    // - deal_new_game drops disconnected players and bumps `number`
    // - control_for(me): You / Waiting(owner) / Nobody
}
