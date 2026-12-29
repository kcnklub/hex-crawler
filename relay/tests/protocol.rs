//! Checks a running relay against PROTOCOL.md over real WebSockets: the relay at
//! `HEX_CRAWLER_RELAY` when it is set, such as the Worker under `wrangler dev`, else the stand-in
//! relay on a free port.

#![expect(clippy::disallowed_methods, reason = "tests never run in a browser")]

use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::TcpStream;
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::CloseFrame;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::{Error, Message, WebSocket};

/// Long enough for a busy machine. Only a failing test waits this long.
const PATIENCE: Duration = Duration::from_secs(30);

fn relay_address() -> &'static str {
    static ADDRESS: OnceLock<String> = OnceLock::new();
    ADDRESS.get_or_init(|| match std::env::var("HEX_CRAWLER_RELAY") {
        Ok(address) if !address.trim().is_empty() => address.trim().trim_end_matches('/').into(),
        _ => relay::local::start(0).expect("the stand-in relay started"),
    })
}

/// One player's socket. It keeps what arrives, so a test can wait for the next message or for
/// the close, and reports the relay's close frame the moment it arrives.
struct Peer {
    ws: WebSocket<TcpStream>,
    inbox: VecDeque<String>,
    /// The close code and reason, once the socket is closed. 1006 when it ended without one.
    closed: Option<(u16, String)>,
}

impl Peer {
    fn connect(path: &str) -> Peer {
        let request = format!("{}{path}", relay_address())
            .into_client_request()
            .unwrap();
        let uri = request.uri();
        let address = (
            uri.host().unwrap().to_string(),
            uri.port_u16().unwrap_or(80),
        );
        let stream = TcpStream::connect(address).unwrap();
        let (ws, _) = tungstenite::client(request, stream).unwrap();
        ws.get_ref()
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        Peer {
            ws,
            inbox: VecDeque::new(),
            closed: None,
        }
    }

    fn send(&mut self, text: &str) {
        self.ws.send(Message::text(text)).unwrap();
    }

    fn send_binary(&mut self, bytes: &[u8]) {
        self.ws.send(Message::binary(bytes.to_vec())).unwrap();
    }

    fn hang_up(mut self, code: u16, reason: &str) {
        let frame = CloseFrame {
            code: CloseCode::from(code),
            reason: reason.into(),
        };
        let _ = self.ws.close(Some(frame));
        let _ = self.ws.flush();
    }

    /// Reads whatever has arrived, waiting up to 20 ms.
    fn pump(&mut self) {
        if self.closed.is_some() {
            return;
        }
        match self.ws.read() {
            Ok(Message::Text(text)) => self.inbox.push_back(text.as_str().to_string()),
            Ok(Message::Close(frame)) => {
                let frame = frame.map(|f| (u16::from(f.code), f.reason.as_str().to_string()));
                self.closed = Some(frame.unwrap_or((1005, String::new())));
            }
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => self.closed = Some((1006, String::new())),
        }
    }

    fn next(&mut self, what: &str) -> String {
        let deadline = Instant::now() + PATIENCE;
        loop {
            if let Some(text) = self.inbox.pop_front() {
                return text;
            }
            if let Some((code, _)) = &self.closed {
                panic!("closed {code} before {what}");
            }
            assert!(Instant::now() < deadline, "no {what} within 30 s");
            self.pump();
        }
    }

    fn json(&mut self, what: &str) -> Value {
        serde_json::from_str(&self.next(what)).unwrap()
    }

    /// Waits for the close, running `meanwhile` between reads, and returns its code and reason.
    fn close_within(&mut self, wait: Duration, mut meanwhile: impl FnMut()) -> (u16, String) {
        let deadline = Instant::now() + wait;
        while self.closed.is_none() {
            assert!(Instant::now() < deadline, "the socket stayed open");
            meanwhile();
            self.pump();
        }
        self.closed.clone().unwrap()
    }

    fn close(&mut self) -> (u16, String) {
        self.close_within(PATIENCE, || {})
    }
}

fn closed_with(code: u16, reason: &str) -> (u16, String) {
    (code, reason.to_string())
}

fn host_room() -> (Peer, String) {
    let mut host = Peer::connect("/host");
    let room = host.json("the room code")["room"]
        .as_str()
        .unwrap()
        .to_string();
    (host, room)
}

#[test]
fn the_host_gets_a_four_letter_room_code_without_i_or_o() {
    let (host, room) = host_room();
    assert_eq!(room.len(), 4, "{room}");
    assert!(
        room.bytes()
            .all(|b| b.is_ascii_uppercase() && b != b'I' && b != b'O'),
        "{room}"
    );
    host.hang_up(1000, "");
}

