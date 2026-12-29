//! Opens the window and runs the frame loops: the menu, then one table at a time. Reads
//! keyboard, mouse and touch, passes them to `Menu`, `Session`, `hud::Aim` and `hud::CardPick`,
//! and calls render.rs to draw. Makes no rules decisions. Also sets up the crash log. The
//! `HEX_CRAWLER_*` variables for screenshots and smoke tests are read in hooks.rs.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ability;
mod assets;
mod attack;
mod baked;
mod board;
mod board_model;
mod deployment;
mod drone;
mod effects;
mod encounter;
mod enemy;
mod enemy_sheet;
mod enemy_turn;
mod expedition;
mod floor;
mod gear;
mod hex;
mod hooks;
mod hud;
mod lighting;
mod loading;
mod map;
mod menu;
mod negavolt;
mod net;
mod phone_hud;
mod precipice;
mod precipice_layout;
mod render;
mod rng;
mod roster;
mod round_banner;
mod session;
mod sky;
mod stats;
mod strike_playback;
mod table;
mod text_box;
mod touch;
mod ur_ghul;
mod view;
mod walls;

use board_model::BoardModel;
use encounter::{DESTINY_DICE, DieRef, Encounter, Phase, UnitId};
use gear::WARES;
use hooks::{FirstScreen, TableHooks};
use hud::{
    ABILITY_KEYS, Aim, CardPick, Command, EndInput, EndView, HandLift, HudHit, HudLayout, LogFeed,
    LogScroll, Reading, ability_states, prompt,
};
use loading::Loading;
use macroquad::prelude::*;
use menu::{
    Choice, Field, LobbyLayout, Menu, MenuHit, MenuLayout, MenuScreen, PickFor, SelectLayout,
    Start, default_name, parse_args,
};
use precipice_layout::{PrecipiceHit, PrecipiceLayout};
use render::{
    Art, Fonts, HudState, SKY, Scenery, draw_backdrop, draw_close_up, draw_cursor_label, draw_hud,
    draw_lobby, draw_menu, draw_nameplates, draw_precipice, draw_select, draw_waiting, draw_world,
};
use roster::{MAX_ACTION_DICE, Party};
use round_banner::RoundBanner;
use session::{Ended, MacroRng, Screen, Session};
use strike_playback::{BoardInput, StrikePlayback, roll_of};
use table::{Control, Step};
use touch::{Finger, FingerState, Pointer, PointerFrame, TouchFrame};
use view::{CameraInput, Framing, OrbitCamera, TurnCamera};

fn window_conf() -> Conf {
    let (window_width, window_height) = hooks::window_size().unwrap_or((1280, 800));
    Conf {
        window_title: "Hex Crawler".into(),
        window_width,
        window_height,
        sample_count: 4,
        // The browser stretches the canvas on a phone's dense screen unless it is drawn at the
        // screen's own resolution.
        high_dpi: cfg!(target_arch = "wasm32"),
        ..Default::default()
    }
}

/// Right-drag or two fingers orbit, middle-drag or one finger pans, wheel or pinch zooms,
/// arrows orbit, WASD pans, `-`/`=` zoom. Pure device reads, no policy.
fn read_camera_input(
    cursor: Vec2,
    mouse: Vec2,
    last_mouse: Vec2,
    touch: &TouchFrame,
) -> CameraInput {
    let axis =
        |neg: KeyCode, pos: KeyCode| is_key_down(pos) as i8 as f32 - is_key_down(neg) as i8 as f32;
    let drag = |button| {
        if is_mouse_button_down(button) {
            mouse - last_mouse
        } else {
            Vec2::ZERO
        }
    };
    CameraInput {
        cursor,
        orbit_drag_px: drag(MouseButton::Right) + touch.orbit_px,
        pan_drag_px: drag(MouseButton::Middle) + touch.pan_px,
        key_orbit: vec2(
            axis(KeyCode::Left, KeyCode::Right),
            axis(KeyCode::Up, KeyCode::Down),
        ),
        wheel: mouse_wheel().1,
        key_zoom: axis(KeyCode::Minus, KeyCode::Equal),
        pinch_zoom: touch.zoom,
        key_pan: vec2(axis(KeyCode::A, KeyCode::D), axis(KeyCode::W, KeyCode::S)),
    }
}

