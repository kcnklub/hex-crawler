//! The connection to the relay that passes text between the players at a table, as
//! relay/PROTOCOL.md describes: WebSockets carrying game lines, polled once per frame from the
//! macroquad loop. The host opens a room and gets one `Link` per friend over its one socket; a
//! friend's `Link` is its own socket. Native builds use tungstenite, connecting on a thread; the
//! browser build uses the page's WebSocket through web/net.js.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use serde::{Deserialize, Serialize};

/// Letters in a room code.
pub const CODE_LEN: usize = 4;

const MAX_LINE: usize = 256 * 1024;
/// The largest message on any socket: the host's wrapped lines, whose JSON escaping can double a
/// game line.
const MAX_MESSAGE: usize = 1024 * 1024;
const MAX_BACKLOG: usize = 4 * 1024 * 1024;
const PING_EVERY: f64 = 2.0;
const SILENCE_LIMIT: f64 = 10.0;

fn now() -> f64 {
    macroquad::miniquad::date::now()
}

/// The relay's address, such as `wss://hex-crawler.example.workers.dev`. The browser build
/// uses the page's own address. A native build reads `HEX_CRAWLER_RELAY` when it runs, else
/// the `HEX_CRAWLER_RELAY` it was built with, else has none.
pub fn relay_address() -> Option<String> {
    let address = platform::relay_address()?;
    let address = address.trim().trim_end_matches('/');
    (!address.is_empty()).then(|| address.to_string())
}

/// What a socket received.
enum Incoming {
    Text(String),
    /// The socket is gone, with the relay's reason when it gave one.
    Closed(Option<String>),
}

/// One open socket with the protocol's heartbeat: `ping` every 2 s, and lost after 10 s with
/// nothing heard. `pong` never reaches the caller.
struct Wire {
    /// Boxed because tungstenite's socket is large and links move around in `Vec`s.
    socket: Box<platform::Socket>,
    last_heard: f64,
    last_ping: f64,
    /// Set once the socket is gone: the relay's reason, or `None` when it gave none.
    closed: Option<Option<String>>,
}

impl Wire {
    fn new(socket: platform::Socket, now: f64) -> Wire {
        Wire {
            socket: Box::new(socket),
            last_heard: now,
            last_ping: f64::NEG_INFINITY,
            closed: None,
        }
    }

    fn is_closed(&self) -> bool {
        self.closed.is_some()
    }

    fn reason(&self) -> Option<&str> {
        self.closed.as_ref()?.as_deref()
    }

    /// Every message received since the last poll, oldest first.
    fn poll_at(&mut self, now: f64) -> Vec<String> {
        let mut lines = Vec::new();
        if self.is_closed() {
            return lines;
        }
        if now - self.last_ping >= PING_EVERY {
            self.socket.send("ping");
            self.last_ping = now;
        }
        while let Some(incoming) = self.socket.recv() {
            match incoming {
                Incoming::Text(text) if text.len() > MAX_MESSAGE => {
                    self.close();
                    break;
                }
                Incoming::Text(text) => {
                    self.last_heard = now;
                    if text != "pong" {
                        lines.push(text);
                    }
                }
                Incoming::Closed(reason) => {
                    self.closed = Some(reason);
                    break;
                }
            }
        }
        if !self.is_closed() && now - self.last_heard >= SILENCE_LIMIT {
            self.close();
        }
        lines
    }

    /// Whether everything sent so far has gone out, so the next message may be handed over.
    fn ready(&mut self) -> bool {
        !self.is_closed() && self.socket.ready()
    }

    fn send(&mut self, text: &str) {
        if !self.is_closed() {
            self.socket.send(text);
        }
    }

    fn close(&mut self) {
        self.socket.close();
        self.closed.get_or_insert(None);
    }
}

/// Lines queued for one peer and not yet handed to the socket.
#[derive(Default)]
struct Outbox {
    /// Each line, and whether a newer `send_latest` line replaces it.
    lines: VecDeque<(String, bool)>,
    bytes: usize,
}

