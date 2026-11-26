//! src/net/mod.rs. The ONLY public surface of `net`. `wire`, `link`, `host`, `client` are
//! private modules; nothing outside can name a message, a frame or a socket, so an import of
//! internals fails the build.

mod client;
mod host;
mod link;
mod wire;

use crate::command::{Command, Stamp};
use crate::game::Game;
use crate::rng::Rng;
use crate::seating::{Control, Player, PlayerId, Seating};

pub const DEFAULT_PORT: u16 = 7777;

/// One game as everyone sees it. The host owns the real one and replaces each joiner's copy
/// wholesale; there is no delta, so a joiner can never drift and a late snapshot just replaces
/// an older one.
pub(crate) struct Match {
    /// Increments on every new game (Start, restart). Lets the UI reset the camera and lets
    /// the host drop commands aimed at the previous game.
    pub number: u32,
    pub game: Game,
    pub seating: Seating,
}

/// One screen's worth of what main.rs needs. No sockets, no messages.
pub struct Session {
    inner: Inner,
}

enum Inner {
    /// Local play and hosting are the same state machine; local has no listener and one player.
    Host(host::Host),
    Client(client::Client),
    Ended(String),
}

pub enum Stage<'a> {
    /// Joiner only: resolving and dialing the address, on a background thread.
    Connecting { address: &'a str },
    Lobby(Lobby<'a>),
    Playing,
    /// Terminal. The reason is plain text for the menu's notice line: "Host left the game.",
    /// "The host is running version 0.2.0; you have 0.1.0.", "Game is full (4 players)."
    Ended(&'a str),
}

pub struct Lobby<'a> {
    pub players: &'a [Player],
    pub you: PlayerId,
    pub is_host: bool,
    /// Host only: "192.168.1.20:7777", the address to tell friends (see `lan_address`).
    pub share_address: Option<&'a str>,
}

#[derive(Debug)]
pub enum HostError {
    /// "Port 7777 is already in use. Is another copy hosting?"
    PortInUse(u16),
    Io(std::io::Error),
}

impl Session {
    /// Starts a one-player game immediately. No sockets.
    pub fn local(name: &str, rng: &mut impl Rng) -> Session {
        todo!("Host::new(listener: None) then start(rng)")
    }

    /// Binds 0.0.0.0:`port` and waits in the lobby. Nonblocking accept; no thread.
    pub fn host(name: &str, port: u16) -> Result<Session, HostError> {
        todo!()
    }

    /// Returns at once in `Stage::Connecting`. `address` is "ip", "ip:port" or "name[:port]";
    /// resolve + connect_timeout(5s) run on one short-lived thread, result via mpsc.
    pub fn join(name: &str, address: &str) -> Session {
        todo!()
    }

    /// Host only, Lobby only; no-op otherwise. Deals the explorers by join order and begins.
    pub fn start(&mut self, rng: &mut impl Rng) {
        todo!()
    }

    /// Host only, after Victory or Defeat; no-op otherwise. New map, same players, same seating
    /// rule applied to whoever is still connected. Joiners see a new `game_number`.
    pub fn restart(&mut self, rng: &mut impl Rng) {
        todo!()
    }

    /// Advances time. Host/local: reads sockets, applies queued joiner commands, ticks
    /// `Game::update`, sends a snapshot if the bytes changed. Client: reads sockets and swaps in
    /// the newest snapshot. Never blocks. Safe to call before `start` and after `Ended`.
    pub fn pump(&mut self, dt: f32, rng: &mut impl Rng) {
        todo!()
    }

    pub fn stage(&self) -> Stage<'_> {
        todo!()
    }

    /// Panics outside `Stage::Playing`; main only calls it in that arm.
    pub fn game(&self) -> &Game {
        todo!()
    }

    pub fn game_number(&self) -> u32 {
        todo!()
    }

    /// Computed from the current snapshot and this machine's PlayerId: same function on host
    /// and clients (`Seating::control`).
    pub fn control(&self) -> Control {
        todo!()
    }

    /// Host/local: validate (ownership + stamp) and apply now. Client: stamp against the local
    /// copy and send; nothing changes until the host's snapshot arrives. The client does not
    /// predict (see rationale); the host replies to every command with a fresh snapshot even
    /// when the command was rejected, so a client never sits on a stale local guess.
    pub fn submit(&mut self, command: Command) {
        todo!()
    }

    /// Only a one-player local game hands out a mutable Game. Used by the HEX_CRAWLER_STACK
    /// screenshot hook; None when hosting or joining.
    pub fn solo_game_mut(&mut self) -> Option<&mut Game> {
        todo!()
    }
}

