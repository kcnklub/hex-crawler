//! What the relay and the game agree on, as PROTOCOL.md describes: the paths, room codes, size
//! limits, heartbeat timing, the messages on the host's socket and the codes the relay closes
//! sockets with. The table's rules are in `table`, and `local` runs them on this machine.

// One bad message must never end the table for everybody at it.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )
)]

use std::time::Duration;

use serde::{Deserialize, Serialize};

#[cfg(feature = "local")]
#[expect(
    clippy::disallowed_methods,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "runs on a developer's machine, for one developer"
)]
pub mod local;
mod table;

pub use table::{Effect, RoomTaken, Seat, Table};

/// The letters a room code is made of. I and O are left out, because they look like 1 and 0.
pub const CODE_LETTERS: &[u8; 24] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
/// Letters in a room code.
pub const CODE_LEN: usize = 4;
/// The most letters a join path may carry. A longer one is not a relay path.
const MAX_JOIN_CODE_LEN: usize = 8;

/// The largest game line: each message a friend sends, and each line the host sends a friend.
pub const MAX_LINE: usize = 256 * 1024;
/// The largest message the host may send. Wrapping a game line in JSON can double its size.
pub const MAX_HOST_MESSAGE: usize = 1024 * 1024;
/// Room for `{"to":4294967295,"line":""}` around the line.
const MAX_WRAPPER: usize = 64;
// A game line is JSON, where every quote and backslash takes one more byte when wrapped.
const _: () = assert!(MAX_HOST_MESSAGE >= 2 * MAX_LINE + MAX_WRAPPER);

/// What each player sends to keep its socket open.
pub const PING: &str = "ping";
/// The relay's answer to `PING`.
pub const PONG: &str = "pong";
/// How often each player sends `PING`.
pub const PING_EVERY: Duration = Duration::from_secs(2);
/// The relay closes a socket that sends no `PING` for longer than this, and a player who hears
/// nothing for this long treats the connection as lost.
pub const MAX_SILENCE: Duration = Duration::from_secs(10);

/// Whether a socket that last sent `PING` this long ago has timed out.
pub fn is_timed_out(since_ping: Duration) -> bool {
    since_ping > MAX_SILENCE
}

/// The WebSocket path a player opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// `/host`: open a new table.
    Host,
    /// `/join/<code>`: join the table with this code, in capitals.
    Join(String),
}

impl Route {
    /// The route for a request path, or `None` when it is not one of the relay's paths.
    pub fn from_path(path: &str) -> Option<Route> {
        if path == "/host" {
            return Some(Route::Host);
        }
        let code = path.strip_prefix("/join/")?;
        let letters = code.bytes().all(|b| b.is_ascii_alphabetic());
        (letters && (1..=MAX_JOIN_CODE_LEN).contains(&code.len()))
            .then(|| Route::Join(code.to_ascii_uppercase()))
    }
}

/// The room code with one letter for each number in `picks`, counting round the letters again
/// past the last one.
#[expect(clippy::indexing_slicing, reason = "the remainder is always in range")]
pub fn room_code(picks: [u8; CODE_LEN]) -> String {
    picks
        .iter()
        .map(|&pick| CODE_LETTERS[usize::from(pick) % CODE_LETTERS.len()] as char)
        .collect()
}

/// A message the relay sends on the host's socket.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ToHost {
    /// The table is open with this room code. Always the first message.
    Room { room: String },
    /// This friend connected.
    Joined { joined: u32 },
    /// This friend sent this game line.
    From { from: u32, line: String },
    /// This friend's socket closed.
    Left { left: u32 },
}

/// A message the host sends on its socket.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FromHost {
    /// Send this game line to this friend.
    To { to: u32, line: String },
    /// Hang up on this friend. No `Left` follows.
    Close { close: u32 },
}

impl ToHost {
    #[expect(clippy::expect_used, reason = "strings and numbers always encode")]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("relay messages always encode")
    }
}