impl Outbox {
    fn push(&mut self, line: &str, latest: bool) {
        self.bytes += line.len();
        self.lines.push_back((line.to_string(), latest));
    }

    fn drop_latest(&mut self) {
        self.lines.retain(|(_, latest)| !latest);
        self.bytes = self.lines.iter().map(|(line, _)| line.len()).sum();
    }

    fn pop(&mut self) -> Option<String> {
        let (line, _) = self.lines.pop_front()?;
        self.bytes -= line.len();
        Some(line)
    }
}

/// One peer. Lines go out in the order queued; lines come back from `poll`.
pub struct Link {
    outbox: Outbox,
    carrier: Carrier,
    /// Closed from this end: too much queued, or a line too long to send.
    hung_up: bool,
}

enum Carrier {
    /// A friend's own socket to the host, through the relay.
    Own(Wire),
    /// One friend at the host's room, numbered by the relay.
    Friend {
        room: Rc<RefCell<Room>>,
        number: u32,
    },
}

impl Link {
    fn new(carrier: Carrier) -> Link {
        Link {
            outbox: Outbox::default(),
            carrier,
            hung_up: false,
        }
    }

    pub fn is_closed(&self) -> bool {
        self.hung_up
            || match &self.carrier {
                Carrier::Own(wire) => wire.is_closed(),
                Carrier::Friend { room, number } => !room.borrow().is_seated(*number),
            }
    }

    /// The relay's words for why this link closed, such as "The host left the table.".
    /// `None` while open, and when it closed without saying why.
    pub fn close_reason(&self) -> Option<&str> {
        match &self.carrier {
            Carrier::Own(wire) if !self.hung_up => wire.reason(),
            _ => None,
        }
    }

    /// Queues `line` behind everything already queued.
    pub fn send_line(&mut self, line: &str) {
        self.queue(line, false);
    }

    /// Queues `line`, dropping any earlier `send_latest` line still queued, so a slow peer
    /// gets the newest snapshot instead of a growing backlog.
    pub fn send_latest(&mut self, line: &str) {
        self.outbox.drop_latest();
        self.queue(line, true);
    }

    fn queue(&mut self, line: &str, latest: bool) {
        if self.is_closed() {
            return;
        }
        self.outbox.push(line, latest);
        if self.outbox.bytes > MAX_BACKLOG {
            self.hang_up();
        }
    }

    /// Hands queued lines to the socket while it keeps up, and returns every line received
    /// since the last poll, oldest first.
    pub fn poll(&mut self) -> Vec<String> {
        self.poll_at(now())
    }

    fn poll_at(&mut self, now: f64) -> Vec<String> {
        if self.is_closed() {
            return Vec::new();
        }
        let lines = match &mut self.carrier {
            Carrier::Own(wire) => {
                let lines = wire.poll_at(now);
                while wire.ready()
                    && let Some(line) = self.outbox.pop()
                {
                    if line.len() > MAX_LINE {
                        self.hung_up = true;
                        break;
                    }
                    wire.send(&line);
                }
                lines
            }
            Carrier::Friend { room, number } => {
                let mut room = room.borrow_mut();
                room.pump(now);
                while room.ready()
                    && let Some(line) = self.outbox.pop()
                {
                    let message = encode(&ToRelay::To {
                        to: *number,
                        line: &line,
                    });
                    if line.len() > MAX_LINE || message.len() > MAX_MESSAGE {
                        self.hung_up = true;
                        break;
                    }
                    room.send(&message);
                }
                room.take_lines(*number)
            }
        };
        if self.hung_up {
            self.hang_up();
        }
        lines
    }

