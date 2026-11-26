//! Sockets and wire messages. Only `session` uses this module: nothing here appears in the
//! session's public API, so the protocol can change without touching main, render, or hud.
//!
//! Transport: one TCP connection per joiner, std::net only, non-blocking, polled once per
//! frame from the single macroquad thread. No threads share state. The one exception is
//! `dial`, a throwaway thread that hands back a connected stream so a bad address doesn't
//! freeze the menu.
//!
//! Wire format: one JSON value per line (compact serde_json never writes a raw newline).
//! serde, serde_derive and serde_json are already in Cargo.lock through gltf, so this adds
//! no new crates to build. Readable with `nc host 47474` when debugging.
//!
//!   joiner -> host   {"Hello":{"version":"0.2.0+v0.2.0","name":"Alice"}}
//!   joiner -> host   {"Command":{"Use":{"ability":0,"target":{"Hex":{"q":1,"r":-2}}}}}
//!   joiner -> host   {"Command":"EndActivation"}
//!   host -> joiner   {"Table":{"players":[...],"deal":{"number":1,"game":{...},"seats":{...}}}}
//!   host -> joiner   {"Refused":"someone at the table already has that name"}

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, UdpSocket};
use std::sync::mpsc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::hud::Command;
use crate::table::PlayerName;

/// TCP port a host listens on. Friends forward this port, or reach it over Tailscale.
pub const DEFAULT_PORT: u16 = 47474;

/// Host and joiner must run the same build: the snapshot is the game's own types. Release
/// builds set HEX_CRAWLER_BUILD to the tag, so two copies of one release always match.
pub fn version() -> String {
    let build = option_env!("HEX_CRAWLER_BUILD").unwrap_or("dev");
    format!("{}+{build}", env!("CARGO_PKG_VERSION"))
}

/// A joiner whose bytes don't form a line by then is talking nonsense.
const MAX_LINE: usize = 16 << 20;

#[derive(Serialize, Deserialize)]
pub enum ToHost {
    Hello { version: String, name: PlayerName },
    Command(Command),
}

/// Generic so one enum serves both ends: the host sends `ToJoiner<&Table>` without cloning,
/// the joiner reads `ToJoiner<Table>`.
#[derive(Serialize, Deserialize)]
pub enum ToJoiner<T> {
    Table(T),
    Refused(String),
}

/// Why a link is finished, worded for the player.
#[derive(Debug)]
pub struct Closed(pub String);

/// One framed connection. Reads whole lines; writes queue and drain without blocking.
pub struct Link {
    stream: TcpStream,
    inbox: Vec<u8>,
    outbox: VecDeque<Vec<u8>>,
    /// Bytes of `outbox[0]` already written. A partly written line is never dropped.
    written: usize,
}

impl Link {
    /// Sets non-blocking and no-delay (a click should leave now, not after Nagle's 40ms).
    pub fn new(stream: TcpStream) -> io::Result<Link> {
        todo!()
    }

    pub fn peer(&self) -> Option<SocketAddr> {
        self.stream.peer_addr().ok()
    }

    /// Queues `message` behind everything already queued. Commands use this: every one must
    /// arrive, in order.
    pub fn send<M: Serialize>(&mut self, message: &M) {
        self.outbox.push_back(encode(message));
    }

    /// Queues an already encoded snapshot, first dropping any queued snapshot not yet
    /// started. A snapshot replaces the whole table, so only the newest one matters, and a
    /// slow joiner can never build a backlog.
    pub fn send_snapshot(&mut self, line: &[u8]) {
        todo!("truncate outbox to the in-flight line (if written > 0), push line")
    }

    /// Every complete message that has arrived, oldest first. A line that does not parse is
    /// `Closed("... are you both on the same version?")`; a read of 0 bytes is
    /// `Closed("connection closed")`.
    pub fn receive<M: DeserializeOwned>(&mut self) -> Result<Vec<M>, Closed> {
        // TODO: read until WouldBlock into inbox; split on b'\n'; serde_json::from_slice
        // each; inbox.len() > MAX_LINE without a newline is Closed.
        todo!()
    }

    /// Writes as much of the outbox as the socket takes now. WouldBlock is fine.
    pub fn flush(&mut self) -> Result<(), Closed> {
        todo!()
    }
}

/// Compact JSON plus a newline.
pub fn encode<M: Serialize>(message: &M) -> Vec<u8> {
    let mut line = serde_json::to_vec(message).expect("game state always serializes");
    line.push(b'\n');
    line
}

/// Connects on a throwaway thread (DNS and a 5 s connect timeout can't freeze the window).
/// `address` is already `join_target` output.
pub fn dial(address: String) -> mpsc::Receiver<io::Result<TcpStream>> {
    // TODO: thread::spawn(move || tx.send(address.to_socket_addrs()?.find_map(|a|
    //       TcpStream::connect_timeout(&a, 5s).ok()).ok_or(...)))
    todo!()
}

/// What the player typed in the Join box, as `host:port`. Accepts `1.2.3.4`,
/// `1.2.3.4:5000`, `my-pc.tailnet.ts.net`, `[::1]:47474`. Adds `DEFAULT_PORT` when no port
/// is given. `None` for blank input.
pub fn join_target(input: &str) -> Option<String> {
    todo!()
}

/// This machine's address on its default route, for the lobby's "friends join at" line.
/// Connects a UDP socket (sends nothing) and reads its local address. On Tailscale the
/// friend should use the Tailscale IP instead; the lobby says so.
pub fn local_address(port: u16) -> Option<SocketAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    Some(SocketAddr::new(ip, port))
}

#[cfg(test)]
mod tests {
    // Over real loopback sockets (TcpListener::bind("127.0.0.1:0")), no window needed:
    // - a message split across two writes arrives once, whole
    // - three messages in one write arrive as three, in order
    // - send_snapshot twice before flush: the reader sees only the second
    // - send_snapshot while a line is half written: the half line still completes
    // - peer drops: receive returns Closed
    // - garbage line: Closed with the same-version hint
    // - join_target: blank -> None, "1.2.3.4" -> "1.2.3.4:47474", "h:5" -> "h:5"
}
