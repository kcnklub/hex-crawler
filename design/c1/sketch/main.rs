//! USAGE FIRST. The caller's view: what main.rs looks like once multiplayer lands.
//!
//! main.rs branches Local / Host / Join exactly once, where a menu choice becomes a
//! `Session`. The frame loop (`play`) is the same for all three. It never calls
//! `game.update`, never touches a socket, never checks who owns an explorer by hand. It asks
//! the session what to show (`screen()`), whether this window may act (`Control::You`), and
//! hands it what the player did (`submit`, `deal`).

// Release builds open no console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ability;
mod assets; // new: every asset embedded in the exe
mod attack;
mod baked;
mod board;
mod deployment;
mod floor;
mod game;
mod hex;
mod hud;
mod lighting;
mod map;
mod menu; // new: menu and lobby layout and text fields, pure
mod net; // new: private to session; sockets, framing, wire messages
mod render;
mod rng;
mod roster;
mod session; // new: the one owner of the Game on this machine
mod table; // new: players, seats, who acts; pure
mod view;
mod walls;

use hud::{ABILITY_KEYS, Aim, Command, HudLayout};
use macroquad::prelude::*;
use menu::{Choice, LobbyLayout, Menu, MenuLayout};
use net::DEFAULT_PORT;
use render::{Art, SKY, Scenery};
use session::{Ended, Play, Screen, Session};
use table::{Control, PlayerName};
use view::{Framing, Look, OrbitCamera};

#[macroquad::main(window_conf)]
async fn main() {
    let seed = seed_from_env(); // HEX_CRAWLER_SEED, else the clock; only a host uses it
    let scenery = Scenery::load().await; // reads assets::*, no file system
    let art = Art::load().await;
    let probe = probe_from_env(); // HEX_CRAWLER_PROBE / FOCUS / LOOK unchanged
    let mut menu = Menu::new(name_from_env()); // HEX_CRAWLER_NAME, else USER/USERNAME
    // Scripted two-process check: HEX_CRAWLER_HOST=<players to wait for> or
    // HEX_CRAWLER_JOIN=<address> skips the menu once.
    let mut quick = quick_start_from_env();
    loop {
        let choice = match quick.take() {
            Some(c) => c,
            None => run_menu(&mut menu).await,
        };
        // The only Local / Host / Join branch in the program.
        let session = match choice {
            Choice::Alone(me) => Session::local(me, seed),
            Choice::Host(me) => match Session::host(me, seed, DEFAULT_PORT) {
                Ok(s) => s,
                Err(e) => {
                    menu.notice(format!("Could not host on port {DEFAULT_PORT}: {e}"));
                    continue;
                }
            },
            Choice::Join(me, address) => Session::join(me, &address),
        };
        // HEX_CRAWLER_STACK stays a host-side screenshot hook: session.edit_game(stack_first_two).
        let ended = play(session, &scenery, &art, probe).await;
        menu.ended(ended); // "Lost connection to Kyle", "Kyle's table refused you: name taken", ...
    }
}

/// One table, from first frame to leaving it. Dropping the session closes its sockets.
async fn play(mut session: Session, scenery: &Scenery, art: &Art, probe: Option<OrbitCamera>) -> Ended {
    let mut camera = probe;
    let mut framed_deal = None;
    let mut last_cursor: Vec2 = mouse_position().into();
    loop {
        // Network in, host's game ticks (enemy delay), network out. Joiners never tick.
        if let Err(ended) = session.tick(get_frame_time()) {
            return ended;
        }
        if is_key_pressed(KeyCode::Escape) {
            return Ended::Left;
        }
        let hud = HudLayout::new(vec2(screen_width(), screen_height()));
        let cursor: Vec2 = mouse_position().into();

        // Read: decide what the player did this frame. `intent` owns nothing from `session`,
        // so the borrow ends before we hand it over.
        let intent = match session.screen() {
            Screen::Connecting(_) => None,
            Screen::Lobby(lobby) => {
                let layout = LobbyLayout::new(hud.screen);
                let clicked = is_mouse_button_pressed(MouseButton::Left)
                    && layout.start.contains(cursor);
                (lobby.control == Control::You && (clicked || is_key_pressed(KeyCode::Enter)))
                    .then_some(Intent::Deal)
            }
            Screen::Play(play) => {
                if framed_deal != Some(play.deal) {
                    camera = probe; // a new deal is a new board: re-frame
                    framed_deal = Some(play.deal);
                }
                let cam = update_camera(&mut camera, play.game, &hud, cursor, last_cursor);
                read_play_intent(&play, &hud, &cam, cursor)
            }
        };
        last_cursor = cursor;
        match intent {
            Some(Intent::Play(c)) => session.submit(c),
            Some(Intent::Deal) => session.deal(),
            None => {}
        }

        // Draw, from the state after this frame's input.
        clear_background(SKY);
        match session.screen() {
            Screen::Connecting(address) => render::draw_connecting(address, &hud),
            Screen::Lobby(lobby) => render::draw_lobby(&lobby, &LobbyLayout::new(hud.screen)),
            Screen::Play(play) => {
                let cam = camera.as_ref().expect("framed during the read pass");
                let framing = Framing::of(&play.game.board);
                let view = cam.view(&framing, hud.canvas());
                let aim = aim_for(&play, &hud, &view, cursor);
                let uses = play.game.uses();
                set_camera(&view);
                render::draw_world(play.game, scenery, cam.target(&framing), &uses, aim.hover(), art, view.eye);
                set_default_camera();
                render::draw_nameplates(play.game, &view, &hud);
                render::draw_hud(&play, &hud, aim, art); // "Waiting for Alice" lives here
                if let Some(label) = aim.label(&uses, play.game) {
                    render::draw_cursor_label(&label, cursor, &hud);
                }
            }
        }
        next_frame().await;
    }
}