    fn hang_up(&mut self) {
        self.hung_up = true;
        self.outbox = Outbox::default();
        match &mut self.carrier {
            Carrier::Own(wire) => wire.close(),
            Carrier::Friend { room, number } => room.borrow_mut().hang_up(*number),
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Carrier::Friend { room, number } = &self.carrier
            && let Ok(mut room) = room.try_borrow_mut()
        {
            room.hang_up(*number);
        }
    }
}

/// A connection attempt still in progress, then the open socket, then why it stopped.
enum Connection {
    Opening(platform::Opening),
    Open(Wire),
    Ended(String),
}

/// The relay's side of the host's socket: one table, the friends at it, and their lines.
struct Room {
    url: String,
    connection: Connection,
    code: Option<String>,
    friends: BTreeMap<u32, Friend>,
    /// Friends who joined and have no `Link` yet.
    arrived: Vec<u32>,
}

#[derive(Default)]
struct Friend {
    lines: Vec<String>,
    left: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FromRelay {
    Room { room: String },
    Joined { joined: u32 },
    From { from: u32, line: String },
    Left { left: u32 },
}

#[derive(Serialize)]
#[serde(untagged)]
enum ToRelay<'a> {
    To { to: u32, line: &'a str },
    Close { close: u32 },
}

fn encode(message: &ToRelay) -> String {
    serde_json::to_string(message).expect("relay messages always encode")
}

impl Room {
    /// Reads the host's socket and sorts what arrived by friend. Never blocks.
    fn pump(&mut self, now: f64) {
        if let Connection::Opening(opening) = &mut self.connection {
            match opening.poll() {
                None => return,
                Some(Ok(socket)) => self.connection = Connection::Open(Wire::new(socket, now)),
                Some(Err(error)) => {
                    let why = format!("Could not reach the relay at {}: {error}", self.url);
                    self.connection = Connection::Ended(why);
                    return;
                }
            }
        }
        let Connection::Open(wire) = &mut self.connection else {
            return;
        };
        for line in wire.poll_at(now) {
            match serde_json::from_str(&line) {
                Ok(FromRelay::Room { room }) => self.code = Some(room),
                Ok(FromRelay::Joined { joined }) => {
                    self.friends.insert(joined, Friend::default());
                    self.arrived.push(joined);
                }
                Ok(FromRelay::From { from, line }) => {
                    if let Some(friend) = self.friends.get_mut(&from) {
                        friend.lines.push(line);
                    }
                }
                Ok(FromRelay::Left { left }) => {
                    if let Some(friend) = self.friends.get_mut(&left) {
                        friend.left = true;
                    }
                }
                Err(_) => {
                    wire.close();
                    let why = "The relay sent something this version cannot read.";
                    self.connection = Connection::Ended(why.to_string());
                    return;
                }
            }
        }
        if wire.is_closed() {
            let why = wire.reason().unwrap_or("Lost connection to the relay.");
            self.connection = Connection::Ended(why.to_string());
        }
    }

    fn ended(&self) -> Option<&str> {
        match &self.connection {
            Connection::Ended(why) => Some(why),
            _ => None,
        }
    }

    fn is_seated(&self, number: u32) -> bool {
        self.ended().is_none() && self.friends.get(&number).is_some_and(|f| !f.left)
    }

    fn ready(&mut self) -> bool {
        match &mut self.connection {
            Connection::Open(wire) => wire.ready(),
            _ => false,
        }
    }

    fn send(&mut self, message: &str) {
        if let Connection::Open(wire) = &mut self.connection {
            wire.send(message);
        }
    }

    fn take_lines(&mut self, number: u32) -> Vec<String> {
        self.friends
            .get_mut(&number)
            .map(|friend| std::mem::take(&mut friend.lines))
            .unwrap_or_default()
    }