/// Primary LAN address with the port, for the host's lobby screen. Opens a UDP socket,
/// "connects" it to a public address (no packet is sent) and reads the local address it chose.
pub fn lan_address(port: u16) -> Option<String> {
    todo!()
}

// ------------------------------------------------------------------ host.rs (private) -------

pub(super) struct Host {
    listener: Option<link::Listener>,       // None = local play
    peers: Vec<Peer>,                       // joiners, in join order
    me: Player,                             // PlayerId::HOST
    next_id: u8,
    stage: HostStage,
    clock: f32,                             // sum of dt; drives heartbeats and timeouts
}

struct Peer {
    player: Player,
    link: link::Link,
    /// Bytes of the last snapshot we sent this peer. Re-sent only when the encoding differs, or
    /// after any command from this peer.
    last_sent: Vec<u8>,
}

enum HostStage {
    Lobby,
    Playing(Match),
}

impl Host {
    /// Per frame, in this order (so one frame is one consistent step):
    ///  1. accept new connections -> Hello handshake -> Welcome | Refused
    ///  2. read every peer: Command -> queue; EOF/err/timeout -> disconnect rules below
    ///  3. apply queued commands in arrival order through `admit`
    ///  4. Game::update(dt, rng)  (enemy turns)
    ///  5. encode_match; send to each peer whose last_sent differs, or who sent a command
    ///  6. heartbeat peers we have been silent to for HEARTBEAT_EVERY
    fn pump(&mut self, dt: f32, rng: &mut impl Rng) { todo!() }

    /// The single enforcement point for "host re-validates". Local submit uses it too.
    /// Ignored (returns false, game untouched) unless
    ///   seating.may_act(&game, from) && Some(stamp) == Stamp::of(&game, number).
    fn admit(&mut self, from: PlayerId, stamp: Stamp, command: Command, rng: &mut impl Rng) -> bool {
        todo!()
    }

    /// Disconnect rules (pure state edits, no I/O decisions):
    ///  - Lobby: the player is removed from the list; the rest keep their order.
    ///  - Playing: Seating::drop_player -> their explorers go to the host. If the dropped player
    ///    owned the active explorer, the game simply waits for the host (no skipped turn).
    ///  - Connecting after Start is refused: "Game already started".
    fn on_disconnect(&mut self, id: PlayerId) { todo!() }
}

// ---------------------------------------------------------------- client.rs (private) -------

pub(super) struct Client {
    state: ClientState,
    clock: f32,
}

enum ClientState {
    Connecting { address: String, attempt: std::sync::mpsc::Receiver<std::io::Result<std::net::TcpStream>> },
    Handshaking { link: link::Link },
    InLobby { link: link::Link, you: PlayerId, players: Vec<Player> },
    Playing { link: link::Link, you: PlayerId, current: Match },
    Ended(String),
}

impl Client {
    /// Per frame: poll link; Welcome -> InLobby; Lobby -> replace list; State -> decode, and if
    /// it fails to decode, End("The host sent data this version cannot read.") rather than
    /// rendering a half game; keep only the NEWEST State in a frame (older ones are skipped);
    /// Closing(reason) | EOF | 10 s of silence -> Ended("Host left the game.").
    fn pump(&mut self, dt: f32) { todo!() }
}
