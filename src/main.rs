//! Opens the window and runs the frame loops: the menu, then one table at a time. Reads
//! keyboard and mouse, passes them to `Menu`, `Session` and `hud::Aim`, and calls render.rs to
//! draw. Makes no rules decisions. Also sets up the crash log and the `HEX_CRAWLER_*` hooks for
//! screenshots and smoke tests.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ability;
mod assets;
mod attack;
mod baked;
mod board;
mod deployment;
mod drone;
mod enemy;
mod enemy_sheet;
mod enemy_turn;
mod floor;
mod game;
mod hex;
mod hud;
mod lighting;
mod map;
mod menu;
mod negavolt;
mod net;
mod render;
mod rng;
mod roster;
mod session;
mod sky;
mod table;
mod ur_ghul;
mod view;
mod walls;

use game::{DESTINY_DICE, DieRef, Game, Phase};
use hud::{ABILITY_KEYS, Aim, Command, HudLayout, LogScroll};
use macroquad::prelude::*;
use menu::{
    Choice, Field, LobbyLayout, Menu, MenuHit, MenuLayout, MenuScreen, PartyPick, PickFor,
    SelectLayout, Start, default_name, parse_args,
};
use net::DEFAULT_PORT;
use render::{
    Art, Fonts, SKY, Scenery, draw_backdrop, draw_connecting, draw_cursor_label, draw_hud,
    draw_lobby, draw_menu, draw_nameplates, draw_select, draw_world,
};
use roster::{MAX_ACTION_DICE, Party, ROSTER};
use session::{Ended, MacroRng, Screen, Session};
use table::Control;
use view::{CameraInput, Framing, OrbitCamera, TurnCamera};

/// `HEX_CRAWLER_WINDOW=<w>x<h>` opens the window at that size, so a screenshot shows a small
/// window.
fn window_conf() -> Conf {
    let (window_width, window_height) = std::env::var("HEX_CRAWLER_WINDOW")
        .ok()
        .map(|s| parse_pair(&s, 'x').expect("HEX_CRAWLER_WINDOW=<w>x<h>"))
        .map_or((1280, 800), |(w, h)| (w as i32, h as i32));
    Conf {
        window_title: "Hex Crawler".into(),
        window_width,
        window_height,
        sample_count: 4,
        ..Default::default()
    }
}

/// Right-drag orbits, middle-drag pans, wheel zooms, arrows orbit, WASD pans, `-`/`=` zoom.
/// Pure device reads, no policy.
fn read_camera_input(cursor: Vec2, last_cursor: Vec2) -> CameraInput {
    let axis =
        |neg: KeyCode, pos: KeyCode| is_key_down(pos) as i8 as f32 - is_key_down(neg) as i8 as f32;
    let drag = |button| {
        if is_mouse_button_down(button) {
            cursor - last_cursor
        } else {
            Vec2::ZERO
        }
    };
    CameraInput {
        cursor,
        orbit_drag_px: drag(MouseButton::Right),
        pan_drag_px: drag(MouseButton::Middle),
        key_orbit: vec2(
            axis(KeyCode::Left, KeyCode::Right),
            axis(KeyCode::Up, KeyCode::Down),
        ),
        wheel: mouse_wheel().1,
        key_zoom: axis(KeyCode::Minus, KeyCode::Equal),
        key_pan: vec2(axis(KeyCode::A, KeyCode::D), axis(KeyCode::W, KeyCode::S)),
    }
}

/// `HEX_CRAWLER_PROBE="yaw,pitch,zoom"` (degrees, degrees, magnification) pins the camera so a
/// screenshot shows a known pose; synthetic input cannot reach the window to orbit it.
fn parse_probe(s: &str) -> Option<OrbitCamera> {
    let v: Vec<f32> = s
        .split(',')
        .map(|p| p.trim().parse().ok())
        .collect::<Option<_>>()?;
    let [yaw, pitch, zoom] = v[..] else {
        return None;
    };
    Some(OrbitCamera::posed(
        yaw.to_radians(),
        pitch.to_radians(),
        zoom,
    ))
}