    /// Forgets the friend, and asks the relay to hang up on them unless they already left.
    fn hang_up(&mut self, number: u32) {
        self.arrived.retain(|&n| n != number);
        if let Some(friend) = self.friends.remove(&number)
            && !friend.left
        {
            self.send(&encode(&ToRelay::Close { close: number }));
        }
    }
}

/// The host's table on the relay. Friends who join come out of `accept` as `Link`s.
pub struct Listener {
    room: Rc<RefCell<Room>>,
    code: Option<String>,
    ended: Option<String>,
}

impl Listener {
    /// Starts opening a table on the relay at `relay` and returns at once.
    pub fn open(relay: &str) -> Listener {
        let url = format!("{relay}/host");
        let room = Room {
            connection: Connection::Opening(platform::Opening::start(&url)),
            url,
            code: None,
            friends: BTreeMap::new(),
            arrived: Vec::new(),
        };
        Listener {
            room: Rc::new(RefCell::new(room)),
            code: None,
            ended: None,
        }
    }

    /// The table's room code, once the relay has given it.
    pub fn code(&self) -> Option<&str> {
        self.code.as_deref()
    }

    /// Why the table is gone from the relay, such as an unreachable relay. `None` while open.
    pub fn ended(&self) -> Option<&str> {
        self.ended.as_deref()
    }

    /// Every friend who joined since the last call. Never blocks.
    pub fn accept(&mut self) -> Vec<Link> {
        let mut room = self.room.borrow_mut();
        room.pump(now());
        self.code.clone_from(&room.code);
        self.ended = room.ended().map(str::to_string);
        std::mem::take(&mut room.arrived)
            .into_iter()
            .map(|number| {
                Link::new(Carrier::Friend {
                    room: Rc::clone(&self.room),
                    number,
                })
            })
            .collect()
    }
}

/// Leaving closes the table on the relay before any friend's `Link` drops, so friends hear
/// that the host left rather than that the host hung up on each of them.
impl Drop for Listener {
    fn drop(&mut self) {
        if let Ok(mut room) = self.room.try_borrow_mut()
            && let Connection::Open(wire) = &mut room.connection
        {
            wire.close();
            room.connection = Connection::Ended("The host left.".to_string());
        }
    }
}

/// A friend's connection attempt to the table with a room code.
pub struct Dial {
    url: String,
    opening: Option<platform::Opening>,
}

impl Dial {
    /// Starts connecting and returns at once.
    pub fn start(relay: &str, code: &str) -> Dial {
        let url = format!("{relay}/join/{code}");
        let opening = Some(platform::Opening::start(&url));
        Dial { url, opening }
    }