/// This frame's cursor and click, from the mouse or the fingers. Every click the game reads
/// comes from here.
fn read_pointer(pointer: &mut Pointer) -> PointerFrame {
    // Unlike `mouse_position`, macroquad reports touches in canvas pixels, not window pixels.
    let canvas_px_per_window_px = screen_dpi_scale();
    let fingers: Vec<Finger> = touches()
        .into_iter()
        .map(|t| Finger {
            id: t.id,
            at: t.position / canvas_px_per_window_px,
            state: match t.phase {
                TouchPhase::Started | TouchPhase::Moved | TouchPhase::Stationary => {
                    FingerState::Down
                }
                TouchPhase::Ended => FingerState::Lifted,
                TouchPhase::Cancelled => FingerState::Cancelled,
            },
        })
        .collect();
    pointer.step(
        &fingers,
        mouse_position().into(),
        is_mouse_button_pressed(MouseButton::Left),
    )
}

/// Keyboard shortcuts exist only on the explorer's activation, like the dice they drive.
fn read_keyboard_command(encounter: &Encounter) -> Option<Command> {
    if !matches!(encounter.phase, Phase::ExplorerActivation { .. }) {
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
    let fonts = Fonts::load();
    let mut loading = Loading::start();
    // Outside the browser the files are already here, and a screenshot of the menu needs the art.
    #[cfg(not(target_arch = "wasm32"))]
    while !loading.is_ready() {
        loading.update();
        next_frame().await;
    }
    // Seeds the select screen's random fill; a table reseeds when it opens.
    macroquad::rand::srand(clock());
    // A finger is read as a touch only, so landing one does not click before it can drag.
    simulate_mouse_with_touch(false);
    let mut pointer = match hooks::starts_touched() {
        true => Pointer::touched(mouse_position().into()),
        false => Pointer::new(mouse_position().into()),
    };
    let probe = hooks::probe();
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
    // The screenshot and smoke-test hooks look at a solo encounter, so they skip the menu.
    let solo_hooks = hooks::skips_menu();
    let first_screen = hooks::first_screen();
    let mut start = match (args.start, first_screen) {
        (Some(Start::Host), _) => Some(Choice::Host(me, Party::Random)),
        (Some(Start::Join(code)), _) => Some(Choice::Join(me, code)),
        (None, Some(FirstScreen::Menu)) => None,
        (None, Some(FirstScreen::Join)) => {
            menu.click(MenuHit::Join);
            None
        }
        (None, Some(FirstScreen::Select)) => {
            menu.open_select(hooks::sample_pick(), PickFor::Alone);
            None
        }
        (None, Some(FirstScreen::Lobby)) => Some(Choice::Host(me, Party::Random)),
        (None, Some(FirstScreen::Precipice)) => Some(Choice::Alone(me, Party::Random)),
        (None, None) => solo_hooks.then_some(Choice::Alone(me, Party::Random)),
    };
    let relay = net::relay_address();
    let no_relay = "This copy of the game has no relay address, so it can only play alone.";
    let menu_shot = (first_screen.filter(|&screen| screen != FirstScreen::Precipice))
        .and_then(|_| hooks::shot_path());
    loop {
        let choice = match start.take() {
            Some(choice) => choice,
            None => {
                let shot = menu_shot.as_deref();
                run_menu(
                    &mut menu,
                    &mut pointer,
                    &scenery,
                    &mut loading,
                    &fonts,
                    shot,
                )
                .await
            }
        };
        let Some((art, board)) = wait_for_board(&mut loading, &scenery, &fonts).await else {
            if loading.failed() {
                menu.set_notice("The board did not download. Try again.".to_string());
            }
            continue;
        };
        let mut session = match choice {
            // A hook's encounter is made up, so it saves no stats file to mix in with real
            // encounters.
            Choice::Alone(me, party) => {
                Session::local(me, party, seed(), stats_dir().filter(|_| !solo_hooks))
            }
            Choice::Host(me, party) => match &relay {
                Some(relay) => Session::host(me, party, seed(), relay, stats_dir()),
                None => {
                    menu.set_notice(no_relay.to_string());
                    continue;
                }
            },
            Choice::Join(me, code) => match &relay {
                Some(relay) => Session::join(me, relay, &code),
                None => {
                    menu.set_notice(no_relay.to_string());
                    continue;
                }
            },
        };
        if let Some(encounter) = session.solo_encounter_mut() {
            hooks::set_up_encounter(encounter);
        }
        if first_screen == Some(FirstScreen::Precipice) {
            hooks::come_home(&mut session);
        }
        let table = run_table(session, &mut pointer, &scenery, board, art, &fonts, probe);
        if let Some(why) = table.await {
            menu.set_notice(why);
        }
    }
}

fn clock() -> u64 {
    (macroquad::miniquad::date::now() * 1e9) as u64
}

/// `HEX_CRAWLER_SEED`, else the clock. Only a host rolls dice, so only a host uses it.
fn seed() -> u64 {
    let seed = hooks::seed().unwrap_or_else(clock);
    eprintln!("seed {seed}");
    seed
}

/// Where the host saves each finished encounter's stats: `HEX_CRAWLER_STATS_DIR`, else a
/// `hex-crawler-stats` folder beside the executable. `None` when neither is known.
fn stats_dir() -> Option<std::path::PathBuf> {
    match hooks::stats_dir() {
        Some(dir) => Some(dir),
        None => Some(
            std::env::current_exe()
                .ok()?
                .parent()?
                .join("hex-crawler-stats"),
        ),
    }
}

/// How far the cursor may move between a right press and release for it to count as a click.
const RIGHT_CLICK_SLOP_PX: f32 = 4.0;

/// The menu until the player opens a table. Device reads only; `Menu` decides. `shot` saves
/// the screen after `SHOT_FRAME` frames and quits.
async fn run_menu(
    menu: &mut Menu,
    pointer: &mut Pointer,
    scenery: &Scenery,
    loading: &mut Loading,
    fonts: &Fonts,
    shot: Option<&str>,
) -> Choice {
    let mut frames = 0;
    loop {
        let screen = vec2(screen_width(), screen_height());
        let PointerFrame {
            cursor, clicked, ..
        } = read_pointer(pointer);
        let enter = is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::KpEnter);
        loading.update();
        clear_background(SKY);
        draw_backdrop(scenery, screen, get_time());
        let choice = match menu.screen() {
            MenuScreen::Title => title_frame(menu, screen, cursor, enter, clicked, fonts),
            MenuScreen::Select { .. } => {
                select_frame(menu, screen, cursor, enter, clicked, loading.art(), fonts)
            }
        };
        if choice.is_some() || !matches!(menu.screen(), MenuScreen::Title) {
            text_box::hide();
        }
        frames += 1;
        if let Some(path) = shot
            && frames == hooks::SHOT_FRAME
        {
            hooks::save_shot(path);
        }
        next_frame().await;
        if let Some(choice) = choice {
            return choice;
        }
    }
}

