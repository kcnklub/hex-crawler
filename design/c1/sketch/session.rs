//! The one owner of the game on this machine. main.rs builds a `Session` from the menu
//! choice and then only calls `tick`, `screen`, `submit`, and `deal`.
//!
//! Two roles, not three. Playing alone is hosting with no listener: same table, same deal,
//! same ownership rule, same code path. Only a joiner differs, and it differs in one way:
//! it never mutates the game (beyond predicting a die click) and never rolls dice.

use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::io;

use crate::game::Game;
use crate::hud::Command;
use crate::net::{self, Closed, Link, ToHost, ToJoiner};
use crate::rng::Rng;
use crate::table::{Control, Deal, Player, PlayerName, Seats, Table};

/// What a window shows this frame. Borrowed from the session; rebuilt every call.
pub enum Screen<'a> {
    /// Joiner only: dialing, or connected but no table received yet. Holds the address.
    Connecting(&'a str),
    Lobby(Lobby<'a>),
    Play(Play<'a>),
}

pub struct Lobby<'a> {
    pub players: &'a [Player],
    pub me: &'a PlayerName,
    /// `You` for the host (Start), `Waiting(host)` for joiners.
    pub control: Control<'a>,
    /// Host only: the "friends join at 192.168.1.20:47474" line.
    pub address: Option<SocketAddr>,
}

pub struct Play<'a> {
    pub game: &'a Game,
    pub seats: &'a Seats,
    pub players: &'a [Player],
    pub me: &'a PlayerName,
    pub control: Control<'a>,
    /// `Deal::number`. A change means a new board.
    pub deal: u32,
}

/// Why `play` returned, for the menu's notice line.
#[derive(Debug)]
pub enum Ended {
    /// Esc. No notice.
    Left,
    /// "Lost connection to Kyle", "Kyle's table refused you: <reason>",
    /// "Could not reach 1.2.3.4:47474: <io error>".
    Dropped(String),
}

pub struct Session {
    me: PlayerName,
    role: Role,
}

enum Role {
    Host(Host),
    Join(Join),
}

struct Host {
    table: Table,
    rng: MacroRng,
    /// `None` when playing alone.
    listener: Option<TcpListener>,
    guests: Vec<Guest>,
    /// The last snapshot line sent. A frame whose encoding equals it sends nothing. This is
    /// how the host knows "something changed" without any mutator having to say so.
    sent: Vec<u8>,
}

struct Guest {
    link: Link,
    /// `None` until their Hello is accepted.
    name: Option<PlayerName>,
    /// Seconds since accept; a guest silent past HELLO_TIMEOUT is dropped.
    age: f32,
}

struct Join {
    address: String,
    connection: Connection,
    /// The host's latest table. `None` until the first snapshot.
    table: Option<Table>,
}

enum Connection {
    Dialing(mpsc::Receiver<io::Result<TcpStream>>),
    Open(Link),
}

/// Today's `MacroRng`, moved here: the session is the only thing that rolls.
struct MacroRng;

impl Rng for MacroRng {
    fn below(&mut self, n: u32) -> u32 {
        macroquad::rand::gen_range(0, n)
    }
}

const HELLO_TIMEOUT: f32 = 5.0;

impl Session {
    /// Play alone: a table of one, dealt immediately, no socket.
    pub fn local(me: PlayerName, seed: u64) -> Session {
        // srand(seed); Host { table: Table::new(me), listener: None, .. }; table.deal_new_game
        todo!()
    }

    /// Opens the lobby and listens on `0.0.0.0:port` (0 picks a free port; tests use it).
    /// Errors when the port is taken.
    pub fn host(me: PlayerName, seed: u64, port: u16) -> io::Result<Session> {
        todo!()
    }

    /// Starts dialing; never blocks. `address` is the raw Join box text. A bad address shows
    /// up as `Ended::Dropped` from a later `tick`.
    pub fn join(me: PlayerName, address: &str) -> Session {
        todo!("net::join_target, then net::dial")
    }