/// Two numbers split by `sep`, such as "700x500" or "640,400".
fn parse_pair(s: &str, sep: char) -> Option<(f32, f32)> {
    let (a, b) = s.split_once(sep)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// `HEX_CRAWLER_CURSOR=x,y` puts the cursor there on every screen, so a screenshot shows a
/// hover.
fn cursor_hook() -> Option<Vec2> {
    let at = std::env::var("HEX_CRAWLER_CURSOR").ok()?;
    let (x, y) = parse_pair(&at, ',').expect("HEX_CRAWLER_CURSOR=x,y");
    Some(vec2(x, y))
}

fn cursor() -> Vec2 {
    cursor_hook().unwrap_or_else(|| mouse_position().into())
}

/// `HEX_CRAWLER_AIM`: the pixel of the first unit the selected die can attack, so a screenshot
/// shows the aimed ability row and the cursor label.
fn aim_hook(game: &Game, view: &view::View, uses: &[game::AbilityUse]) -> Option<Vec2> {
    std::env::var_os("HEX_CRAWLER_AIM")?;
    let abilities = game.active_loadout()?.abilities();
    let id = uses.iter().find_map(|u| match u.target {
        ability::Target::Unit(id)
            if matches!(abilities[u.ability].effect, ability::Effect::Attack(_)) =>
        {
            Some(id)
        }
        _ => None,
    })?;
    let p = view::placements(game).into_iter().find(|p| p.id == id)?;
    view.project(p.base + vec3(0.0, 0.6 * view::card_height(p.radius), 0.0))
}

fn parse_seed(s: &str) -> Option<u64> {
    s.trim().parse().ok()
}

/// Keyboard shortcuts exist only on the explorer's activation, like the dice they drive.
fn read_keyboard_command(game: &Game) -> Option<Command> {
    if !matches!(game.phase, Phase::ExplorerActivation { .. }) {
        return None;
    }
    if is_key_pressed(KeyCode::Space) {
        return Some(Command::EndActivation);
    }
    let die_keys: [KeyCode; MAX_ACTION_DICE] =
        [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4];
    let destiny_keys: [KeyCode; DESTINY_DICE] = [
        KeyCode::Key5,
        KeyCode::Key6,
        KeyCode::Key7,
        KeyCode::Key8,
        KeyCode::Key9,
    ];
    let own = die_keys
        .into_iter()
        .position(is_key_pressed)
        .map(DieRef::Own);
    let destiny = destiny_keys
        .into_iter()
        .position(is_key_pressed)
        .map(DieRef::Destiny);
    own.or(destiny).map(Command::SelectDie)
}

/// A release build on Windows has no console, so without this file a crash leaves no trace.
#[cfg(not(debug_assertions))]
fn write_panics_beside_exe() {
    let print = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log = std::env::current_exe()
            .ok()
            .and_then(|exe| Some(exe.parent()?.join("hex-crawler-crash.log")));
        if let Some(log) = log {
            let backtrace = std::backtrace::Backtrace::force_capture();
            let version = env!("CARGO_PKG_VERSION");
            let report = format!("hex-crawler {version}\n{info}\n\n{backtrace}\n");
            let _ = std::fs::write(log, report);
        }
        print(info);
    }));
}

/// Not `#[macroquad::main]`, so the crash log is set up before the window opens.
fn main() {
    #[cfg(not(debug_assertions))]
    write_panics_beside_exe();
    macroquad::Window::from_config(window_conf(), play());
}

