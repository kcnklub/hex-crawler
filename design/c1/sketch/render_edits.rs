//! render.rs changes. Still no decisions: every string below is picked from `Play::control`,
//! which `table::controller` decided.

use crate::hud::{Aim, HudLayout};
use crate::menu::{LobbyLayout, Menu, MenuHit, MenuLayout};
use crate::session::{Lobby, Play};
use crate::table::Control;

/// Was `draw_hud(game, hud, aim, art)`. Takes the whole `Play` so the tray, panel, and
/// banner can name who the table is waiting for.
pub fn draw_hud(play: &Play, hud: &HudLayout, aim: Aim, art: &Art) {
    // draw_initiative(play.game, ..): portrait cards of explorers you play get a small
    //   "you" tag under the label; others show nothing new (owner names live in the panel).
    // draw_side_panel(play, ..): status line
    //   ExplorerActivation, You         -> "Janus Draik 1's activation"         (unchanged)
    //   ExplorerActivation, Waiting(p)  -> "Janus Draik 1's activation (Alice)"
    //   Victory/Defeat, You             -> "VICTORY! Press R to play again"     (unchanged)
    //   Victory/Defeat, Waiting(host)   -> "VICTORY! Waiting for Kyle to deal again"
    // draw_controls(play, ..): dice drawn as today on every window, so everyone watches the
    //   roll. Control::You -> End Activation button as today. Waiting(p) -> no button;
    //   "Waiting for Alice" drawn in the button's rect, and the first help line reads
    //   "Alice is playing Janus Draik 1."
    // draw_banner(play, ..): second line from the same rule as the panel status.
    todo!()
}

/// One centred line: "Connecting to 100.101.4.7:47474...". Esc returns to the menu.
pub fn draw_connecting(address: &str, hud: &HudLayout) { todo!() }

/// Player list in join order with "(host)" and "(you)"; the address line on the host only;
/// Start button when `lobby.control == Control::You`, else "Waiting for <host> to start".
pub fn draw_lobby(lobby: &Lobby, layout: &LobbyLayout) { todo!() }

/// Boxes, focus caret, buttons lit under `hover`, notice line.
pub fn draw_menu(menu: &Menu, layout: &MenuLayout, hover: Option<MenuHit>) { todo!() }

/// The one place the status strings come from, shared by the panel, the tray, and the
/// banner, so they can't drift apart.
fn waiting_line(play: &Play) -> Option<String> {
    match play.control {
        Control::Waiting(p) => Some(format!("Waiting for {}", p.as_str())),
        Control::You | Control::Nobody => None,
    }
}

// `const LABELS` is deleted: Art::load walks assets::EXPLORERS.