#[test]
fn lines_pass_between_a_friend_and_the_host_wrapped_only_on_the_hosts_side() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{}", room.to_lowercase()));
    assert_eq!(host.json("joined"), json!({ "joined": 1 }));

    let hello = r#"{"Hello":{"version":"0.1.0","name":"Sam"}}"#;
    friend.send(hello);
    assert_eq!(host.json("from"), json!({ "from": 1, "line": hello }));

    host.send(&json!({ "to": 1, "line": r#"{"Table":{}}"# }).to_string());
    assert_eq!(friend.next("the table line"), r#"{"Table":{}}"#);

    host.send(&json!({ "to": 99, "line": "nobody" }).to_string());
    for junk in ["null", "7", r#""text""#, "{not json"] {
        host.send(junk);
    }
    friend.send("ping");
    assert_eq!(friend.next("pong"), "pong");
    host.send("ping");
    assert_eq!(host.next("pong"), "pong");
    host.hang_up(1000, "");
}

#[test]
fn joining_a_code_with_no_table_closes_with_4004_and_says_so() {
    let mut friend = Peer::connect("/join/ZZZZ");
    assert_eq!(
        friend.close(),
        closed_with(4004, "No table has the code ZZZZ.")
    );
}

#[test]
fn the_host_hears_when_a_friend_leaves_and_numbers_never_repeat() {
    let (mut host, room) = host_room();
    let first = Peer::connect(&format!("/join/{room}"));
    assert_eq!(host.json("joined"), json!({ "joined": 1 }));
    first.hang_up(1000, "bye");
    assert_eq!(host.json("left"), json!({ "left": 1 }));
    let mut second = Peer::connect(&format!("/join/{room}"));
    assert_eq!(host.json("joined"), json!({ "joined": 2 }));
    host.hang_up(1000, "");
    second.close();
}

#[test]
fn a_host_close_hangs_up_on_that_friend_with_4001_and_sends_no_left() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{room}"));
    assert_eq!(host.json("joined"), json!({ "joined": 1 }));
    host.send(&json!({ "close": 1 }).to_string());
    assert_eq!(
        friend.close(),
        closed_with(4001, "The host closed the connection.")
    );
    host.send("ping");
    assert_eq!(host.next("pong, not left"), "pong");
    host.hang_up(1000, "");
}

#[test]
fn every_friend_is_closed_with_4000_when_the_host_leaves() {
    let (mut host, room) = host_room();
    let mut a = Peer::connect(&format!("/join/{room}"));
    let mut b = Peer::connect(&format!("/join/{room}"));
    host.json("joined");
    host.json("joined");
    host.hang_up(1000, "done");
    assert_eq!(a.close(), closed_with(4000, "The host left the table."));
    assert_eq!(b.close(), closed_with(4000, "The host left the table."));
    let mut late = Peer::connect(&format!("/join/{room}"));
    assert_eq!(late.close().0, 4004);
}

#[test]
fn a_message_over_256_kib_closes_the_sender_with_1009() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{room}"));
    host.json("joined");
    friend.send(&"x".repeat(256 * 1024 + 1));
    assert_eq!(friend.close().0, 1009);
    assert_eq!(host.json("left"), json!({ "left": 1 }));
    host.hang_up(1000, "");
}

#[test]
fn the_host_may_send_wrapped_lines_up_to_1_mib() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{room}"));
    host.json("joined");
    let line = "\"".repeat(200 * 1024);
    host.send(&json!({ "to": 1, "line": line }).to_string());
    assert_eq!(friend.next("the escaped line"), line);
    host.send(&"x".repeat(1024 * 1024 + 1));
    assert_eq!(host.close().0, 1009);
    assert_eq!(friend.close().0, 4000);
}

#[test]
fn a_binary_message_closes_the_sender_with_1003() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{room}"));
    host.json("joined");
    friend.send_binary(&[1, 2, 3]);
    assert_eq!(friend.close().0, 1003);
    host.hang_up(1000, "");
}

#[test]
fn a_friend_who_stops_pinging_is_closed_with_4008_and_the_host_hears_it() {
    let (mut host, room) = host_room();
    let mut friend = Peer::connect(&format!("/join/{room}"));
    assert_eq!(host.json("joined"), json!({ "joined": 1 }));
    let mut last_ping = Instant::now() - Duration::from_secs(2);
    let closed = friend.close_within(Duration::from_secs(30), || {
        if last_ping.elapsed() >= Duration::from_secs(2) {
            host.send("ping");
            last_ping = Instant::now();
        }
        thread::sleep(Duration::from_millis(5));
    });
    assert_eq!(closed, closed_with(4008, "Timed out."));
    let left = loop {
        let message = host.next("left");
        if message != "pong" {
            break message;
        }
    };
    assert_eq!(
        serde_json::from_str::<Value>(&left).unwrap(),
        json!({ "left": 1 })
    );
    host.hang_up(1000, "");
}
