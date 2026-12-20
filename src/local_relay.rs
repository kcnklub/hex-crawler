//! A stand-in on this machine for the Cloudflare relay in relay/, speaking relay/PROTOCOL.md
//! over plain ws://. The tests run against it, and `cargo run --example local_relay` runs it so
//! native windows can host and join without the Worker. One thread per socket. Not in the game.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tungstenite::handshake::server::{Request, Response};
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::{WebSocketConfig, frame::coding::CloseCode};
use tungstenite::{Error, Message, WebSocket};

const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const MAX_FRIEND_MESSAGE: usize = 256 * 1024;
const MAX_HOST_MESSAGE: usize = 1024 * 1024;
const SILENCE_LIMIT: Duration = Duration::from_secs(10);

/// Starts the relay on 127.0.0.1 at `port`, or a free port for 0, and returns its address,
/// such as `ws://127.0.0.1:8787`.
pub fn start(port: u16) -> std::io::Result<String> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let address = format!("ws://{}", listener.local_addr()?);
    let tables = Arc::new(Mutex::new(Tables::default()));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let tables = Arc::clone(&tables);
            thread::spawn(move || serve(stream, &tables));
        }
    });
    Ok(address)
}

/// What one socket's thread is told to send.
enum Out {
    Text(String),
    Close(u16, String),
}

#[derive(Default)]
struct Tables {
    opened: usize,
    by_code: HashMap<String, Table>,
}

struct Table {
    host: Sender<Out>,
    friends: HashMap<u64, Sender<Out>>,
    last_friend: u64,
}

enum Seat {
    Host(String),
    Friend(String, u64),
}

impl Tables {
    fn fresh_code(&mut self) -> String {
        self.opened += 1;
        let mut n = self.opened;
        (0..4)
            .map(|_| {
                let letter = LETTERS[n % LETTERS.len()] as char;
                n /= LETTERS.len();
                letter
            })
            .collect()
    }

    fn seat(&mut self, path: &str, sender: &Sender<Out>) -> Option<Seat> {
        if path == "/host" {
            let code = self.fresh_code();
            let _ = sender.send(Out::Text(json!({ "room": code }).to_string()));
            let table = Table {
                host: sender.clone(),
                friends: HashMap::new(),
                last_friend: 0,
            };
            self.by_code.insert(code.clone(), table);
            return Some(Seat::Host(code));
        }
        let Some(code) = path.strip_prefix("/join/") else {
            let _ = sender.send(Out::Close(1008, "No such path.".to_string()));
            return None;
        };
        let code = code.to_uppercase();
        let Some(table) = self.by_code.get_mut(&code) else {
            let _ = sender.send(Out::Close(4004, format!("No table has the code {code}.")));
            return None;
        };
        table.last_friend += 1;
        let number = table.last_friend;
        table.friends.insert(number, sender.clone());
        let _ = table
            .host
            .send(Out::Text(json!({ "joined": number }).to_string()));
        Some(Seat::Friend(code, number))
    }

    fn pass_on(&mut self, seat: &Seat, text: &str) {
        match seat {
            Seat::Host(code) => {
                let (Some(table), Ok(message)) = (
                    self.by_code.get_mut(code),
                    serde_json::from_str::<Value>(text),
                ) else {
                    return;
                };
                if let (Some(to), Some(line)) = (message["to"].as_u64(), message["line"].as_str())
                    && let Some(friend) = table.friends.get(&to)
                {
                    let _ = friend.send(Out::Text(line.to_string()));
                }
                if let Some(close) = message["close"].as_u64()
                    && let Some(friend) = table.friends.remove(&close)
                {
                    let reason = "The host closed the connection.".to_string();
                    let _ = friend.send(Out::Close(4001, reason));
                }
            }
            Seat::Friend(code, number) => {
                if let Some(table) = self.by_code.get(code) {
                    let message = json!({ "from": number, "line": text }).to_string();
                    let _ = table.host.send(Out::Text(message));
                }
            }
        }
    }

    fn leave(&mut self, seat: &Seat) {
        match seat {
            Seat::Host(code) => {
                for friend in self
                    .by_code
                    .remove(code)
                    .into_iter()
                    .flat_map(|t| t.friends)
                {
                    let reason = "The host left the table.".to_string();
                    let _ = friend.1.send(Out::Close(4000, reason));
                }
            }
            Seat::Friend(code, number) => {
                if let Some(table) = self.by_code.get_mut(code)
                    && table.friends.remove(number).is_some()
                {
                    let message = json!({ "left": number }).to_string();
                    let _ = table.host.send(Out::Text(message));
                }
            }
        }
    }
}

fn serve(stream: TcpStream, tables: &Mutex<Tables>) {
    let mut path = String::new();
    let config = WebSocketConfig::default().max_message_size(Some(2 * MAX_HOST_MESSAGE));
    let handshake = tungstenite::accept_hdr_with_config(
        stream,
        |request: &Request, response: Response| {
            path = request.uri().path().to_string();
            Ok(response)
        },
        Some(config),
    );
    let Ok(mut ws) = handshake else {
        return;
    };
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(2)));
    let (sender, inbox) = mpsc::channel();
    let seat = tables.lock().unwrap().seat(&path, &sender);
    run(&mut ws, &inbox, seat.as_ref(), tables);
    if let Some(seat) = seat {
        tables.lock().unwrap().leave(&seat);
    }
}

fn run(
    ws: &mut WebSocket<TcpStream>,
    inbox: &Receiver<Out>,
    seat: Option<&Seat>,
    tables: &Mutex<Tables>,
) {
    let mut last_ping = Instant::now();
    loop {
        while let Ok(out) = inbox.try_recv() {
            match out {
                Out::Text(text) => {
                    if ws.send(Message::text(text)).is_err() {
                        return;
                    }
                }
                Out::Close(code, reason) => return close(ws, code, &reason),
            }
        }
        if last_ping.elapsed() >= SILENCE_LIMIT {
            return close(ws, 4008, "Timed out.");
        }
        match ws.read() {
            Ok(Message::Text(text))
                if text.len()
                    > match seat {
                        Some(Seat::Host(_)) => MAX_HOST_MESSAGE,
                        _ => MAX_FRIEND_MESSAGE,
                    } =>
            {
                return close(ws, 1009, "Message too big.");
            }
            Ok(Message::Text(text)) if text.as_str() == "ping" => {
                last_ping = Instant::now();
                if ws.send(Message::text("pong")).is_err() {
                    return;
                }
            }
            Ok(Message::Text(text)) => {
                if let Some(seat) = seat {
                    tables.lock().unwrap().pass_on(seat, text.as_str());
                }
            }
            Ok(Message::Binary(_)) => return close(ws, 1003, "Text messages only."),
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

/// Sends the close frame and waits up to a second for the other end's answer.
fn close(ws: &mut WebSocket<TcpStream>, code: u16, reason: &str) {
    let frame = CloseFrame {
        code: CloseCode::from(code),
        reason: reason.into(),
    };
    let _ = ws.close(Some(frame));
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline {
        match ws.read() {
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
            Ok(_) => {}
        }
    }
}