/// Shows a waiting screen until the board has loaded. `None` if it fails to load, or if the
/// player leaves with Esc.
async fn wait_for_board<'a>(
    loading: &'a mut Loading,
    scenery: &Scenery,
    fonts: &Fonts,
) -> Option<(&'a Art, &'a mut BoardModel)> {
    loading.retry();
    while !loading.is_ready() {
        loading.update();
        if loading.failed() || is_key_pressed(KeyCode::Escape) {
            return None;
        }
        let screen = vec2(screen_width(), screen_height());
        clear_background(SKY);
        draw_backdrop(scenery, screen, get_time());
        draw_waiting("Loading the board", screen, fonts);
        next_frame().await;
    }
    loading.ready()
}

fn title_frame(
    menu: &mut Menu,
    screen: Vec2,
    cursor: Vec2,
    enter: bool,
    clicked: bool,
    fonts: &Fonts,
) -> Option<Choice> {
    if is_key_pressed(KeyCode::Escape) {
        menu.close_join();
    }
    for field in [Field::Name, Field::Code] {
        if let Some(text) = text_box::edited(field) {
            menu.edit(field, &text);
        }
    }
    let layout = MenuLayout::new(screen, menu.joining());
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
            Field::Name => Field::Code,
            Field::Code => Field::Name,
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
        let layout = MenuLayout::new(screen, menu.joining());
        draw_menu(menu, &layout, hover, fonts);
        let [name_box, code_box] = layout.text_boxes();
        text_box::show(Field::Name, name_box, menu.name());
        text_box::show(Field::Code, code_box, menu.code());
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

/// One table, from its first frame until Esc (`None`) or the table ending (`Some(why)`).
/// Dropping the session closes its connections.
async fn run_table(
    mut session: Session,
    pointer: &mut Pointer,
    scenery: &Scenery,
    board: &mut BoardModel,
    art: &Art,
    fonts: &Fonts,
    probe: Option<OrbitCamera>,
) -> Option<String> {
    let hooks = TableHooks::read();
    let mut reading = match hooks.log_open {
        true => Reading::Log,
        false => Reading::Nothing,
    };
    let mut play_frames = 0;
    let mut lobby_frames = 0;
    let mut precipice_frames = 0;
    // The explorer clicked at Precipice, from 0, to buy for.
    let mut buyer = None;
    let mut camera = None;
    let mut turns = TurnCamera::default();
    let mut log = LogScroll::default();
    let mut card_scroll = 0.0;
    let mut feed = LogFeed::default();
    let mut playback = StrikePlayback::default();
    // Whether the roll banner showed in the last frame.
    let mut rolling = false;
    let mut round_banner = RoundBanner::default();
    // The clock the attack hook holds still.
    let mut held: Option<f64> = None;
    let mut lift = HandLift::default();
    let mut pick = CardPick::None;
    let mut right_pressed_at: Option<Vec2> = None;
    let mut framed_deal = None;
    let mut end = EndView::Banner;
    let mut last_mouse: Vec2 = mouse_position().into();
    loop {
        if let Err(Ended(why)) = session.tick(get_frame_time()) {
            return Some(why);
        }
        let in_play = matches!(session.screen(), Screen::Play(_));
        let mouse: Vec2 = mouse_position().into();
        let PointerFrame {
            cursor,
            clicked,
            touch,
        } = read_pointer(pointer);
        if is_mouse_button_pressed(MouseButton::Right) {
            right_pressed_at = Some(mouse);
        }
        // A right drag orbits the camera; only a right click in place drops the pick.
        let right_click = is_mouse_button_released(MouseButton::Right)
            && right_pressed_at
                .take()
                .is_some_and(|at| at.distance(mouse) < RIGHT_CLICK_SLOP_PX);
        if right_click {
            pick = CardPick::None;
        }
        if is_key_pressed(KeyCode::Escape) {
            if !in_play {
                return None;
            }
            if pick != CardPick::None {
                pick = CardPick::None;
            } else if end != EndView::Banner {
                end = EndView::Banner;
            } else if reading != Reading::Nothing {
                reading = Reading::Nothing;
            } else {
                return None;
            }
        }
        let screen = vec2(screen_width(), screen_height());
        let hud = HudLayout::for_input(screen, pointer.touching(), reading);
        let mut step = None;
        let mut take_over = false;
        let mut replacement = None;
        let mut bought = None;
        let mut command = None;
        clear_background(SKY);
        match session.screen() {
            Screen::Connecting(code) => {
                draw_backdrop(scenery, hud.screen, get_time());
                draw_waiting(&format!("Joining table {code}"), hud.screen, fonts);
            }
            Screen::Lobby(lobby) => {
                draw_backdrop(scenery, hud.screen, get_time());
                let layout = LobbyLayout::new(hud.screen);
                let on_start = layout.start.contains(cursor);
                let start = clicked && on_start;
                let start = start || is_key_pressed(KeyCode::Enter);
                step = (lobby.control == Control::You && start).then_some(Step::Begin);
                draw_lobby(&lobby, &layout, on_start, fonts);
                lobby_frames += 1;
                if let Some(path) = &hooks.shot
                    && lobby_frames == hooks::SHOT_FRAME
                {
                    hooks::save_shot(path);
                }
            }
            Screen::Precipice(at) => {
                draw_backdrop(scenery, hud.screen, get_time());
                let layout = PrecipiceLayout::new(hud.screen, hud.is_phone());
                let hover = layout.hit(cursor);
                let click = hover.filter(|_| clicked);
                let begin = click == Some(PrecipiceHit::Begin) || is_key_pressed(KeyCode::Enter);
                step = (at.control == Control::You && begin).then_some(at.table.steps()[0]);
                if let Some(PrecipiceHit::Visitor(visitor)) = click {
                    buyer = Some(visitor);
                    let next = at.next_replacement(visitor);
                    replacement = next.map(|kind| (visitor as UnitId + 1, kind));
                }
                if let (Some(PrecipiceHit::Buy(ware)), Some(buyer)) = (click, at.buyer(buyer)) {
                    bought = Some((buyer as UnitId + 1, WARES[ware]));
                }
                draw_precipice(&at, &layout, at.buyer(buyer), hover, art, fonts);
                precipice_frames += 1;
                if let Some(path) = &hooks.shot
                    && precipice_frames == hooks::SHOT_FRAME
                {
                    hooks::save_shot(path);
                }
            }
            Screen::Play(play) => {
                let now = held.unwrap_or_else(get_time);
                let encounter = &play.deal.encounter;
                if framed_deal != Some(play.deal.number) {
                    framed_deal = Some(play.deal.number);
                    camera = hooks::probe_camera(probe, encounter);
                    turns = TurnCamera::default();
                    log = LogScroll::default();
                    feed = LogFeed::default();
                    lift = HandLift::default();
                    pick = CardPick::None;
                    end = EndView::Banner;
                }
                // The HUD as it was drawn last frame, which is what the player clicked.
                // A phone's board is small, so gear covers it only when an explorer could use it.
                // The roll banner and the offer to take over go where the tiles do.
                let away = matches!(play.control, Control::Away { .. });
                let with_tiles = |hud: HudLayout, encounter: &Encounter, rolling: bool| {
                    let covered = rolling || away || encounter.active_hand().is_empty();
                    match hud.is_phone() && covered {
                        true => hud,
                        false => hud.with_gear(encounter),
                    }
                };
                let hud = with_tiles(hud.with_lift(lift), encounter, rolling)
                    .with_paying(&pick.paying(encounter));
                let (scroll_px, pan_px) = hud.split_drag(&touch);
                match (end, hud.reading) {
                    (EndView::Stats(_), _) => card_scroll -= touch.pan_px.y,
                    (EndView::Banner, Reading::Log) => log.drag(scroll_px, hud.log_step()),
                    (EndView::Banner, Reading::Enemy(_)) => card_scroll -= scroll_px,
                    (EndView::Banner, _) => card_scroll = 0.0,
                }
                let touch = TouchFrame { pan_px, ..touch };
                let mut input = read_camera_input(cursor, mouse, last_mouse, &touch);
                let (log_rows, camera_wheel) = hud.split_wheel(cursor, input.wheel);
                log.scroll(log_rows);
                input.wheel = camera_wheel;
                let on_board = hud.hit(cursor).is_none() && !hud.covers_board();
                let board_input = BoardInput {
                    clicked: clicked && on_board,
                    moved_camera: input.moves_camera() || is_key_pressed(KeyCode::Home),
                };
                let moment = playback.moment(play, now, board_input);
                let clicked = clicked && !moment.took_click;
                rolling = moment.roll.is_some();
                // Input reads the real encounter; drawing shows it as the dice have revealed it.
                let drawn = moment.play();
                let drawn_encounter = &drawn.deal.encounter;
                feed.update(drawn_encounter.log.len(), now);
                // The ownership gate: off your turn the cursor aims at nothing and no key
                // acts. The host checks the same rule again.
                let yours = play.control == Control::You;
                pick = pick.checked(encounter, yours);
                let uses = pick.uses(encounter);
                let hovered_card = (hooks.hovered_ability_card)
                    .or_else(|| hud.with_lift(lift).hovered_card(cursor))
                    .filter(|_| yours);
                let states = ability_states(encounter, &encounter.uses(), pick, hovered_card);
                let cards = (drawn_encounter.shown_explorer())
                    .map_or(0, |e| drawn_encounter.hand_of(e).len());
                let raise = hud.raised_cards(cards, &states, hovered_card);
                // A screenshot is taken a few frames in, too soon for a card to finish rising.
                match hooks.shot {
                    Some(_) => lift = HandLift::settled(&raise),
                    None => lift.step(&raise, get_frame_time()),
                }
                let hud = with_tiles(hud.with_lift(lift), drawn_encounter, rolling)
                    .with_paying(&pick.paying(encounter));
                let framing = Framing::of(&encounter.board);
                let framed = || OrbitCamera::framed(&framing, &encounter.board, hud.canvas());
                let cam = camera.get_or_insert_with(framed);
                // The stats card covers the board, and its arrow keys step through the pages.
                if probe.is_none() && end == EndView::Banner {
                    turns.watch(encounter);
                    if is_key_pressed(KeyCode::Home) {
                        *cam = framed();
                        turns.stop();
                    }
                    if input.pan_drag_px != Vec2::ZERO || input.key_pan != Vec2::ZERO {
                        turns.stop();
                    }
                    turns.steer(cam, &framing, get_frame_time());
                    if !hud.covers_board() {
                        cam.apply(&input, get_frame_time(), &framing, hud.canvas());
                    }
                }
                let close_up = moment.close_up(hud.close_up_area());
                let view = match &close_up {
                    Some((_, look)) => cam.close_view(&framing, hud.canvas(), look),
                    None => cam.view(&framing, hud.canvas()),
                };
                if hooks.pick_check {
                    hooks::pick_check(encounter, &view);
                }

                let held = ABILITY_KEYS.iter().position(|&(key, _)| is_key_down(key));
                // On a phone only a finger that would tap aims at anything.
                let aiming = !hud.is_phone() || touch.resting;
                let aim = match yours && aiming {
                    true => Aim::resolve(cursor, &hud, &view, encounter, &uses, held),
                    false => Aim::Nothing,
                };
                // `hud` keeps what was open until the next frame, so one click never both
                // closes something and reaches the board under it.
                if is_key_pressed(KeyCode::L) {
                    reading = reading.toggled(Reading::Log);
                } else if clicked && end == EndView::Banner {
                    reading = hud.reading_after_click(cursor, pick, drawn_encounter);
                }
                reading = reading.checked(drawn_encounter);
                if reading != hud.reading {
                    card_scroll = 0.0;
                }
                // A click on the board during a close-up only skips it, so nothing there lights.
                let aim = match aim {
                    Aim::Board { .. } if close_up.is_some() => Aim::Nothing,
                    aim => aim,
                };
                let mut end_hover = None;
                let over = matches!(encounter.phase, Phase::Over(_));
                let steps = play.steps();
                // The end banner shows only once the last strike has finished playing, so it
                // takes input only then.
                if let (Phase::Over(finished), Phase::Over(_)) =
                    (&encounter.phase, &drawn_encounter.phase)
                {
                    step = [
                        (KeyCode::R, Step::PressOn),
                        (KeyCode::P, Step::Return),
                        (KeyCode::N, Step::NewCampaign),
                    ]
                    .into_iter()
                    .find(|&(key, step)| is_key_pressed(key) && steps.contains(&step))
                    .map(|(_, step)| step);
                    let rounds = finished.summary.rounds.len();
                    end_hover = hud
                        .end_hit(end, finished, steps, cursor)
                        .filter(|_| !hud.covers_board());
                    let input = [
                        (is_key_pressed(KeyCode::Tab), Some(EndInput::Toggle)),
                        (is_key_pressed(KeyCode::Right), Some(EndInput::Next)),
                        (is_key_pressed(KeyCode::Left), Some(EndInput::Previous)),
                        (clicked, end_hover),
                    ]
                    .into_iter()
                    .find_map(|(pressed, input)| input.filter(|_| pressed));
                    match input {
                        Some(EndInput::Step(taken)) => step = Some(taken),
                        Some(input) => end = end.after(input, rounds),
                        None => {}
                    }
                }
                if !over && yours {
                    command = read_keyboard_command(encounter);
                    if let Some(Command::SelectDie(die)) = command {
                        (pick, command) = pick.after_die(die, encounter);
                    } else if clicked {
                        (pick, command) = pick.click(aim, encounter);
                    }
                }

                // Offered once the dice before the away player's turn have finished playing.
                let can_take_over = play.control == drawn.control
                    && matches!(
                        play.control,
                        Control::Away {
                            can_take_over: true,
                            ..
                        }
                    );
                let take_over_banner = (can_take_over && !hud.covers_board()).then(|| {
                    let banner = hud.take_over_banner();
                    (banner, banner.button.contains(cursor))
                });
                take_over = clicked && take_over_banner.is_some_and(|(_, on_button)| on_button);

                set_camera(&view);
                board.draw(&drawn_encounter.board, view.matrix());
                draw_world(
                    drawn_encounter,
                    scenery,
                    &uses,
                    pick.ring(aim),
                    &moment.hidden_units(),
                    art,
                    &view,
                );
                set_default_camera();
                let struck = close_up.as_ref().map(|(c, _)| c.strike.before.victim.id);
                draw_nameplates(&drawn, &view, &hud, struck, fonts);
                if let Some((close_up, look)) = &close_up {
                    draw_close_up(&drawn, close_up, look, &view, scenery, &hud, art, fonts);
                }
                let hover_at = match hooks.hovered_initiative_card {
                    Some(n) => hud
                        .initiative_cards(drawn_encounter)
                        .nth(n)
                        .map(|(_, _, r)| r.center()),
                    None => Some(cursor),
                };
                let enemy = hover_at.and_then(|at| hud.enemy_to_read(drawn_encounter, at));
                let sample_roll =
                    (hooks.strike.as_ref()).and_then(|(sample, seconds)| roll_of(sample, *seconds));
                let strike_playing = moment.roll.is_some();
                let round = encounter.round.number;
                let round = round_banner.frame(play.deal.number, round, strike_playing, now);
                // A screenshot is taken while the round 1 banner still fades in, so it shows only
                // the one its hook asks for.
                let sample_round = (hooks.round).map(|round| round_banner::Frame {
                    round,
                    opacity: 1.0,
                });
                let state = HudState {
                    log: &mut log,
                    card_scroll: &mut card_scroll,
                    feed: &feed,
                    now,
                    roll: sample_roll.as_ref().or(moment.roll.as_ref()),
                    round: sample_round.or(round.filter(|_| hooks.shot.is_none())),
                    end,
                    end_hover,
                    pick,
                    hovered_card,
                    prompt: prompt(pick, hud.reading, aim, encounter).filter(|_| yours),
                    take_over: take_over_banner,
                };
                draw_hud(&drawn, &hud, aim, art, fonts, enemy, state);
                if !hud.is_phone() {
                    draw_cursor_label(&aim.label(&uses, encounter), cursor, &hud, fonts);
                }
                play_frames += 1;
                if play_frames == 1 {
                    // Nothing is tapped in a screenshot, so on a phone these hooks open what a
                    // tap would.
                    if let (true, Some(e), Some(slot)) = (
                        hud.is_phone(),
                        drawn_encounter.shown_explorer(),
                        hooks
                            .hovered_ability_card
                            .or(hooks.card.filter(|c| !c.1).map(|c| c.0)),
                    ) {
                        reading = Reading::Ability {
                            explorer: e.id,
                            slot,
                        };
                    }
                    if let (true, Some(n)) = (hud.is_phone(), hooks.hovered_initiative_card)
                        && let Some((_, turn, _)) = hud.initiative_cards(drawn_encounter).nth(n)
                    {
                        reading = Reading::Enemy(turn);
                    }
                    if let (Some(n), true) = (hooks.die, yours) {
                        command = Some(Command::SelectDie(DieRef::Own(n)));
                    }
                    if let (Some((n, target)), true) = (hooks.card, yours) {
                        pick = pick.click(Aim::Hud(HudHit::Card(n)), encounter).0;
                        let first = encounter.uses_of(n).into_iter().min_by_key(|u| u.target);
                        if let (CardPick::Card { explorer, .. }, Some(chosen), true) =
                            (pick, first, target)
                        {
                            pick = CardPick::Target { explorer, chosen };
                        }
                    }
                    log.scroll(hooks.log_scroll.unwrap_or(0));
                    if let Some(page) = hooks.stats_page {
                        end = EndView::Stats(page);
                    }
                }
                if let Some(path) = &hooks.shot
                    && play_frames == hooks::SHOT_FRAME
                {
                    hooks::save_shot(path);
                }
            }
        }
        last_mouse = mouse;
        if let Some(hook) = &hooks.attack
            && play_frames == 1
            && held.is_none()
            && let Some(encounter) = session.solo_encounter_mut()
        {
            hooks::strike_for_hook(encounter, hook);
            let now = get_time();
            if let Screen::Play(play) = session.screen() {
                playback.moment(play, now, BoardInput::default());
            }
            held = Some(now + hook.seconds);
        }
        if let Some(command) = command {
            session.submit(command);
        }
        if take_over {
            session.take_over();
        }
        if let Some((unit, kind)) = replacement {
            session.replace(unit, kind);
        }
        if let Some((unit, gear)) = bought {
            session.buy(unit, gear);
        }
        if let Some(step) = step {
            session.take(step);
        }
        next_frame().await;
    }
}