    /// The outcome once it is known, then `None` forever after. An error is in words for the
    /// player.
    pub fn poll(&mut self) -> Option<Result<Link, String>> {
        let outcome = self.opening.as_mut()?.poll()?;
        self.opening = None;
        Some(match outcome {
            Ok(socket) => Ok(Link::new(Carrier::Own(Wire::new(socket, now())))),
            Err(error) => Err(format!(
                "Could not reach the relay at {}: {error}",
                self.url
            )),
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use std::io::ErrorKind;
    use std::net::{TcpStream, ToSocketAddrs};
    use std::sync::mpsc;
    use std::thread;
    use std::time::Duration;

    use tungstenite::client::IntoClientRequest;
    use tungstenite::protocol::WebSocketConfig;
    use tungstenite::stream::MaybeTlsStream;
    use tungstenite::{Error, HandshakeError, Message, WebSocket};

    use super::{Incoming, MAX_MESSAGE};

    const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

    pub fn relay_address() -> Option<String> {
        std::env::var("HEX_CRAWLER_RELAY")
            .ok()
            .or(option_env!("HEX_CRAWLER_RELAY").map(str::to_string))
    }

    pub struct Socket {
        ws: WebSocket<MaybeTlsStream<TcpStream>>,
        dead: bool,
    }

    impl Socket {
        pub fn recv(&mut self) -> Option<Incoming> {
            if self.dead {
                return Some(Incoming::Closed(None));
            }
            loop {
                return match self.ws.read() {
                    Ok(Message::Text(text)) => Some(Incoming::Text(text.as_str().to_string())),
                    Ok(Message::Close(frame)) => {
                        self.dead = true;
                        let reason = frame.map(|f| f.reason.as_str().to_string());
                        Some(Incoming::Closed(reason.filter(|r| !r.is_empty())))
                    }
                    Ok(Message::Binary(_)) => {
                        self.close();
                        Some(Incoming::Closed(None))
                    }
                    Ok(_) => continue,
                    Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => None,
                    Err(_) => {
                        self.dead = true;
                        Some(Incoming::Closed(None))
                    }
                };
            }
        }

        /// Writes what the socket takes now; the rest goes out on later calls.
        pub fn ready(&mut self) -> bool {
            match self.ws.flush() {
                Ok(()) => true,
                Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => false,
                Err(_) => {
                    self.dead = true;
                    false
                }
            }
        }

        pub fn send(&mut self, text: &str) {
            match self.ws.write(Message::text(text)) {
                Ok(()) => {
                    self.ready();
                }
                Err(Error::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
                Err(_) => self.dead = true,
            }
        }

        pub fn close(&mut self) {
            let _ = self.ws.close(None);
            let _ = self.ws.flush();
            self.dead = true;
        }
    }

    /// Connecting runs on its own thread, because name lookup, connecting and the TLS
    /// handshake can each take seconds.
    pub struct Opening(mpsc::Receiver<Result<Socket, String>>);

    impl Opening {
        pub fn start(url: &str) -> Opening {
            let (sender, receiver) = mpsc::channel();
            let url = url.to_string();
            thread::spawn(move || {
                let _ = sender.send(connect(&url));
            });
            Opening(receiver)
        }

        pub fn poll(&mut self) -> Option<Result<Socket, String>> {
            match self.0.try_recv() {
                Ok(outcome) => Some(outcome),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("it stopped".to_string())),
            }
        }
    }

    fn connect(url: &str) -> Result<Socket, String> {
        let request = url.into_client_request().map_err(|e| e.to_string())?;
        let uri = request.uri();
        let host = uri.host().ok_or("it has no host name")?;
        let host = host.trim_start_matches('[').trim_end_matches(']');
        let port = uri
            .port_u16()
            .unwrap_or(if uri.scheme_str() == Some("wss") {
                443
            } else {
                80
            });
        let mut last_error = format!("{host} has no address");
        let mut stream = None;
        for address in (host, port).to_socket_addrs().map_err(|e| e.to_string())? {
            match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
                Ok(connected) => {
                    stream = Some(connected);
                    break;
                }
                Err(error) => last_error = error.to_string(),
            }
        }
        let stream = stream.ok_or(last_error)?;
        let io = |e: std::io::Error| e.to_string();
        stream.set_read_timeout(Some(CONNECT_TIMEOUT)).map_err(io)?;
        stream
            .set_write_timeout(Some(CONNECT_TIMEOUT))
            .map_err(io)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE))
            .max_frame_size(Some(MAX_MESSAGE));
        let (ws, _) = tungstenite::client_tls_with_config(request, stream, Some(config), None)
            .map_err(|error| match error {
                HandshakeError::Failure(error) => error.to_string(),
                HandshakeError::Interrupted(_) => "the handshake stalled".to_string(),
            })?;
        let tcp = match ws.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp,
            MaybeTlsStream::Rustls(tls) => &tls.sock,
            _ => return Err("an unexpected stream".to_string()),
        };
        tcp.set_read_timeout(None).map_err(io)?;
        tcp.set_write_timeout(None).map_err(io)?;
        tcp.set_nonblocking(true).map_err(io)?;
        // A click should leave now, not after Nagle's delay.
        tcp.set_nodelay(true).map_err(io)?;
        Ok(Socket { ws, dead: false })
    }
}

/// The page's WebSockets, through the functions web/net.js adds to the wasm imports. Text
/// coming back from JavaScript is staged there and copied out with `hex_net_take`.
#[cfg(target_arch = "wasm32")]
mod platform {
    use super::Incoming;

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn hex_net_relay() -> i32;
        fn hex_net_open(url: *const u8, len: usize) -> u32;
        /// 0 connecting, 1 open, 2 closed after opening, 3 closed without ever opening.
        fn hex_net_state(id: u32) -> u32;
        fn hex_net_buffered(id: u32) -> u32;
        fn hex_net_send(id: u32, text: *const u8, len: usize);
        /// Stages the oldest message received and returns its length, or -1 when none.
        fn hex_net_recv(id: u32) -> i32;
        /// Stages the relay's close reason and returns its length.
        fn hex_net_reason(id: u32) -> i32;
        fn hex_net_take(dest: *mut u8);
        fn hex_net_close(id: u32);
        fn hex_net_free(id: u32);
    }

