//! Non-blocking TCP carrying text lines, polled once per frame from the macroquad loop.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 47474;

const MAX_LINE: usize = 256 * 1024;
const MAX_BACKLOG: usize = 4 * 1024 * 1024;
const HEARTBEAT_EVERY: Duration = Duration::from_secs(2);
const PEER_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Listener(TcpListener);

impl Listener {
    /// Listens on every interface. Port 0 picks a free port.
    pub fn bind(port: u16) -> io::Result<Listener> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
        listener.set_nonblocking(true)?;
        Ok(Listener(listener))
    }

    pub fn port(&self) -> u16 {
        self.0
            .local_addr()
            .map(|address| address.port())
            .unwrap_or(0)
    }

    /// Every connection waiting right now. Never blocks.
    pub fn accept(&mut self) -> Vec<Link> {
        let mut links = Vec::new();
        loop {
            match self.0.accept() {
                Ok((stream, _)) => {
                    if let Ok(link) = Link::new(stream) {
                        links.push(link);
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return links,
            }
        }
    }
}

/// A connection attempt running on its own thread, because name lookup and connecting can
/// each take seconds.
pub struct Dial(Option<mpsc::Receiver<io::Result<TcpStream>>>);

impl Dial {
    /// Accepts `ip`, `ip:port`, `host`, `host:port` and `[ipv6]:port`. No port means
    /// `DEFAULT_PORT`.
    pub fn start(address: &str) -> Dial {
        let (host, port) = split_address(address);
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let _ = sender.send(connect(&host, port));
        });
        Dial(Some(receiver))
    }

    /// The outcome once it is known, then `None` forever after.
    pub fn poll(&mut self) -> Option<io::Result<Link>> {
        let outcome = match self.0.as_ref()?.try_recv() {
            Ok(stream) => stream.and_then(Link::new),
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(io::Error::other("dial thread stopped")),
        };
        self.0 = None;
        Some(outcome)
    }
}

fn split_address(address: &str) -> (String, u16) {
    let address = address.trim();
    if let Ok(socket) = address.parse::<SocketAddr>() {
        return (socket.ip().to_string(), socket.port());
    }
    if address.parse::<IpAddr>().is_ok() {
        return (address.to_string(), DEFAULT_PORT);
    }
    match address.rsplit_once(':') {
        Some((host, port)) => match port.parse() {
            Ok(port) => (host.to_string(), port),
            Err(_) => (address.to_string(), DEFAULT_PORT),
        },
        None => (address.to_string(), DEFAULT_PORT),
    }
}

fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    if host.is_empty() {
        return Err(io::Error::new(ErrorKind::InvalidInput, "no address given"));
    }
    let mut last_error = io::Error::new(ErrorKind::NotFound, format!("{host} has no address"));
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, DIAL_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// This machine's address on its default route, for the lobby's "friends join at" line.
/// Connecting a UDP socket sends nothing; it only picks the outgoing interface.
pub fn lan_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(8, 8, 8, 8), 80)).ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_unspecified()).then_some(ip)
}

struct Queued {
    bytes: Vec<u8>,
    latest: bool,
}

/// One peer. Lines go out in the order queued; complete lines come back from `poll`.
pub struct Link {
    stream: TcpStream,
    inbox: Vec<u8>,
    outbox: VecDeque<Queued>,
    /// Bytes of the front of `outbox` already written. A started line is always finished.
    written: usize,
    backlog: usize,
    last_heard: Instant,
    last_sent: Instant,
    closed: bool,
}

impl Link {
    fn new(stream: TcpStream) -> io::Result<Link> {
        stream.set_nonblocking(true)?;
        // A click should leave now, not after Nagle's delay.
        stream.set_nodelay(true)?;
        let now = Instant::now();
        Ok(Link {
            stream,
            inbox: Vec::new(),
            outbox: VecDeque::new(),
            written: 0,
            backlog: 0,
            last_heard: now,
            last_sent: now,
            closed: false,
        })
    }

    pub fn is_closed(&self) -> bool {
        self.closed
    }

    /// Queues `line` behind everything already queued. `line` must not contain a newline.
    pub fn send_line(&mut self, line: &str) {
        self.queue(line, false);
    }

    /// Queues `line`, dropping any earlier `send_latest` line that has not started going out,
    /// so a slow peer gets the newest snapshot instead of a growing backlog.
    pub fn send_latest(&mut self, line: &str) {
        let in_flight = usize::from(self.written > 0);
        let mut index = 0;
        self.outbox.retain(|queued| {
            let keep = index < in_flight || !queued.latest;
            index += 1;
            keep
        });
        self.backlog = self
            .outbox
            .iter()
            .map(|queued| queued.bytes.len())
            .sum::<usize>()
            - self.written;
        self.queue(line, true);
    }

    fn queue(&mut self, line: &str, latest: bool) {
        if self.closed {
            return;
        }
        let mut bytes = Vec::with_capacity(line.len() + 1);
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        self.backlog += bytes.len();
        self.outbox.push_back(Queued { bytes, latest });
        if self.backlog > MAX_BACKLOG {
            self.close();
        }
    }

