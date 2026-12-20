//! A stand-in on this machine for the Cloudflare relay in relay-worker/, running the same table
//! rules over plain ws://. The game's tests and the protocol tests run against it, and the
//! `local-relay` program runs it so native windows can host and join without the Worker. One
//! thread per socket.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::protocol::frame::CloseFrame;
use tungstenite::protocol::{WebSocketConfig, frame::coding::CloseCode};
use tungstenite::{Error, Message, WebSocket, http};

use crate::{CODE_LEN, Close, Effect, MAX_HOST_MESSAGE, PING, PONG, Route, Seat, Table};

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

/// What one socket's thread is told to do.
enum Out {
    Text(String),
    Close(Close),
}

#[derive(Default)]
struct Tables {
    opened: usize,
    by_code: HashMap<String, LocalTable>,
}

/// A table's rules and the open socket at each seat.
#[derive(Default)]
struct LocalTable {
    rules: Table,
    sockets: HashMap<Seat, Sender<Out>>,
}

impl LocalTable {
    fn apply(&mut self, effects: Vec<Effect>) {
        for effect in effects {
            match effect {
                Effect::Send(seat, text) => {
                    if let Some(socket) = self.sockets.get(&seat) {
                        let _ = socket.send(Out::Text(text));
                    }
                }
                Effect::Close(seat, why) => {
                    if let Some(socket) = self.sockets.remove(&seat) {
                        let _ = socket.send(Out::Close(why));
                    }
                }
            }
        }
    }
}

impl Tables {
    /// Codes count up from BAAA, so the lobby screenshots show the same code every run.
    fn fresh_code(&mut self) -> String {
        self.opened += 1;
        let mut n = self.opened;
        let picks = std::array::from_fn::<u8, CODE_LEN, _>(|_| {
            let pick = n % crate::CODE_LETTERS.len();
            n /= crate::CODE_LETTERS.len();
            pick as u8
        });
        crate::room_code(picks)
    }

    /// Seats a new socket: the table code and its seat, or why the relay closes it at once.
    fn seat(&mut self, route: Route, socket: Sender<Out>) -> Result<(String, Seat), Close> {
        let (code, seat, effects) = match route {
            Route::Host => {
                let code = self.fresh_code();
                let mut table = LocalTable::default();
                let effects = table.rules.open(&code).expect("a fresh code has no host");
                self.by_code.insert(code.clone(), table);
                (code, Seat::Host, effects)
            }
            Route::Join(code) => {
                let Some(table) = self.by_code.get_mut(&code) else {
                    return Err(Close::NoTable(code));
                };
                let (number, effects) = table.rules.join(&code)?;
                (code, Seat::Friend(number), effects)
            }
        };
        let table = self.by_code.get_mut(&code).expect("seated at a table");
        table.sockets.insert(seat, socket);
        table.apply(effects);
        Ok((code, seat))
    }

    fn on(&mut self, code: &str, event: impl FnOnce(&mut Table) -> Vec<Effect>) {
        if let Some(table) = self.by_code.get_mut(code) {
            let effects = event(&mut table.rules);
            table.apply(effects);
        }
    }
}

fn serve(stream: TcpStream, tables: &Mutex<Tables>) {
    let mut route = None;
    let config = WebSocketConfig::default().max_message_size(Some(2 * MAX_HOST_MESSAGE));
    let handshake = tungstenite::accept_hdr_with_config(
        stream,
        |request: &Request, response: Response| {
            route = Route::from_path(request.uri().path());
            match route {
                Some(_) => Ok(response),
                None => Err(not_found()),
            }
        },
        Some(config),
    );
    let Ok(mut ws) = handshake else {
        return;
    };
    let Some(route) = route else {
        return;
    };
    let _ = ws
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(2)));
    let (sender, inbox) = mpsc::channel();
    let seated = tables.lock().unwrap().seat(route, sender);
    match seated {
        Err(why) => close(&mut ws, &why),
        Ok((code, seat)) => {
            if !run(&mut ws, &inbox, &code, seat, tables) {
                let mut tables = tables.lock().unwrap();
                if let Some(table) = tables.by_code.get_mut(&code) {
                    table.sockets.remove(&seat);
                }
                tables.on(&code, |table| table.closed(seat));
            }
        }
    }
}

fn not_found() -> ErrorResponse {
    let mut response = http::Response::new(Some("Not found".to_string()));
    *response.status_mut() = http::StatusCode::NOT_FOUND;
    response
}

/// Passes messages until the socket ends. Returns whether the relay closed it.
fn run(
    ws: &mut WebSocket<TcpStream>,
    inbox: &Receiver<Out>,
    code: &str,
    seat: Seat,
    tables: &Mutex<Tables>,
) -> bool {
    let mut last_ping = Instant::now();
    loop {
        while let Ok(out) = inbox.try_recv() {
            match out {
                Out::Text(text) => {
                    if ws.send(Message::text(text)).is_err() {
                        return false;
                    }
                }
                Out::Close(why) => {
                    close(ws, &why);
                    return true;
                }
            }
        }
        if crate::is_timed_out(last_ping.elapsed()) {
            tables
                .lock()
                .unwrap()
                .on(code, |table| table.timed_out(seat));
        }
        match ws.read() {
            // The Worker answers pings without waking the table, so the rules never see them.
            Ok(Message::Text(text)) if text.as_str() == PING => {
                last_ping = Instant::now();
                if ws.send(Message::text(PONG)).is_err() {
                    return false;
                }
            }
            Ok(Message::Text(text)) => {
                let mut tables = tables.lock().unwrap();
                tables.on(code, |table| table.text(seat, text.as_str()));
            }
            Ok(Message::Binary(_)) => tables.lock().unwrap().on(code, |table| table.binary(seat)),
            Ok(Message::Close(_)) => return false,
            Ok(_) => {}
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return false,
        }
    }
}

/// Sends the close frame and waits up to a second for the other end's answer.
fn close(ws: &mut WebSocket<TcpStream>, why: &Close) {
    let frame = CloseFrame {
        code: CloseCode::from(why.code()),
        reason: why.reason().into(),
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