    /// Checked against web/net.js's version by miniquad's loader.
    #[unsafe(no_mangle)]
    pub extern "C" fn hex_net_crate_version() -> u32 {
        1
    }

    /// More than this still waiting in the browser's send buffer holds back the next line.
    const READY_BELOW: u32 = 64 * 1024;

    fn take(len: i32) -> Option<String> {
        let len = usize::try_from(len).ok()?;
        let mut bytes = vec![0u8; len];
        unsafe { hex_net_take(bytes.as_mut_ptr()) };
        String::from_utf8(bytes).ok()
    }

    pub fn relay_address() -> Option<String> {
        take(unsafe { hex_net_relay() })
    }

    pub struct Socket(u32);

    impl Socket {
        pub fn recv(&mut self) -> Option<Incoming> {
            if let Some(text) = take(unsafe { hex_net_recv(self.0) }) {
                return Some(Incoming::Text(text));
            }
            match unsafe { hex_net_state(self.0) } {
                0 | 1 => None,
                _ => {
                    let reason = take(unsafe { hex_net_reason(self.0) });
                    Some(Incoming::Closed(reason.filter(|r| !r.is_empty())))
                }
            }
        }

        pub fn ready(&mut self) -> bool {
            unsafe { hex_net_buffered(self.0) < READY_BELOW }
        }

        pub fn send(&mut self, text: &str) {
            unsafe { hex_net_send(self.0, text.as_ptr(), text.len()) };
        }

        pub fn close(&mut self) {
            unsafe { hex_net_close(self.0) };
        }
    }

    impl Drop for Socket {
        fn drop(&mut self) {
            unsafe { hex_net_free(self.0) };
        }
    }

    pub struct Opening(Option<Socket>);

    impl Opening {
        pub fn start(url: &str) -> Opening {
            Opening(Some(Socket(unsafe {
                hex_net_open(url.as_ptr(), url.len())
            })))
        }