    /// Writes what the socket takes and returns every complete line received since the last
    /// poll, oldest first.
    pub fn poll(&mut self) -> Vec<String> {
        self.poll_at(Instant::now())
    }

    fn poll_at(&mut self, now: Instant) -> Vec<String> {
        if self.closed {
            return Vec::new();
        }
        if self.outbox.is_empty() && now.duration_since(self.last_sent) >= HEARTBEAT_EVERY {
            self.queue("", false);
        }
        self.write(now);
        let lines = self.read(now);
        if now.duration_since(self.last_heard) >= PEER_TIMEOUT {
            self.close();
        }
        lines
    }

    fn write(&mut self, now: Instant) {
        while let Some(front) = self.outbox.front() {
            match self.stream.write(&front.bytes[self.written..]) {
                Ok(0) => return self.close(),
                Ok(count) => {
                    self.written += count;
                    self.backlog -= count;
                    self.last_sent = now;
                    if self.written == front.bytes.len() {
                        self.outbox.pop_front();
                        self.written = 0;
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => return,
                Err(_) => return self.close(),
            }
        }
    }

    fn read(&mut self, now: Instant) -> Vec<String> {
        let mut lines = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        while !self.closed {
            match self.stream.read(&mut chunk) {
                Ok(0) => self.close(),
                Ok(count) => {
                    self.last_heard = now;
                    self.inbox.extend_from_slice(&chunk[..count]);
                    self.take_lines(&mut lines);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(_) => self.close(),
            }
        }
        lines
    }

    fn take_lines(&mut self, lines: &mut Vec<String>) {
        let mut start = 0;
        while let Some(length) = self.inbox[start..].iter().position(|&byte| byte == b'\n') {
            let bytes = &self.inbox[start..start + length];
            start += length + 1;
            if length > MAX_LINE {
                return self.close();
            }
            match std::str::from_utf8(bytes) {
                Ok("") => {}
                Ok(line) => lines.push(line.to_string()),
                Err(_) => return self.close(),
            }
        }
        self.inbox.drain(..start);
        if self.inbox.len() > MAX_LINE {
            self.close();
        }
    }

    fn close(&mut self) {
        self.closed = true;
        self.outbox.clear();
        self.inbox.clear();
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> (Link, Link) {
        let mut listener = Listener::bind(0).unwrap();
        let client =
            Link::new(TcpStream::connect(("127.0.0.1", listener.port())).unwrap()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(server) = listener.accept().pop() {
                return (client, server);
            }
            assert!(
                Instant::now() < deadline,
                "listener accepted the connection"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// A link whose peer is a plain blocking stream the test writes raw bytes to.
    fn raw_pair() -> (TcpStream, Link) {
        let mut listener = Listener::bind(0).unwrap();
        let raw = TcpStream::connect(("127.0.0.1", listener.port())).unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(link) = listener.accept().pop() {
                return (raw, link);
            }
            assert!(
                Instant::now() < deadline,
                "listener accepted the connection"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// Polls both links until `reader` has `count` lines, or it closes, or 2 s pass.
    fn receive(writer: &mut Link, reader: &mut Link, count: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while lines.len() < count && !reader.is_closed() && Instant::now() < deadline {
            writer.poll();
            lines.extend(reader.poll());
            thread::sleep(Duration::from_millis(1));
        }
        lines
    }

    fn poll_until_closed(link: &mut Link) -> Vec<String> {
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !link.is_closed() && Instant::now() < deadline {
            lines.extend(link.poll());
            thread::sleep(Duration::from_millis(1));
        }
        lines
    }

    #[test]
    fn lines_travel_both_ways_in_order() {
        let (mut a, mut b) = pair();
        a.send_line("one");
        a.send_line("two");
        assert_eq!(receive(&mut a, &mut b, 2), ["one", "two"]);
        b.send_line("back");
        assert_eq!(receive(&mut b, &mut a, 1), ["back"]);
    }

    #[test]
    fn a_line_split_across_writes_arrives_once_whole() {
        let (mut raw, mut link) = raw_pair();
        raw.write_all(b"hel").unwrap();
        thread::sleep(Duration::from_millis(20));
        assert!(link.poll().is_empty());
        raw.write_all(b"lo\n").unwrap();
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while lines.is_empty() && Instant::now() < deadline {
            lines.extend(link.poll());
        }
        assert_eq!(lines, ["hello"]);
    }

    #[test]
    fn many_lines_in_one_write_arrive_separately() {
        let (mut raw, mut link) = raw_pair();
        raw.write_all(b"a\nb\nc\n").unwrap();
        let mut lines = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(2);
        while lines.len() < 3 && Instant::now() < deadline {
            lines.extend(link.poll());
        }
        assert_eq!(lines, ["a", "b", "c"]);
    }

    #[test]
    fn a_large_legal_line_arrives_whole() {
        let (mut a, mut b) = pair();
        let big = "x".repeat(200 * 1024);
        a.send_line(&big);
        assert_eq!(receive(&mut a, &mut b, 1), [big]);
        assert!(!b.is_closed());
    }

    #[test]
    fn send_latest_replaces_an_unsent_latest_line_but_keeps_ordinary_lines() {
        let (mut a, mut b) = pair();
        a.send_latest("snapshot 1");
        a.send_line("command");
        a.send_latest("snapshot 2");
        a.send_latest("snapshot 3");
        assert_eq!(receive(&mut a, &mut b, 2), ["command", "snapshot 3"]);
        thread::sleep(Duration::from_millis(20));
        assert!(b.poll().is_empty());
    }

    #[test]
    fn send_latest_never_builds_a_backlog_for_a_peer_that_never_reads() {
        let (mut a, _silent) = pair();
        let snapshot = "s".repeat(100 * 1024);
        for _ in 0..200 {
            a.send_latest(&snapshot);
            a.poll();
        }
        assert!(!a.is_closed());
    }

    #[test]
    fn ordinary_lines_past_the_backlog_cap_close_the_link() {
        let (mut a, _silent) = pair();
        let line = "c".repeat(100 * 1024);
        for _ in 0..200 {
            a.send_line(&line);
            a.poll();
        }
        assert!(a.is_closed());
    }

    #[test]
    fn peer_closing_is_detected() {
        let (a, mut b) = pair();
        drop(a);
        poll_until_closed(&mut b);
        assert!(b.is_closed());
    }

    #[test]
    fn lines_sent_just_before_close_still_arrive() {
        let (mut raw, mut link) = raw_pair();
        raw.write_all(b"goodbye\n").unwrap();
        drop(raw);
        assert_eq!(poll_until_closed(&mut link), ["goodbye"]);
        assert!(link.is_closed());
    }

    #[test]
    fn a_silent_peer_times_out() {
        let (_raw, mut link) = raw_pair();
        let start = Instant::now();
        link.poll_at(start + Duration::from_secs(9));
        assert!(!link.is_closed());
        link.poll_at(start + Duration::from_secs(11));
        assert!(link.is_closed());
    }

    #[test]
    fn heartbeats_keep_a_quiet_link_alive_and_are_not_returned() {
        let (mut a, mut b) = pair();
        let start = Instant::now();
        for second in 1..=30 {
            let now = start + Duration::from_secs(second);
            for _ in 0..5 {
                assert!(a.poll_at(now).is_empty());
                assert!(b.poll_at(now).is_empty());
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(!a.is_closed());
        assert!(!b.is_closed());
    }

    #[test]
    fn a_line_over_the_cap_closes_the_link() {
        let (mut raw, mut link) = raw_pair();
        let writer = thread::spawn(move || {
            let _ = raw.write_all(&vec![b'x'; MAX_LINE + 1024]);
            raw
        });
        let lines = poll_until_closed(&mut link);
        assert!(lines.is_empty());
        assert!(link.is_closed());
        drop(writer.join());
    }

    #[test]
    fn non_utf8_bytes_close_the_link() {
        let (mut raw, mut link) = raw_pair();
        raw.write_all(&[0xff, 0xfe, b'\n']).unwrap();
        let lines = poll_until_closed(&mut link);
        assert!(lines.is_empty());
        assert!(link.is_closed());
    }

    fn dial_outcome(mut dial: Dial) -> io::Result<Link> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(outcome) = dial.poll() {
                assert!(dial.poll().is_none(), "the outcome is reported once");
                return outcome;
            }
            assert!(Instant::now() < deadline, "dial finished");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn dial_connects_by_ip_and_by_hostname() {
        let mut listener = Listener::bind(0).unwrap();
        let port = listener.port();
        for address in [format!("127.0.0.1:{port}"), format!(" localhost:{port} ")] {
            let mut client = dial_outcome(Dial::start(&address)).unwrap();
            let mut server = loop {
                if let Some(link) = listener.accept().pop() {
                    break link;
                }
            };
            client.send_line(&address);
            assert_eq!(receive(&mut client, &mut server, 1), [address]);
        }
    }

    #[test]
    fn dial_to_a_closed_port_errors_without_blocking() {
        let port = Listener::bind(0).unwrap().port();
        let started = Instant::now();
        let dial = Dial::start(&format!("127.0.0.1:{port}"));
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(dial_outcome(dial).is_err());
    }

    #[test]
    fn dial_to_a_bad_hostname_errors() {
        assert!(dial_outcome(Dial::start("no-such-host.invalid")).is_err());
        assert!(dial_outcome(Dial::start("")).is_err());
    }

    #[test]
    fn addresses_without_a_port_use_the_default() {
        let cases = [
            ("192.168.1.5", ("192.168.1.5", DEFAULT_PORT)),
            ("192.168.1.5:5000", ("192.168.1.5", 5000)),
            (
                "my-pc.tailnet.ts.net",
                ("my-pc.tailnet.ts.net", DEFAULT_PORT),
            ),
            ("my-pc:5000", ("my-pc", 5000)),
            ("[::1]:5000", ("::1", 5000)),
            ("::1", ("::1", DEFAULT_PORT)),
        ];
        for (input, (host, port)) in cases {
            assert_eq!(split_address(input), (host.to_string(), port), "{input}");
        }
    }
}
