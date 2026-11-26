//! src/net/wire.rs. The whole wire format. Hand-rolled, little-endian, no serde: the types that
//! matter (`Board` with an asserting constructor, `Kind` holding `&'static Character`, `Edge`
//! whose constructor panics on non-neighbours) cannot derive Deserialize safely anyway, so every
//! decode here is "parse, then construct", returning Err instead of panicking on hostile or
//! mismatched bytes.
//!
//! Layout is stated once, in `encode_*`/`decode_*` pairs placed next to each other, and
//! pinned by a golden-bytes test. Change the layout -> the test fails -> bump WIRE_VERSION.

use crate::command::{Command, Stamp};
use crate::seating::{Player, PlayerId};
use super::Match;

/// Bumped by hand with every layout change. The golden test fails if the layout moves without
/// it. Handshake refuses a peer whose version differs and names both crate versions.
pub(super) const WIRE_VERSION: u16 = 1;
/// Newest log lines a snapshot carries. The panel shows ~20; the host keeps the full log.
pub(super) const LOG_TAIL: usize = 40;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum WireError {
    Truncated,
    Trailing(usize),
    BadTag { what: &'static str, tag: u8 },
    UnknownKind(String),
    TooLong { what: &'static str, len: usize },
    /// Decoded fine but violates a Game invariant (cover on a blocked hex, active unit missing,
    /// round index past the order, two units with one id). Checked before Game is built.
    Inconsistent(&'static str),
}

pub(super) struct Writer(Vec<u8>);
pub(super) struct Reader<'a> { bytes: &'a [u8], at: usize }

impl Writer {
    pub fn new() -> Writer { todo!() }
    pub fn u8(&mut self, v: u8) { todo!() }
    pub fn u16(&mut self, v: u16) { todo!() }
    pub fn u32(&mut self, v: u32) { todo!() }
    pub fn i32(&mut self, v: i32) { todo!() }
    pub fn str(&mut self, v: &str) { todo!("u16 length + utf8") }
    pub fn finish(self) -> Vec<u8> { self.0 }
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> { todo!() }
    pub fn u8(&mut self) -> Result<u8, WireError> { todo!() }
    pub fn u16(&mut self) -> Result<u16, WireError> { todo!() }
    pub fn u32(&mut self) -> Result<u32, WireError> { todo!() }
    pub fn i32(&mut self) -> Result<i32, WireError> { todo!() }
    pub fn str(&mut self, max: usize) -> Result<String, WireError> { todo!() }
    pub fn done(self) -> Result<(), WireError> { todo!("Trailing if bytes remain") }
}

/// Everything that crosses the socket. Private to `net`; Session never exposes it.
#[derive(Debug, PartialEq)]
pub(super) enum Message {
    // joiner -> host
    Hello { wire: u16, crate_version: String, name: String },
    Act { stamp: Stamp, command: Command },
    // host -> joiner
    Welcome { you: PlayerId },
    Refused(Refusal),
    Lobby { players: Vec<Player> },
    /// The complete current game. `bytes` is `encode_match`'s output, embedded as-is so the host
    /// compares and re-sends without re-encoding per peer.
    State(Vec<u8>),
    Closing(String),
    // both ways
    Heartbeat,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    WrongVersion { host_version: String },
    Full,
    AlreadyStarted,
}

pub(super) fn encode(message: &Message) -> Vec<u8> { todo!() }
pub(super) fn decode(payload: &[u8]) -> Result<Message, WireError> { todo!() }

/// Board (cells + cover edges), units, round, phase, seating, log tail, game number.
/// Always the whole game, board included (~1.5 KiB): no "board once" state to desync, and the
/// floor/wall caches already rebuild only when cells change by value.
/// Enemy `timer` is not sent (a client never ticks); decode sets it to ENEMY_DELAY.
/// Kind travels as `stats(kind).label` ("JD", "D"); decode via `Kind::from_label`.
pub(super) fn encode_match(m: &Match) -> Vec<u8> { todo!() }
pub(super) fn decode_match(bytes: &[u8]) -> Result<Match, WireError> { todo!() }

#[cfg(test)]
mod tests {
    // round trip: 200 seeds of Game::new(Lcg(seed)), plus after random Commands; decode(encode)
    //   re-encodes to identical bytes
    // golden: one fixed-seed Match encodes to a checked-in byte string (forces WIRE_VERSION bump)
    // hostile: every truncation of a good snapshot -> Err, never a panic; flipping each byte ->
    //   Err or a valid Match, never a panic (this is why Board::new's assert is pre-checked)
    // inconsistent: cover edge on a Blocked hex; phase unit not in units; order index > len
    // Message: every variant round-trips; unknown tag -> BadTag
}
