//! src/menu.rs. Menu and lobby screens in the existing immediate-mode draw_text style. Drawing
//! is thin; every decision is a pure function over a TextField or a Launch, so the tests need
//! no window.

use crate::net::{Lobby, Session};
use crate::rng::Rng;

/// A single-line text box. Pure state; macroquad input is read once per frame by the caller
/// and handed in.
pub struct TextField {
    text: String,
    max_len: usize,
}

pub struct FieldInput<'a> {
    pub typed: &'a [char],         // from macroquad get_char_pressed() drained
    pub backspaces: usize,         // Backspace presses (held-key repeat counted by the caller)
    pub paste: Option<String>,     // Ctrl+V via miniquad clipboard; first line only, trimmed
}

impl TextField {
    pub fn new(initial: &str, max_len: usize) -> TextField { todo!() }
    pub fn apply(&mut self, input: FieldInput<'_>) { todo!("drop control chars; cap at max_len") }
    pub fn text(&self) -> &str { &self.text }
}

pub enum Launch {
    Menu,
    Solo,
    Host,
    Join { address: String },
}

impl Launch {
    /// `host`, `solo`, `join <address>`; anything else is the menu.
    pub fn from_args(args: impl Iterator<Item = String>) -> Launch { todo!() }
}

pub enum LobbyClick { Start, Leave }

pub struct Menu { /* name: TextField, address: TextField, notice: Option<String>, launch */ }

impl Menu {
    pub fn new(launch: Launch) -> Menu { todo!() }
    /// For the CLI shortcut: builds the Session the launch asked for, once.
    pub fn take_launch_session(&mut self, rng: &mut impl Rng) -> Option<Session> { todo!() }
    /// One frame: input, draw, and Some(session) when Play alone / Host / Join was pressed.
    /// A failed Host (port in use) becomes the notice line, not a panic.
    pub fn frame(&mut self, rng: &mut impl Rng) -> Option<Session> { todo!() }
    pub fn notice(&mut self, text: &str) { todo!("shown under the buttons until the next click") }
}

pub fn draw_connecting(address: &str) { todo!() }
pub fn lobby_frame(lobby: &Lobby<'_>) -> Option<LobbyClick> { todo!("draw list, Start (host), Leave") }

/// "192.168.1.20", "192.168.1.20:7777", "tailnet-host", "[::1]:7777" -> trimmed, not empty,
/// no spaces, optional port in 1..=65535. Returns the cleaned text or a plain-language reason.
pub fn clean_address(text: &str) -> Result<String, &'static str> { todo!() }
