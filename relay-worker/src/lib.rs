//! The Cloudflare Worker: serves the browser game from its assets, and relays each table through
//! one Durable Object found by the room code. The table's rules come from the relay crate. This
//! file carries out what they decide, and keeps each table across hibernation on its sockets
//! and in the object's storage.

// One bad message must never end the table for everybody at it.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Duration;

use relay::{CODE_LEN, Close, Effect, MAX_SILENCE, PING, PONG, RoomTaken, Route, Seat};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use worker::worker_sys::WebSocketRequestResponsePair;
use worker::{
    Context, Date, DurableObject, Env, ObjectNamespace, Request, RequestInit, Response, Result,
    State, WebSocket, WebSocketIncomingMessage, WebSocketPair, durable_object, event, js_sys,
    web_sys,
};

/// How many fresh room codes `/host` tries before giving up.
const MAX_CODE_TRIES: usize = 8;
/// The storage key for the number the next friend gets.
const NEXT_FRIEND: &str = "next";

#[wasm_bindgen]
extern "C" {
    /// The Durable Object's state, for the one method the worker crate does not wrap.
    type ObjectState;

    /// When the relay last answered `ws`'s `ping` without waking the table, or `None` if it
    /// never has.
    #[wasm_bindgen(method, js_name = getWebSocketAutoResponseTimestamp)]
    fn get_websocket_auto_response_timestamp(
        this: &ObjectState,
        ws: &web_sys::WebSocket,
    ) -> Option<js_sys::Date>;

    #[wasm_bindgen(js_namespace = crypto, js_name = getRandomValues)]
    fn get_random_values(bytes: &mut [u8]);
}

#[event(fetch)]
async fn fetch(request: Request, env: Env, _ctx: Context) -> Result<Response> {
    if request.headers().get("Upgrade")?.as_deref() != Some("websocket") {
        return Response::error("Not found", 404);
    }
    let tables = env.durable_object("TABLES")?;
    match Route::from_path(&request.path()) {
        Some(Route::Host) => {
            for _ in 0..MAX_CODE_TRIES {
                let response = forward(&tables, &request, &new_code()).await?;
                if response.status_code() != 409 {
                    return Ok(response);
                }
            }
            Response::error("No free room code", 503)
        }
        Some(Route::Join(code)) => forward(&tables, &request, &code).await,
        None => Response::error("Not found", 404),
    }
}

fn new_code() -> String {
    let mut picks = [0; CODE_LEN];
    get_random_values(&mut picks);
    relay::room_code(picks)
}

/// Sends the request on to the table for `code`, with the code added to its query.
async fn forward(tables: &ObjectNamespace, request: &Request, code: &str) -> Result<Response> {
    let mut url = request.url()?;
    url.query_pairs_mut().clear().append_pair("code", code);
    let mut init = RequestInit::new();
    init.with_headers(request.headers().clone());
    let request = Request::new_with_init(url.as_str(), &init)?;
    tables
        .id_from_name(code)?
        .get_stub()?
        .fetch_with_request(request)
        .await
}

/// What the relay keeps on each socket, so it survives hibernation.
#[derive(Serialize, Deserialize)]
struct Attachment {
    seat: Seat,
    /// When the socket opened, in milliseconds since 1970.
    opened: u64,
    /// Whether the relay closed it, so its later close event changes nothing.
    closed: bool,
}

/// A socket at the table, with what is kept on it.
struct Socket {
    ws: WebSocket,
    kept: Attachment,
}

impl Socket {
    fn read(ws: WebSocket) -> Option<Socket> {
        let kept = ws.deserialize_attachment().ok()??;
        Some(Socket { ws, kept })
    }

    fn is_open_at(&self, seat: Seat) -> bool {
        !self.kept.closed && self.kept.seat == seat
    }

    fn mark_closed(&mut self) -> Result<()> {
        self.kept.closed = true;
        self.ws.serialize_attachment(&self.kept)
    }
}

/// Carries out `effects` on the open sockets they name.
fn apply(sockets: &mut [Socket], effects: Vec<Effect>) -> Result<()> {
    for effect in effects {
        match effect {
            Effect::Send(seat, text) => {
                if let Some(socket) = sockets.iter().find(|s| s.is_open_at(seat)) {
                    let _ = socket.ws.send_with_str(text);
                }
            }
            Effect::Close(seat, why) => {
                if let Some(socket) = sockets.iter_mut().find(|s| s.is_open_at(seat)) {
                    socket.mark_closed()?;
                    close(&socket.ws, &why);
                }
            }
        }
    }
    Ok(())
}

fn close(ws: &WebSocket, why: &Close) {
    let _ = ws.close(Some(why.code()), Some(why.reason()));
}

/// One table: the host's socket and every friend's.
#[durable_object]
pub struct Table {
    state: State,
}

impl Table {
    fn sockets(&self) -> Vec<Socket> {
        let sockets = self.state.get_websockets().into_iter();
        sockets.filter_map(Socket::read).collect()
    }

