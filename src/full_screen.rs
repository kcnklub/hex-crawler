//! The full screen button of the browser build: what the browser allows right now, where the
//! button goes and what a click on it does. The desktop game never shows it.

use macroquad::math::{Rect, Vec2};

use crate::hud::HudLayout;

/// What an iPhone player can do instead, for the menu's notice.
pub const HOME_SCREEN_HINT: &str = "For full screen, tap Share, then Add to Home Screen.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullScreen {
    Off,
    On,
    /// The browser refuses full screen, but opens the game without its bars from the home
    /// screen, as on an iPhone.
    HomeScreenOnly,
}

impl FullScreen {
    /// Asked every frame, because the player can also leave with Esc or a swipe. `None` when
    /// there is nothing to offer.
    pub fn now() -> Option<FullScreen> {
        FullScreen::from_code(browser::hex_full_screen())
    }

    /// The numbers web/index.html answers with.
    fn from_code(code: u32) -> Option<FullScreen> {
        match code {
            1 => Some(FullScreen::Off),
            2 => Some(FullScreen::On),
            3 => Some(FullScreen::HomeScreenOnly),
            _ => None,
        }
    }

    /// Browsers allow this only just after a click or a tap.
    pub fn toggle(self) {
        match self {
            FullScreen::Off => macroquad::window::set_fullscreen(true),
            FullScreen::On => macroquad::window::set_fullscreen(false),
            FullScreen::HomeScreenOnly => {}
        }
    }
}

/// Wide enough for a finger at any window size.
const BUTTON_PX: f32 = 44.0;
const MARGIN_PX: f32 = 12.0;

/// The title screen's top right corner.
pub fn title_button(screen: Vec2) -> Rect {
    Rect::new(
        screen.x - MARGIN_PX - BUTTON_PX,
        MARGIN_PX,
        BUTTON_PX,
        BUTTON_PX,
    )
}

/// Over the board, above the log tab. `None` while the open log covers that spot.
pub fn play_button(hud: &HudLayout) -> Option<Rect> {
    let tab = hud.log_tab;
    hud.log.is_none().then(|| {
        Rect::new(
            tab.right() - BUTTON_PX,
            tab.y - MARGIN_PX - BUTTON_PX,
            BUTTON_PX,
            BUTTON_PX,
        )
    })
}

#[cfg(target_arch = "wasm32")]
mod browser {
    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        pub safe fn hex_full_screen() -> u32;
    }

    /// Checked against web/index.html's version by miniquad's loader.
    #[unsafe(no_mangle)]
    pub extern "C" fn hex_full_screen_crate_version() -> u32 {
        1
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod browser {
    pub fn hex_full_screen() -> u32 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu::MenuLayout;
    use macroquad::math::vec2;

    /// Phones both ways up, a tablet and desktops.
    const SIZES: [(f32, f32); 6] = [
        (390.0, 664.0),
        (844.0, 390.0),
        (667.0, 320.0),
        (820.0, 1106.0),
        (1280.0, 800.0),
        (2560.0, 1440.0),
    ];

    #[test]
    fn the_play_button_is_on_the_board_and_covers_no_hud_part() {
        for (w, h) in SIZES {
            let hud = HudLayout::new(vec2(w, h), false);
            let button = play_button(&hud).unwrap();
            let stage = hud.canvas().stage;
            assert!(button.y >= stage.y && button.bottom() <= stage.bottom());
            assert!(button.x >= stage.x && button.right() <= stage.right());
            for part in [hud.log_tab, hud.help, hud.feed] {
                assert!(!button.overlaps(&part), "{w}x{h}");
            }
        }
    }

    #[test]
    fn the_open_log_hides_the_play_button() {
        assert_eq!(play_button(&HudLayout::new(vec2(844.0, 390.0), true)), None);
    }

    #[test]
    fn the_title_button_covers_no_menu_button() {
        for (w, h) in SIZES {
            let menu = MenuLayout::new(vec2(w, h), false);
            let button = title_button(vec2(w, h));
            for at in [
                button.center(),
                button.point(),
                vec2(button.x, button.bottom()),
            ] {
                assert_eq!(menu.hit(at), None, "{w}x{h}");
            }
        }
    }
}