        /// A socket the relay opened and then closed still counts as opened, so its close
        /// reason reaches the player.
        pub fn poll(&mut self) -> Option<Result<Socket, String>> {
            let id = self.0.as_ref()?.0;
            match unsafe { hex_net_state(id) } {
                0 => None,
                3 => {
                    self.0 = None;
                    Some(Err("the browser could not connect".to_string()))
                }
                _ => self.0.take().map(Ok),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{TcpListener, TcpStream};
    use std::thread;
    use std::time::{Duration, Instant};

    use tungstenite::{Message, WebSocket};

    use super::*;
    use crate::local_relay;

    fn wait_for<T>(what: &str, mut poll: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(found) = poll() {
                return found;
            }
            assert!(Instant::now() < deadline, "{what}");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn dial(relay: &str, code: &str) -> Result<Link, String> {
        let mut dial = Dial::start(relay, code);
        let outcome = wait_for("the dial finished", || dial.poll());
        assert!(dial.poll().is_none(), "the outcome is reported once");
        outcome
    }

    /// A table on a fresh local relay with one friend at it: the host's link to the friend,
    /// and the friend's own link.
    struct Pair {
        listener: Listener,
        host: Link,
        friend: Link,
    }

    fn pair() -> Pair {
        let relay = local_relay::start(0).unwrap();
        let mut listener = Listener::open(&relay);
        wait_for("the room opened", || {
            listener.accept();
            listener.code().map(str::to_string)
        });
        let code = listener.code().unwrap().to_string();
        let mut friend = dial(&relay, &code).unwrap();
        let host = wait_for("the friend arrived", || {
            friend.poll();
            listener.accept().pop()
        });
        Pair {
            listener,
            host,
            friend,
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
        wait_for("the link closed", || {
            lines.extend(link.poll());
            link.is_closed().then_some(())
        });
        lines
    }

    /// A WebSocket server for one connection that does what `behave` says, then holds the
    /// socket open without reading.
    fn raw_server(behave: impl FnOnce(&mut WebSocket<TcpStream>) + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("ws://{}", listener.local_addr().unwrap());
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut ws = tungstenite::accept(stream).unwrap();
            behave(&mut ws);
            thread::sleep(Duration::from_secs(30));
        });
        address
    }

    fn dead_relay() -> String {
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        format!("ws://127.0.0.1:{port}")
    }

    #[test]
    fn lines_travel_both_ways_in_order() {
        let mut p = pair();
        p.host.send_line("one");
        p.host.send_line("two");
        assert_eq!(receive(&mut p.host, &mut p.friend, 2), ["one", "two"]);
        p.friend.send_line("back");
        assert_eq!(receive(&mut p.friend, &mut p.host, 1), ["back"]);
    }

    #[test]
    fn a_large_legal_line_arrives_whole() {
        let mut p = pair();
        let big = "x".repeat(200 * 1024);
        p.host.send_line(&big);
        assert_eq!(
            receive(&mut p.host, &mut p.friend, 1),
            std::slice::from_ref(&big)
        );
        p.friend.send_line(&big);
        assert_eq!(receive(&mut p.friend, &mut p.host, 1), [big]);
        assert!(!p.friend.is_closed() && !p.host.is_closed());
    }

    #[test]
    fn send_latest_replaces_an_unsent_latest_line_but_keeps_ordinary_lines() {
        let mut p = pair();
        p.host.send_latest("snapshot 1");
        p.host.send_line("command");
        p.host.send_latest("snapshot 2");
        p.host.send_latest("snapshot 3");
        assert_eq!(
            receive(&mut p.host, &mut p.friend, 2),
            ["command", "snapshot 3"]
        );
        thread::sleep(Duration::from_millis(20));
        assert!(p.friend.poll().is_empty());
    }

    #[test]
    fn send_latest_never_builds_a_backlog() {
        let mut p = pair();
        let snapshot = "s".repeat(100 * 1024);
        for _ in 0..200 {
            p.host.send_latest(&snapshot);
        }
        assert!(!p.host.is_closed());
    }

    #[test]
    fn ordinary_lines_past_the_backlog_cap_hang_up_on_the_friend() {
        let mut p = pair();
        let line = "c".repeat(100 * 1024);
        for _ in 0..50 {
            p.host.send_line(&line);
        }
        assert!(p.host.is_closed());
        poll_until_closed(&mut p.friend);
        assert_eq!(
            p.friend.close_reason(),
            Some("The host closed the connection.")
        );
    }

    #[test]
    fn dropping_a_friends_link_hangs_up_on_them() {
        let Pair {
            listener,
            host,
            mut friend,
        } = pair();
        drop(host);
        poll_until_closed(&mut friend);
        assert_eq!(
            friend.close_reason(),
            Some("The host closed the connection.")
        );
        drop(listener);
    }

    #[test]
    fn the_host_leaving_reaches_each_friend_with_the_reason() {
        let Pair {
            listener,
            host,
            mut friend,
        } = pair();
        drop((listener, host));
        poll_until_closed(&mut friend);
        assert_eq!(friend.close_reason(), Some("The host left the table."));
    }

    #[test]
    fn lines_sent_just_before_leaving_still_arrive_then_the_link_closes() {
        let mut p = pair();
        p.friend.send_line("goodbye");
        p.friend.poll();
        drop(p.friend);
        assert_eq!(poll_until_closed(&mut p.host), ["goodbye"]);
    }

    #[test]
    fn a_code_with_no_table_closes_with_the_relays_reason() {
        let relay = local_relay::start(0).unwrap();
        let mut link = dial(&relay, "ZZZZ").unwrap();
        poll_until_closed(&mut link);
        assert_eq!(link.close_reason(), Some("No table has the code ZZZZ."));
    }

    #[test]
    fn a_silent_peer_times_out() {
        let relay = raw_server(|_| {});
        let mut link = dial(&relay, "ZZZZ").unwrap();
        let start = now();
        link.poll_at(start + 9.0);
        assert!(!link.is_closed());
        link.poll_at(start + 11.0);
        assert!(link.is_closed());
        assert_eq!(link.close_reason(), None);
    }

    #[test]
    fn heartbeats_keep_a_quiet_link_alive_and_pong_is_never_returned() {
        let mut p = pair();
        let start = now();
        for second in 1..=30 {
            for _ in 0..10 {
                assert!(p.friend.poll_at(start + f64::from(second)).is_empty());
                thread::sleep(Duration::from_millis(2));
            }
        }
        assert!(!p.friend.is_closed());
    }

    #[test]
    fn a_message_over_the_cap_closes_the_link() {
        let relay = raw_server(|ws| {
            let _ = ws.send(Message::text("x".repeat(MAX_MESSAGE + 1024)));
        });
        let mut link = dial(&relay, "ZZZZ").unwrap();
        assert!(poll_until_closed(&mut link).is_empty());
    }

    #[test]
    fn a_binary_message_closes_the_link() {
        let relay = raw_server(|ws| {
            let _ = ws.send(Message::binary(vec![1, 2, 3]));
        });
        let mut link = dial(&relay, "ZZZZ").unwrap();
        assert!(poll_until_closed(&mut link).is_empty());
    }

    #[test]
    fn a_line_too_long_to_send_closes_the_link() {
        let mut p = pair();
        p.friend.send_line(&"x".repeat(MAX_LINE + 1));
        poll_until_closed(&mut p.friend);
    }

    #[test]
    fn an_unreadable_message_from_the_relay_ends_the_hosts_table() {
        let relay = raw_server(|ws| {
            let _ = ws.send(Message::text("nonsense"));
        });
        let mut listener = Listener::open(&relay);
        let why = wait_for("the table ended", || {
            listener.accept();
            listener.ended().map(str::to_string)
        });
        assert_eq!(why, "The relay sent something this version cannot read.");
    }

    #[test]
    fn a_relay_nobody_listens_on_ends_the_hosts_table() {
        let relay = dead_relay();
        let mut listener = Listener::open(&relay);
        let why = wait_for("the table ended", || {
            listener.accept();
            listener.ended().map(str::to_string)
        });
        let expected = format!("Could not reach the relay at {relay}/host: ");
        assert!(why.starts_with(&expected), "{why}");
    }

    #[test]
    fn dial_to_a_closed_port_errors_without_blocking() {
        let relay = dead_relay();
        let started = Instant::now();
        let dial = Dial::start(&relay, "ZZZZ");
        assert!(started.elapsed() < Duration::from_millis(100));
        drop(dial);
        assert!(super::tests::dial(&relay, "ZZZZ").is_err());
    }

    #[test]
    fn dial_to_a_bad_address_errors() {
        for relay in ["ws://no-such-host.invalid", "not an address", ""] {
            let error = dial(relay, "ZZZZ").err().unwrap();
            assert!(
                error.starts_with("Could not reach the relay at "),
                "{error}"
            );
        }
    }
}
