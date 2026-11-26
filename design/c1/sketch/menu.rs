//! The pre-game menu and the lobby: layout rects and text-field editing. Pure, like hud.rs:
//! no drawing, no device reads. render.rs draws from these rects and main.rs feeds keys and
//! clicks in, so drawing and hit-testing can't disagree.
//!
//!   HEX CRAWLER
//!   Name   [ Kyle            ]
//!   [ Play alone ]   [ Host a game ]
//!   Join   [ 100.101.4.7      ]  [ Join ]
//!   <notice: "Lost connection to Kyle">
//!
//! Lobby (drawn from session::Lobby):
//!   Kyle's table              Friends join at 192.168.1.20:47474 (or your Tailscale IP)
//!   1. Kyle (host, you)
//!   2. Alice
//!   Explorers are dealt in this order.
//!   [ Start ]                 joiners see: Waiting for Kyle to start

use macroquad::math::{Rect, Vec2};

use crate::session::Ended;
use crate::table::PlayerName;

/// What the menu hands main.rs. main.rs turns it into a `Session`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Alone(PlayerName),
    Host(PlayerName),
    /// The Join box text, unparsed; `Session::join` parses it.
    Join(PlayerName, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuHit {
    Field(Field),
    Alone,
    Host,
    Join,
}

/// Kept for the whole run, so the name and the last address survive a return to the menu.
pub struct Menu {
    name: String,
    address: String,
    focus: Field,
    /// One line under the buttons: why we came back, or what's missing.
    notice: Option<String>,
}

impl Menu {
    /// Focus starts on the Join box: the common case is a friend pasting an IP.
    pub fn new(name: PlayerName) -> Menu {
        todo!()
    }

    pub fn name(&self) -> &str { &self.name }
    pub fn address(&self) -> &str { &self.address }
    pub fn focus(&self) -> Field { self.focus }
    pub fn notice_text(&self) -> Option<&str> { self.notice.as_deref() }

    /// Printable chars go into the focused box; the name box stops at MAX_NAME_LEN.
    pub fn type_char(&mut self, c: char) { todo!() }
    pub fn backspace(&mut self) { todo!() }
    /// First line of the clipboard, trimmed, into the focused box.
    pub fn paste(&mut self, text: &str) { todo!() }

    /// Enter: joins when the Join box has text, otherwise nothing.
    pub fn enter(&mut self) -> Option<Choice> { todo!() }

    /// A box takes focus; a button is a choice once the name parses (else the notice says
    /// "Type a name first"). Join with an empty box says "Type the host's address".
    pub fn click(&mut self, hit: MenuHit) -> Option<Choice> { todo!() }

    pub fn notice(&mut self, text: String) { self.notice = Some(text); }

    pub fn ended(&mut self, ended: Ended) {
        self.notice = match ended {
            Ended::Left => None,
            Ended::Dropped(why) => Some(why),
        };
    }
}

pub struct MenuLayout {
    pub scale: f32,
    pub title: Vec2,
    pub name_box: Rect,
    pub alone: Rect,
    pub host: Rect,
    pub address_box: Rect,
    pub join: Rect,
    pub notice: Vec2,
}

impl MenuLayout {
    /// Same scale rule as `HudLayout::new`, centred.
    pub fn new(screen: Vec2) -> MenuLayout { todo!() }
    pub fn hit(&self, mouse: Vec2) -> Option<MenuHit> { todo!() }
}

pub struct LobbyLayout {
    pub scale: f32,
    pub title: Vec2,
    pub address: Vec2,
    /// Baseline of player row `i` is `first_row + i * row_step`.
    pub first_row: Vec2,
    pub row_step: f32,
    pub start: Rect,
}

impl LobbyLayout {
    pub fn new(screen: Vec2) -> LobbyLayout { todo!() }
}

#[cfg(test)]
mod tests {
    // - typing goes to the focused box; clicking a box moves focus
    // - name box refuses the 17th char; backspace on empty is a no-op
    // - paste "  10.0.0.5:47474\nx" puts "10.0.0.5:47474" in the box
    // - Host with a blank name -> None plus a notice; with a name -> Choice::Host
    // - Enter with an address -> Choice::Join(name, address)
    // - every MenuLayout rect is on screen and none overlap, at the HUD's six test sizes
}