enum Intent {
    Play(Command),
    /// Lobby Start, or R after Victory/Defeat. Same operation: deal a new game to the table.
    Deal,
}

/// The ownership gate. Not your explorer's activation (or not your table to restart) means
/// the cursor aims at nothing and no key does anything. The host re-checks the same rule.
fn aim_for(play: &Play, hud: &HudLayout, view: &view::View, cursor: Vec2) -> Aim {
    if play.control != Control::You {
        return Aim::Nothing;
    }
    let uses = play.game.uses();
    let held = ABILITY_KEYS.iter().position(|&(key, _)| is_key_down(key));
    Aim::resolve(cursor, hud, view, play.game, &uses, held)
}

fn read_play_intent(play: &Play, hud: &HudLayout, cam: &OrbitCamera, cursor: Vec2) -> Option<Intent> {
    if play.control != Control::You {
        return None;
    }
    if matches!(play.game.phase, game::Phase::Victory | game::Phase::Defeat) {
        // Only the host is ever `You` here, so a joiner's R does nothing.
        return is_key_pressed(KeyCode::R).then_some(Intent::Deal);
    }
    let framing = Framing::of(&play.game.board);
    let view = cam.view(&framing, hud.canvas());
    read_keyboard_command(play.game)
        .or_else(|| {
            is_mouse_button_pressed(MouseButton::Left)
                .then(|| aim_for(play, hud, &view, cursor).click())
                .flatten()
        })
        .map(Intent::Play)
}

/// Menu screen until the player picks Play alone / Host / Join. Device reads only; the
/// decisions live in `Menu`.
async fn run_menu(menu: &mut Menu) -> Choice {
    loop {
        let layout = MenuLayout::new(vec2(screen_width(), screen_height()));
        while let Some(c) = get_char_pressed() {
            menu.type_char(c);
        }
        if is_key_pressed(KeyCode::Backspace) {
            menu.backspace();
        }
        let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
        if ctrl && is_key_pressed(KeyCode::V) {
            if let Some(text) = macroquad::miniquad::window::clipboard_get() {
                menu.paste(&text);
            }
        }
        let cursor: Vec2 = mouse_position().into();
        let choice = if is_key_pressed(KeyCode::Enter) {
            menu.enter()
        } else if is_mouse_button_pressed(MouseButton::Left) {
            layout.hit(cursor).and_then(|hit| menu.click(hit))
        } else {
            None
        };
        clear_background(SKY);
        render::draw_menu(menu, &layout, layout.hit(cursor));
        if let Some(c) = choice {
            return c;
        }
        next_frame().await;
    }
}

// Unchanged or lightly moved helpers, signatures only.
fn window_conf() -> Conf { todo!() }
fn seed_from_env() -> u64 { todo!() }
fn probe_from_env() -> Option<OrbitCamera> { todo!() }
fn name_from_env() -> PlayerName { todo!("HEX_CRAWLER_NAME, else PlayerName::from_env()") }
fn quick_start_from_env() -> Option<Choice> { todo!("HEX_CRAWLER_HOST / HEX_CRAWLER_JOIN; HEX_CRAWLER_PICKCHECK or _PROBE -> Choice::Alone, so screenshot and smoke hooks skip the menu") }
fn update_camera(camera: &mut Option<OrbitCamera>, game: &game::Game, hud: &HudLayout, cursor: Vec2, last: Vec2) -> OrbitCamera { todo!("today's Home / apply / P-look code") }
fn read_keyboard_command(game: &game::Game) -> Option<Command> { todo!("unchanged") }