impl FromHost {
    #[expect(clippy::expect_used, reason = "strings and numbers always encode")]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("relay messages always encode")
    }
}

/// Why the relay closed a socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Close {
    /// The host left. Sent to every friend.
    HostLeft,
    /// The host sent `FromHost::Close`.
    HostClosed,
    /// A join for a table with no host, with the code the friend asked for.
    NoTable(String),
    /// No `PING` for longer than `MAX_SILENCE`.
    TimedOut,
    /// A friend's message over `MAX_LINE`, or the host's over `MAX_HOST_MESSAGE`.
    TooBig,
    /// A binary message.
    TextOnly,
}

impl Close {
    /// The WebSocket close code.
    pub fn code(&self) -> u16 {
        match self {
            Close::HostLeft => 4000,
            Close::HostClosed => 4001,
            Close::NoTable(_) => 4004,
            Close::TimedOut => 4008,
            Close::TooBig => 1009,
            Close::TextOnly => 1003,
        }
    }

    /// The words the player reads.
    pub fn reason(&self) -> String {
        match self {
            Close::HostLeft => "The host left the table.".to_string(),
            Close::HostClosed => "The host closed the connection.".to_string(),
            Close::NoTable(code) => format!("No table has the code {code}."),
            Close::TimedOut => "Timed out.".to_string(),
            Close::TooBig => "Message too big.".to_string(),
            Close::TextOnly => "Text messages only.".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_route_to_hosting_or_joining_with_the_code_in_capitals() {
        assert_eq!(Route::from_path("/host"), Some(Route::Host));
        assert_eq!(
            Route::from_path("/join/kxpm"),
            Some(Route::Join("KXPM".to_string()))
        );
        assert_eq!(
            Route::from_path("/join/abcdefgh"),
            Some(Route::Join("ABCDEFGH".to_string()))
        );
        for path in [
            "/",
            "/join/",
            "/join/abcdefghi",
            "/join/ab1",
            "/join/ab/c",
            "/hosts",
        ] {
            assert_eq!(Route::from_path(path), None, "{path}");
        }
    }

    #[test]
    fn room_codes_use_only_the_code_letters() {
        assert_eq!(room_code([0, 1, 23, 24]), "ABZA");
        let code = room_code([8, 13, 255, 100]);
        assert_eq!(code.len(), CODE_LEN);
        assert!(!code.contains('I') && !code.contains('O'), "{code}");
    }

    #[test]
    fn host_messages_read_and_write_as_the_protocol_shows() {
        let wire = [
            (
                ToHost::Room {
                    room: "KXPM".into(),
                },
                r#"{"room":"KXPM"}"#,
            ),
            (ToHost::Joined { joined: 1 }, r#"{"joined":1}"#),
            (
                ToHost::From {
                    from: 1,
                    line: "hi".into(),
                },
                r#"{"from":1,"line":"hi"}"#,
            ),
            (ToHost::Left { left: 1 }, r#"{"left":1}"#),
        ];
        for (message, json) in wire {
            assert_eq!(message.to_json(), json);
            assert_eq!(serde_json::from_str::<ToHost>(json).unwrap(), message);
        }
        let wire = [
            (
                FromHost::To {
                    to: 1,
                    line: "hi".into(),
                },
                r#"{"to":1,"line":"hi"}"#,
            ),
            (FromHost::Close { close: 1 }, r#"{"close":1}"#),
        ];
        for (message, json) in wire {
            assert_eq!(message.to_json(), json);
            assert_eq!(serde_json::from_str::<FromHost>(json).unwrap(), message);
        }
    }

    #[test]
    fn a_socket_times_out_only_after_more_than_ten_seconds_without_a_ping() {
        assert!(!is_timed_out(Duration::from_secs(10)));
        assert!(is_timed_out(Duration::from_millis(10_001)));
    }
}