    /// Once per frame, before input.
    /// Host: accept connections, read hellos and commands (each command goes through
    /// `apply_from(sender)`), drop silent or closed guests (`table.leave`), tick the game
    /// (`game.update(dt, rng)`: the enemy delay), then encode the table once and, if it
    /// differs from `sent`, `send_snapshot` it to every named guest; flush all links.
    /// Joiner: finish dialing and send Hello; read messages (`Table` replaces `self.table`
    /// whole, `Refused` ends); flush.
    /// Err only for a joiner: the host is gone, refused us, or sent something unreadable.
    pub fn tick(&mut self, dt: f32) -> Result<(), Ended> {
        todo!()
    }

    pub fn screen(&self) -> Screen<'_> {
        // table = host's table or joiner's latest; None (joiner) -> Connecting(address)
        // deal None -> Lobby { control: table.control_for(me) .. }
        // deal Some -> Play { control: table.control_for(me) .. }
        todo!()
    }

    /// What this window's player did.
    /// Host / alone: `apply_from(me, c)`.
    /// Joiner: send it. A `SelectDie` is also applied to the local copy so the die lights
    /// up this frame and the targets show at once (no rng involved; the next snapshot
    /// overwrites it either way). Everything else waits for the host's snapshot.
    pub fn submit(&mut self, c: Command) {
        todo!()
    }

    /// Lobby Start, or restart after Victory/Defeat. Host / alone: `table.deal_new_game`.
    /// Joiner: nothing (their window never offers it; `Control` is never `You` for them
    /// in those phases).
    pub fn deal(&mut self) {
        todo!()
    }

    /// Host-side screenshot hooks (HEX_CRAWLER_STACK) edit the dealt game. No-op for a
    /// joiner. The snapshot diff broadcasts the edit like any other change.
    pub fn edit_game(&mut self, edit: impl FnOnce(&mut Game)) {
        todo!()
    }
}

impl Host {
    /// The host's re-validation. A command from someone who is not `table.controller()`
    /// is dropped before the game sees it; one from the controller goes to
    /// `Command::apply`, which already ignores anything illegal.
    fn apply_from(&mut self, sender: &PlayerName, c: Command) {
        let allowed = self.table.controller().is_some_and(|p| p.same_player(sender));
        if let (true, Some(game)) = (allowed, self.table.game_mut()) {
            c.apply(game, &mut self.rng);
        }
    }

    /// A Hello: wrong version -> `Refused("Kyle runs 0.2.0+v0.2.0, you run ...")`;
    /// `table.seat(name)` refusal -> `Refused(reason)`; then the link closes after flushing.
    fn greet(&mut self, guest: usize, version: String, name: PlayerName) {
        todo!()
    }
}

// No Drop impl and no Goodbye message: dropping the listener and links closes the sockets,
// and each joiner reads the close as "Lost connection to <host>". Same path as a crash.

#[cfg(test)]
mod tests {
    // In-process, over loopback, no window. A host on port 0 and joiners pumped by hand:
    //   fn pump(host: &mut Session, joiners: &mut [Session]) { for _ in 0..50 { tick all } }
    // - joiner sees Connecting, then a Lobby listing [host, joiner]
    // - host deal(): both see Play with the same deal number; the joiner's table re-encodes
    //   to the host's exact bytes (the snapshot loses nothing)
    // - on the joiner's explorer: joiner submit(SelectDie, Use) changes the host's game
    // - on the host's explorer: the same joiner commands change nothing
    // - joiner submit(SelectDie): its own screen shows the die selected before any pump
    // - joiner dropped mid-game: host's control_for(host) is You on that explorer's turn;
    //   a new joiner with the same name gets it back
    // - same name as a connected player: Ended::Dropped mentioning the reason
    // - version mismatch: Ended::Dropped naming both versions
    // - host dropped: joiner's next ticks return Ended::Dropped
    // - local(): Screen::Play on the first frame, control You on every explorer turn
}
