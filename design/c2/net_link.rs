//! src/net/link.rs. Framed, nonblocking TCP. No game types in here: bytes in, bytes out.
//! Everything that can be tested without a socket (framing) is a pure struct.

use std::collections::VecDeque;
use std::io;
use std::net::{TcpListener, TcpStream};

/// A frame is `u32 LE length | payload`. Frames over this are a protocol error (a snapshot is
/// ~2 KiB; this leaves a 100x margin and stops a stray HTTP request from allocating gigabytes).
pub(super) const MAX_FRAME: usize = 256 * 1024;
/// A peer that has not read for this many queued bytes is dropped instead of buffered forever.
pub(super) const MAX_BACKLOG: usize = 4 * 1024 * 1024;
pub(super) const HEARTBEAT_EVERY: f32 = 2.0;
pub(super) const PEER_TIMEOUT: f32 = 10.0;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum FrameError {
    TooLarge(usize),
}

/// Reassembles frames from arbitrary chunks. Pure; the reason framing is testable alone.
#[derive(Default)]
pub(super) struct FrameReader {
    buf: Vec<u8>,
}

impl FrameReader {
    /// Appends `chunk` and returns every complete payload now available, in order.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>, FrameError> {
        todo!()
    }
}

pub(super) fn frame(payload: &[u8]) -> Vec<u8> {
    todo!("u32 LE length prefix, then payload")
}

#[derive(Debug)]
pub(super) enum LinkError {
    Closed,
    Protocol(FrameError),
    Backlog,
    Io(io::Error),
}

/// One peer connection. `set_nonblocking(true)` and `set_nodelay(true)` on creation.
pub(super) struct Link {
    stream: TcpStream,
    reader: FrameReader,
    outbox: VecDeque<u8>,   // bytes accepted but not yet written (partial writes keep the rest)
    pub idle: f32,          // seconds since a byte arrived; reset on read
}

impl Link {
    pub fn new(stream: TcpStream) -> io::Result<Link> { todo!() }

    /// Queues one payload. Never blocks; fails with Backlog past MAX_BACKLOG.
    pub fn send(&mut self, payload: &[u8]) -> Result<(), LinkError> { todo!() }

    /// Writes what the socket will take, reads until WouldBlock, returns complete payloads.
    /// Windows' WSAEWOULDBLOCK arrives as ErrorKind::WouldBlock, so no cfg is needed.
    pub fn poll(&mut self, dt: f32) -> Result<Vec<Vec<u8>>, LinkError> { todo!() }
}

pub(super) struct Listener(TcpListener);

impl Listener {
    pub fn bind(port: u16) -> io::Result<Listener> { todo!("0.0.0.0:port, nonblocking; port 0 for tests") }
    pub fn port(&self) -> u16 { todo!() }
    /// Zero or more new connections, never blocks.
    pub fn accept_all(&self) -> Vec<TcpStream> { todo!() }
}

/// Resolves and dials on a helper thread; the frame loop polls the receiver.
pub(super) fn dial(address: &str) -> std::sync::mpsc::Receiver<io::Result<TcpStream>> {
    todo!("append :7777 when no port; to_socket_addrs; connect_timeout(5 s) per address")
}

#[cfg(test)]
mod tests {
    // FrameReader: one byte at a time, two frames in one chunk, oversize length rejected
    // Link over 127.0.0.1:0: send/poll both directions with a pump loop; backlog cap trips on a
    // peer that never reads
}