    async fn rules(&self, sockets: &[Socket]) -> Result<relay::Table> {
        let next_friend = self.state.storage().get(NEXT_FRIEND).await?;
        let open = sockets.iter().filter(|s| !s.kept.closed);
        Ok(relay::Table::rebuild(
            open.map(|s| s.kept.seat),
            next_friend.unwrap_or(1),
        ))
    }

    /// What happens when the socket `ws` closes from the player's end or fails.
    async fn left(&self, ws: &WebSocket) -> Result<()> {
        let mut sockets = self.sockets();
        let mut rules = self.rules(&sockets).await?;
        let Some(socket) = sockets.iter_mut().find(|s| s.ws == *ws && !s.kept.closed) else {
            return Ok(());
        };
        let effects = rules.closed(socket.kept.seat);
        socket.mark_closed()?;
        apply(&mut sockets, effects)
    }

    fn last_ping(&self, socket: &Socket) -> u64 {
        let state: &ObjectState = self.state.as_raw().unchecked_ref();
        let pong = state.get_websocket_auto_response_timestamp(socket.ws.as_ref());
        pong.map_or(socket.kept.opened, |date| date.get_time() as u64)
    }
}

impl DurableObject for Table {
    #[expect(clippy::expect_used, reason = "both are short constants")]
    fn new(state: State, _env: Env) -> Self {
        let pong = WebSocketRequestResponsePair::new(PING, PONG).expect("ping and pong are text");
        state.set_websocket_auto_response(&pong);
        Table { state }
    }

    async fn fetch(&self, request: Request) -> Result<Response> {
        let url = request.url()?;
        let code = url
            .query_pairs()
            .find_map(|(key, value)| (key == "code").then(|| value.into_owned()))
            .unwrap_or_default();
        let mut sockets = self.sockets();
        let mut rules = self.rules(&sockets).await?;
        let pair = WebSocketPair::new()?;
        let (seat, effects) = match Route::from_path(url.path()) {
            Some(Route::Host) => match rules.open(&code) {
                Err(RoomTaken) => return Response::error("Room taken", 409),
                Ok(effects) => (Seat::Host, effects),
            },
            _ => match rules.join(&code) {
                // Accepted only to deliver the reason: a refused upgrade reaches a browser
                // with no reason at all.
                Err(why) => {
                    pair.server.accept()?;
                    close(&pair.server, &why);
                    return Response::from_websocket(pair.client);
                }
                Ok((number, effects)) => (Seat::Friend(number), effects),
            },
        };
        self.state.accept_web_socket(&pair.server);
        let kept = Attachment {
            seat,
            opened: Date::now().as_millis(),
            closed: false,
        };
        pair.server.serialize_attachment(&kept)?;
        sockets.push(Socket {
            ws: pair.server,
            kept,
        });
        let storage = self.state.storage();
        storage.put(NEXT_FRIEND, rules.next_friend()).await?;
        apply(&mut sockets, effects)?;
        storage.set_alarm(MAX_SILENCE).await?;
        Response::from_websocket(pair.client)
    }

    async fn websocket_message(
        &self,
        ws: WebSocket,
        message: WebSocketIncomingMessage,
    ) -> Result<()> {
        let mut sockets = self.sockets();
        let mut rules = self.rules(&sockets).await?;
        let Some(from) = sockets.iter().find(|s| s.ws == ws && !s.kept.closed) else {
            return Ok(());
        };
        let effects = match message {
            WebSocketIncomingMessage::String(text) => rules.text(from.kept.seat, &text),
            WebSocketIncomingMessage::Binary(_) => rules.binary(from.kept.seat),
        };
        apply(&mut sockets, effects)
    }

    async fn websocket_close(
        &self,
        ws: WebSocket,
        code: usize,
        reason: String,
        _was_clean: bool,
    ) -> Result<()> {
        self.left(&ws).await?;
        let _ = ws.close(u16::try_from(code).ok(), Some(reason));
        Ok(())
    }

    async fn websocket_error(&self, ws: WebSocket, _error: worker::Error) -> Result<()> {
        self.left(&ws).await
    }

    async fn alarm(&self) -> Result<Response> {
        let now = Date::now().as_millis();
        let mut sockets = self.sockets();
        let mut rules = self.rules(&sockets).await?;
        for index in 0..sockets.len() {
            let Some(socket) = sockets.get(index) else {
                break;
            };
            let since_ping = Duration::from_millis(now.saturating_sub(self.last_ping(socket)));
            if !socket.kept.closed && relay::is_timed_out(since_ping) {
                let effects = rules.timed_out(socket.kept.seat);
                apply(&mut sockets, effects)?;
            }
        }
        if !self.state.get_websockets().is_empty() {
            self.state.storage().set_alarm(MAX_SILENCE).await?;
        }
        Response::empty()
    }
}