async fn play() {
    let scenery = Scenery::load();
    let art = Art::load();
    let fonts = Fonts::load();
    // Seeds the select screen's random fill; a table reseeds when it opens.
    macroquad::rand::srand(clock());
    let probe = std::env::var("HEX_CRAWLER_PROBE")
        .ok()
        .map(|s| parse_probe(&s).expect("HEX_CRAWLER_PROBE=yaw,pitch,zoom"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args = parse_args(&args).unwrap_or_else(|usage| {
        eprintln!("{usage}");
        std::process::exit(2);
    });
    let login = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .ok();
    let mut menu = Menu::new(&args.name.unwrap_or_else(|| default_name(login)));
    let me = menu.name().to_string();
    // The screenshot and smoke-test hooks look at a solo game, so they skip the menu.
    let solo_hooks = [
        "HEX_CRAWLER_AIM",
        "HEX_CRAWLER_DIE",
        "HEX_CRAWLER_HELP",
        "HEX_CRAWLER_HOVER",
        "HEX_CRAWLER_LOG_FOLD",
        "HEX_CRAWLER_LOG_SCROLL",
        "HEX_CRAWLER_PICKCHECK",
        "HEX_CRAWLER_PROBE",
        "HEX_CRAWLER_ROUNDS",
        "HEX_CRAWLER_SHOT",
        "HEX_CRAWLER_STACK",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some());
    let screen_hook = std::env::var("HEX_CRAWLER_SCREEN").ok();
    let mut start = match (args.start, screen_hook.as_deref()) {
        (Some(Start::Host), _) => Some(Choice::Host(me, Party::Random)),
        (Some(Start::Join(address)), _) => Some(Choice::Join(me, address)),
        (None, Some("menu")) => None,
        (None, Some("select")) => {
            menu.open_select(sample_pick(), PickFor::Alone);
            None
        }
        (None, Some("lobby")) => Some(Choice::Host(me, Party::Random)),
        (None, Some(_)) => panic!("HEX_CRAWLER_SCREEN=menu|select|lobby"),
        (None, None) => solo_hooks.then_some(Choice::Alone(me, Party::Random)),
    };
    // The lobby shot hosts on a free port, so it never fails on a port in use.
    let port = match screen_hook.as_deref() {
        Some("lobby") => 0,
        _ => DEFAULT_PORT,
    };
    let menu_shot = screen_hook
        .is_some()
        .then(|| std::env::var("HEX_CRAWLER_SHOT").ok())
        .flatten();
    loop {
        let choice = match start.take() {
            Some(choice) => choice,
            None => run_menu(&mut menu, &scenery, &art, &fonts, menu_shot.as_deref()).await,
        };
        let mut session = match choice {
            Choice::Alone(me, party) => Session::local(me, party, seed()),
            Choice::Host(me, party) => match Session::host(me, party, seed(), port) {
                Ok(session) => session,
                Err(error) => {
                    menu.set_notice(format!("Could not host on port {port}: {error}"));
                    continue;
                }
            },
            Choice::Join(me, address) => Session::join(me, &address),
        };
        if let Some(game) = session.solo_game_mut() {
            if std::env::var("HEX_CRAWLER_STACK").is_ok() {
                stack_first_two(game);
            }
            if std::env::var("HEX_CRAWLER_AIM").is_ok() {
                enemy_two_hexes_away(game);
            }
        }
        if let Ok(rounds) = std::env::var("HEX_CRAWLER_ROUNDS") {
            play_rounds(
                &mut session,
                rounds.trim().parse().expect("HEX_CRAWLER_ROUNDS=<n>"),
            );
        }
        if let Some(why) = run_table(session, &scenery, &art, &fonts, probe).await {
            menu.set_notice(why);
        }
    }
}

fn clock() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// `HEX_CRAWLER_SCREEN=select`: two explorers picked and the second shown, so the seats, the
/// numbers and the detail all show.
fn sample_pick() -> PartyPick {
    let mut pick = PartyPick::default();
    for c in &ROSTER.characters()[..2] {
        pick.toggle(c);
    }
    pick
}

/// `HEX_CRAWLER_SEED`, else the clock. Only a host rolls dice, so only a host uses it.
fn seed() -> u64 {
    let seed = std::env::var("HEX_CRAWLER_SEED")
        .ok()
        .map(|s| parse_seed(&s).expect("HEX_CRAWLER_SEED=<u64>"))
        .unwrap_or_else(clock);
    eprintln!("seed {seed}");
    seed
}

/// Screenshot hook: put the second explorer on the first one's hex.
fn stack_first_two(game: &mut Game) {
    let explorers: Vec<usize> = (0..game.units.len())
        .filter(|&i| view::is_explorer(game, game.units[i].id))
        .collect();
    game.units[explorers[1]].pos = game.units[explorers[0]].pos;
}

/// `HEX_CRAWLER_ROUNDS=<n>`: end every explorer activation at once and let the enemies act
/// until round n + 1 starts, so the log fills before a screenshot.
fn play_rounds(session: &mut Session, rounds: u32) {
    for _ in 0..100_000 {
        let Screen::Play(play) = session.screen() else {
            return;
        };
        let game = &play.deal.game;
        if game.round.number > rounds || matches!(game.phase, Phase::Victory | Phase::Defeat) {
            return;
        }
        if matches!(game.phase, Phase::ExplorerActivation { .. }) {
            session.submit(Command::EndActivation);
        }
        let _ = session.tick(0.25);
    }
}

/// Screenshot hook: put the first enemy two hexes from the active explorer, in its sight, so
/// it has something to attack.
fn enemy_two_hexes_away(game: &mut Game) {
    let Some(from) = game
        .active_unit()
        .and_then(|id| game.unit(id))
        .map(|u| u.pos)
    else {
        return;
    };
    let taken: Vec<_> = game.units.iter().map(|u| u.pos).collect();
    let spot = game.board.cells().map(|(h, _)| h).find(|&h| {
        from.distance(h) == 2
            && game.board.terrain(h) == Some(board::Terrain::Open)
            && game.board.has_line_of_sight(from, h)
            && !taken.contains(&h)
    });
    let enemy = game
        .units
        .iter()
        .position(|u| !view::is_explorer(game, u.id));
    if let (Some(spot), Some(i)) = (spot, enemy) {
        game.units[i].pos = spot;
    }
}

/// The camera a new deal starts with: the probe pose, aimed at the explorers when
/// `HEX_CRAWLER_FOCUS` is set. `None` frames the board on the first frame, when the live size
/// is known.
fn probe_camera(probe: Option<OrbitCamera>, game: &Game) -> Option<OrbitCamera> {
    let mut cam = probe?;
    if std::env::var("HEX_CRAWLER_FOCUS").is_ok() {
        let at = view::placements(game)
            .iter()
            .filter(|p| view::is_explorer(game, p.id))
            .map(|p| p.base)
            .fold((Vec3::ZERO, 0.0), |(sum, n), b| (sum + b, n + 1.0));
        cam.focus(&Framing::of(&game.board), at.0 / at.1);
    }
    Some(cam)
}

/// Smoke test for release builds: print what a click on each unit's card hits, then quit.
fn pick_check(game: &Game, view: &view::View) -> ! {
    for p in view::placements(game) {
        let at = p.base + vec3(0.0, 0.6 * view::card_height(p.radius), 0.0);
        let hit = view.project(at).and_then(|px| view.pick(px, game));
        eprintln!("pickcheck unit {} -> {:?}", p.id, hit);
    }
    std::process::exit(0);
}

/// Play frames drawn before `HEX_CRAWLER_SHOT` saves one, so the capture is not the start-up
/// frame.
const SHOT_FRAME: u32 = 10;

/// `HEX_CRAWLER_SHOT=<path.png>`: save the screen as drawn so far, HUD included, then quit.
fn save_shot(path: &str) -> ! {
    let mut image = get_screen_data();
    // The window ignores the alpha that see-through panels leave behind; the PNG must too.
    image.bytes.chunks_mut(4).for_each(|px| px[3] = 255);
    image.export_png(path);
    std::process::exit(0);
}

/// The menu until the player opens a table. Device reads only; `Menu` decides. `shot` saves
/// the screen after `SHOT_FRAME` frames and quits.
async fn run_menu(
    menu: &mut Menu,
    scenery: &Scenery,
    art: &Art,
    fonts: &Fonts,
    shot: Option<&str>,
) -> Choice {
    menu.pick_teaser(&mut MacroRng);
    let mut frames = 0;
    loop {
        let screen = vec2(screen_width(), screen_height());
        let cursor = cursor();
        let enter = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        let clicked = is_mouse_button_pressed(MouseButton::Left);
        clear_background(SKY);
        draw_backdrop(scenery, screen);
        let choice = match menu.screen() {
            MenuScreen::Title => title_frame(menu, screen, cursor, enter, clicked, art, fonts),
            MenuScreen::Select { .. } => {
                select_frame(menu, screen, cursor, enter, clicked, art, fonts)
            }
        };
        frames += 1;
        if let Some(path) = shot
            && frames == SHOT_FRAME
        {
            save_shot(path);
        }
        next_frame().await;
        if let Some(choice) = choice {
            return choice;
        }
    }
}

fn title_frame(
    menu: &mut Menu,
    screen: Vec2,
    cursor: Vec2,
    enter: bool,
    clicked: bool,
    art: &Art,
    fonts: &Fonts,
) -> Option<Choice> {
    let layout = MenuLayout::new(screen);
    let ctrl = is_key_down(KeyCode::LeftControl) || is_key_down(KeyCode::RightControl);
    while let Some(c) = get_char_pressed() {
        if !ctrl {
            menu.type_char(c);
        }
    }
    if ctrl
        && is_key_pressed(KeyCode::V)
        && let Some(text) = macroquad::miniquad::window::clipboard_get()
    {
        menu.paste(&text);
    }
    if is_key_pressed(KeyCode::Backspace) {
        menu.backspace();
    }
    if is_key_pressed(KeyCode::Tab) {
        let other = match menu.focus() {
            Field::Name => Field::Address,
            Field::Address => Field::Name,
        };
        menu.click(MenuHit::Field(other));
    }
    let hover = layout.hit(cursor);
    let choice = if enter {
        menu.enter()
    } else if clicked {
        hover.and_then(|hit| menu.click(hit))
    } else {
        None
    };
    if matches!(menu.screen(), MenuScreen::Title) {
        draw_menu(menu, &layout, hover, art, fonts);
    }
    choice
}

fn select_frame(
    menu: &mut Menu,
    screen: Vec2,
    cursor: Vec2,
    enter: bool,
    clicked: bool,
    art: &Art,
    fonts: &Fonts,
) -> Option<Choice> {
    let layout = SelectLayout::new(screen);
    while get_char_pressed().is_some() {}
    let hover = layout.hit(cursor);
    let choice = if is_key_pressed(KeyCode::Escape) {
        menu.back();
        None
    } else if enter {
        menu.select_click(menu::SelectHit::Begin, &mut MacroRng)
    } else if clicked {
        hover.and_then(|hit| menu.select_click(hit, &mut MacroRng))
    } else {
        None
    };
    if let MenuScreen::Select { pick, .. } = menu.screen() {
        draw_select(pick, menu.notice(), &layout, hover, art, fonts);
    }
    choice
}

/// One table, from its first frame until Esc (`None`) or the host's table ending for this
/// joiner (`Some(why)`). Dropping the session closes its connections.
async fn run_table(
    mut session: Session,
    scenery: &Scenery,
    art: &Art,
    fonts: &Fonts,
    probe: Option<OrbitCamera>,
) -> Option<String> {
    let pickcheck = std::env::var("HEX_CRAWLER_PICKCHECK").is_ok();
    let shot = std::env::var("HEX_CRAWLER_SHOT").ok();
    // `HEX_CRAWLER_HOVER=<n>`: the n-th initiative card shown, from 0, counts as hovered.
    let hover_hook: Option<usize> = std::env::var("HEX_CRAWLER_HOVER")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_HOVER=<n>"));
    // `HEX_CRAWLER_DIE=<n>`: select own die n, from 0, on the first play frame.
    let die_hook: Option<usize> = std::env::var("HEX_CRAWLER_DIE")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_DIE=<n>"));
    // `HEX_CRAWLER_LOG_SCROLL=<n>`: scroll the log up n rows once it has been drawn.
    let log_hook: Option<i32> = std::env::var("HEX_CRAWLER_LOG_SCROLL")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_LOG_SCROLL=<n>"));
    // `HEX_CRAWLER_HELP`: the controls show as if the help key were held.
    let help_hook = std::env::var_os("HEX_CRAWLER_HELP").is_some();
    let mut log_open = std::env::var_os("HEX_CRAWLER_LOG_FOLD").is_none();
    let mut play_frames = 0;
    let mut lobby_frames = 0;
    let mut camera = None;
    let mut turns = TurnCamera::default();
    let mut log = LogScroll::default();
    let mut framed_deal = None;
    let mut last_cursor = cursor();
    loop {
        if let Err(Ended(why)) = session.tick(get_frame_time()) {
            return Some(why);
        }
        if is_key_pressed(KeyCode::Escape) {
            return None;
        }
        let mut cursor = cursor();
        let clicked = is_mouse_button_pressed(MouseButton::Left);
        let tab = HudLayout::new(vec2(screen_width(), screen_height()), log_open).log_tab;
        if is_key_pressed(KeyCode::L) || (clicked && tab.contains(cursor)) {
            log_open = !log_open;
        }
        let hud = HudLayout::new(vec2(screen_width(), screen_height()), log_open);
        let mut deal = false;
        let mut command = None;
        clear_background(SKY);
        match session.screen() {
            Screen::Connecting(address) => draw_connecting(address, &hud, fonts),
            Screen::Lobby(lobby) => {
                let layout = LobbyLayout::new(hud.screen);
                let on_start = layout.start.contains(cursor);
                let start = clicked && on_start;
                let start = start || is_key_pressed(KeyCode::Enter);
                deal = lobby.control == Control::You && start;
                draw_backdrop(scenery, hud.screen);
                draw_lobby(&lobby, &layout, on_start, fonts);
                lobby_frames += 1;
                if let Some(path) = &shot
                    && lobby_frames == SHOT_FRAME
                {
                    save_shot(path);
                }
            }
            Screen::Play(play) => {
                let game = &play.deal.game;
                if framed_deal != Some(play.deal.number) {
                    framed_deal = Some(play.deal.number);
                    camera = probe_camera(probe, game);
                    turns = TurnCamera::default();
                    log = LogScroll::default();
                }
                let framing = Framing::of(&game.board);
                let framed = || OrbitCamera::framed(&framing, &game.board, hud.canvas());
                let cam = camera.get_or_insert_with(framed);
                let mut input = read_camera_input(cursor, last_cursor);
                let (log_rows, camera_wheel) = hud.split_wheel(cursor, input.wheel);
                log.scroll(log_rows);
                input.wheel = camera_wheel;
                if probe.is_none() {
                    turns.watch(game);
                    if is_key_pressed(KeyCode::Home) {
                        *cam = framed();
                        turns.stop();
                    }
                    if input.pan_drag_px != Vec2::ZERO || input.key_pan != Vec2::ZERO {
                        turns.stop();
                    }
                    turns.steer(cam, &framing, get_frame_time());
                    cam.apply(&input, get_frame_time(), &framing, hud.canvas());
                }
                let view = cam.view(&framing, hud.canvas());
                let focus = cam.target(&framing);
                if pickcheck {
                    pick_check(game, &view);
                }

                // The ownership gate: off your turn the cursor aims at nothing and no key
                // acts. The host checks the same rule again.
                let yours = play.control == Control::You;
                let uses = game.uses();
                cursor = aim_hook(game, &view, &uses).unwrap_or(cursor);
                let held = ABILITY_KEYS.iter().position(|&(key, _)| is_key_down(key));
                let aim = match yours {
                    true => Aim::resolve(cursor, &hud, &view, game, &uses, held),
                    false => Aim::Nothing,
                };
                if matches!(game.phase, Phase::Victory | Phase::Defeat) {
                    deal = yours && is_key_pressed(KeyCode::R);
                } else if yours {
                    command = read_keyboard_command(game)
                        .or_else(|| clicked.then(|| aim.click()).flatten());
                }

                set_camera(&view);
                draw_world(game, scenery, focus, &uses, aim.hover(), art, &view);
                set_default_camera();
                draw_nameplates(&play, &view, &hud, fonts);
                let hover_at = match hover_hook {
                    Some(n) => hud
                        .initiative_cards(game)
                        .nth(n)
                        .map(|(_, _, r)| r.center()),
                    None => Some(cursor),
                };
                let hovered = hover_at.and_then(|at| hud.hovered_enemy(game, at));
                let help =
                    help_hook || is_key_down(KeyCode::Slash) || hud.help_key.contains(cursor);
                draw_hud(&play, &hud, aim, &uses, art, fonts, hovered, &mut log, help);
                if let Some(label) = aim.label(&uses, game) {
                    draw_cursor_label(&label, cursor, &hud, fonts);
                }
                play_frames += 1;
                if play_frames == 1 {
                    if let (Some(n), true) = (die_hook, yours) {
                        command = Some(Command::SelectDie(DieRef::Own(n)));
                    }
                    log.scroll(log_hook.unwrap_or(0));
                }
                if let Some(path) = &shot
                    && play_frames == SHOT_FRAME
                {
                    save_shot(path);
                }
            }
        }
        last_cursor = cursor;
        if let Some(command) = command {
            session.submit(command);
        }
        if deal {
            session.deal();
        }
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_parses_degrees_and_rejects_malformed_input() {
        let cam = parse_probe("120, 25, 3").unwrap();
        assert_eq!(
            cam,
            OrbitCamera::posed(120f32.to_radians(), 25f32.to_radians(), 3.0)
        );
        assert_ne!(cam, OrbitCamera::posed(120.0, 25.0, 3.0));
        for bad in ["", "1,2", "1,2,3,4", "a,b,c"] {
            assert_eq!(parse_probe(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn seed_parses_a_u64_and_rejects_anything_else() {
        assert_eq!(parse_seed(" 42 "), Some(42));
        assert_eq!(parse_seed("18446744073709551615"), Some(u64::MAX));
        for bad in ["", "-1", "4.2", "0x10", "18446744073709551616"] {
            assert_eq!(parse_seed(bad), None, "{bad:?}");
        }
    }
}
