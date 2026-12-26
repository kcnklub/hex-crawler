//! Opens the window and runs the frame loops: the menu, then one table at a time. Reads
//! keyboard, mouse and touch, passes them to `Menu`, `Session`, `hud::Aim` and `hud::CardPick`,
//! and calls render.rs to draw. Makes no rules decisions. Also sets up the crash log and the
//! `HEX_CRAWLER_*` hooks for screenshots and smoke tests.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ability;
mod assets;
mod attack;
mod baked;
mod board;
mod close_up;
mod deployment;
mod drone;
mod effects;
mod encounter;
mod enemy;
mod enemy_sheet;
mod enemy_turn;
mod floor;
mod hex;
mod hud;
mod lighting;
mod map;
mod menu;
mod negavolt;
mod net;
mod render;
mod rng;
mod roll_banner;
mod roster;
mod session;
mod sky;
mod stats;
mod table;
mod touch;
mod ur_ghul;
mod view;
mod walls;

use attack::{ActionDie, Outcome};
use close_up::CloseUp;
use encounter::{
    Before, DESTINY_DICE, DieRef, Encounter, Kind, Phase, Role, Side, Strike, StrikeResult, Throw,
    Unit, stats,
};
use hud::{
    ABILITY_KEYS, AbilityState, Aim, CardPick, Command, EndInput, EndView, HandLift, HudHit,
    HudLayout, LogFeed, LogScroll, StatsPage, ability_states,
};
use macroquad::prelude::*;
use menu::{
    Choice, Field, LobbyLayout, Menu, MenuHit, MenuLayout, MenuScreen, PartyPick, PickFor,
    SelectLayout, Start, default_name, parse_args,
};
use render::{
    Art, Fonts, HudState, SKY, Scenery, draw_backdrop, draw_close_up, draw_connecting,
    draw_cursor_label, draw_hud, draw_lobby, draw_menu, draw_nameplates, draw_select, draw_world,
};
use roll_banner::RollBanner;
use roster::{MAX_ACTION_DICE, Party, ROSTER};
use session::{Ended, MacroRng, Play, Screen, Session};
use stats::{Ending, Event, Who};
use table::{Control, Deal};
use touch::{Finger, FingerState, Pointer, PointerFrame, TouchFrame};
use view::{CameraInput, Framing, OrbitCamera, TurnCamera};

/// `HEX_CRAWLER_SIZE=<w>x<h>` opens the window at that size instead of 1280x800.
fn window_size() -> (i32, i32) {
    std::env::var("HEX_CRAWLER_SIZE")
        .ok()
        .map(|s| parse_size(&s).expect("HEX_CRAWLER_SIZE=<w>x<h>"))
        .unwrap_or((1280, 800))
}

fn parse_stats_page(s: &str) -> Option<StatsPage> {
    match s.trim() {
        "total" => Some(StatsPage::Total),
        n => n
            .parse::<usize>()
            .ok()?
            .checked_sub(1)
            .map(StatsPage::Round),
    }
}

fn parse_size(s: &str) -> Option<(i32, i32)> {
    let (w, h) = s.trim().split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn window_conf() -> Conf {
    let (window_width, window_height) = window_size();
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

/// Right-drag or one finger orbits, middle-drag or two fingers pan, wheel or pinch zooms,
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

fn parse_seed(s: &str) -> Option<u64> {
    s.trim().parse().ok()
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
    let art = Art::load();
    let fonts = Fonts::load();
    // Seeds the select screen's random fill; a table reseeds when it opens.
    macroquad::rand::srand(clock());
    // A finger is read as a touch only, so landing one does not click before it can drag.
    simulate_mouse_with_touch(false);
    let mut pointer = Pointer::new(mouse_position().into());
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
    // The screenshot and smoke-test hooks look at a solo encounter, so they skip the menu.
    let solo_hooks = [
        "HEX_CRAWLER_ATTACK",
        "HEX_CRAWLER_CARD",
        "HEX_CRAWLER_DIE",
        "HEX_CRAWLER_END",
        "HEX_CRAWLER_HOVER",
        "HEX_CRAWLER_LOG_OPEN",
        "HEX_CRAWLER_LOG_SCROLL",
        "HEX_CRAWLER_PICKCHECK",
        "HEX_CRAWLER_PROBE",
        "HEX_CRAWLER_SHOT",
        "HEX_CRAWLER_STACK",
        "HEX_CRAWLER_STRIKE",
    ]
    .iter()
    .any(|key| std::env::var_os(key).is_some());
    let screen_hook = std::env::var("HEX_CRAWLER_SCREEN").ok();
    let mut start = match (args.start, screen_hook.as_deref()) {
        (Some(Start::Host), _) => Some(Choice::Host(me, Party::Random)),
        (Some(Start::Join(code)), _) => Some(Choice::Join(me, code)),
        (None, Some("menu")) => None,
        (None, Some("join")) => {
            menu.click(MenuHit::Join);
            None
        }
        (None, Some("select")) => {
            menu.open_select(sample_pick(), PickFor::Alone);
            None
        }
        (None, Some("lobby")) => Some(Choice::Host(me, Party::Random)),
        (None, Some(_)) => panic!("HEX_CRAWLER_SCREEN=menu|join|select|lobby"),
        (None, None) => solo_hooks.then_some(Choice::Alone(me, Party::Random)),
    };
    let relay = net::relay_address();
    let no_relay = "This copy of the game has no relay address, so it can only play alone.";
    let menu_shot = screen_hook
        .is_some()
        .then(|| std::env::var("HEX_CRAWLER_SHOT").ok())
        .flatten();
    loop {
        let choice = match start.take() {
            Some(choice) => choice,
            None => {
                let shot = menu_shot.as_deref();
                run_menu(&mut menu, &mut pointer, &scenery, &art, &fonts, shot).await
            }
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
        if std::env::var("HEX_CRAWLER_STACK").is_ok()
            && let Some(encounter) = session.solo_encounter_mut()
        {
            stack_first_two(encounter);
        }
        // `HEX_CRAWLER_END=victory|defeat`: start the solo encounter already over, to see the
        // banner.
        if let Ok(end) = std::env::var("HEX_CRAWLER_END")
            && let Some(encounter) = session.solo_encounter_mut()
        {
            let outcome = match end.as_str() {
                "victory" => Ending::Victory,
                "defeat" => Ending::Defeat,
                _ => panic!("HEX_CRAWLER_END=victory|defeat"),
            };
            play_sample_rounds(encounter, outcome);
        }
        if let Some(why) = run_table(session, &mut pointer, &scenery, &art, &fonts, probe).await {
            menu.set_notice(why);
        }
    }
}

fn clock() -> u64 {
    (macroquad::miniquad::date::now() * 1e9) as u64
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

/// Where the host saves each finished encounter's stats: `HEX_CRAWLER_STATS_DIR`, else a
/// `hex-crawler-stats` folder beside the executable. `None` when neither is known.
fn stats_dir() -> Option<std::path::PathBuf> {
    match std::env::var_os("HEX_CRAWLER_STATS_DIR") {
        Some(dir) => Some(dir.into()),
        None => Some(
            std::env::current_exe()
                .ok()?
                .parent()?
                .join("hex-crawler-stats"),
        ),
    }
}

/// Screenshot hook: put the second explorer on the first one's hex.
fn stack_first_two(encounter: &mut Encounter) {
    let explorers: Vec<usize> = (0..encounter.units.len())
        .filter(|&i| view::is_explorer(encounter, encounter.units[i].id))
        .collect();
    encounter.units[explorers[1]].pos = encounter.units[explorers[0]].pos;
}

/// Screenshot hook: three rounds of made-up attacks, wounds and a heal by the units on the
/// board, recorded as events, then the end, so the stats card has counts to show.
fn play_sample_rounds(encounter: &mut Encounter, outcome: Ending) {
    let side = |side| -> Vec<(Who, &'static str)> {
        (encounter.units.iter())
            .filter(|u| stats(u.kind).side() == side)
            .map(|u| {
                let first = stats(u.kind).loadout().map(|l| l.abilities()[0].name);
                (encounter.who(u.id), first.unwrap_or(""))
            })
            .collect()
    };
    let (explorers, enemies) = (side(Side::Explorers), side(Side::Enemies));
    let mut events = Vec::new();
    for round in 1..=3 {
        if round > 1 {
            events.push(Event::RoundStarted {
                number: round,
                destiny: vec![2, 5, 6][..round as usize].to_vec(),
            });
        }
        for (i, (explorer, ability)) in explorers.iter().enumerate() {
            events.push(Event::Activated {
                unit: explorer.clone(),
                dice: vec![4; 4],
            });
            for k in 0..2 {
                let n = 2 * i + k + round as usize;
                events.push(Event::AbilityUsed {
                    unit: explorer.clone(),
                    ability: ability.to_string(),
                    die: 4,
                    destiny: n.is_multiple_of(5),
                });
                sample_attack(&mut events, explorer, &enemies[n % enemies.len()].0, n);
            }
        }
        for (j, (enemy, _)) in enemies.iter().enumerate() {
            events.push(Event::Activated {
                unit: enemy.clone(),
                dice: Vec::new(),
            });
            let n = j + round as usize;
            sample_attack(&mut events, enemy, &explorers[n % explorers.len()].0, n);
        }
        if round == 2 {
            let (healer, hurt) = (&explorers[0].0, &explorers[explorers.len() - 1].0);
            events.push(Event::Healed {
                unit: hurt.clone(),
                by: healer.clone(),
                wounds: 1,
            });
            events.push(Event::ThreatRaised { level: 1 });
        }
    }
    let (fallen, winners) = match outcome {
        Ending::Victory => (&enemies, &explorers),
        Ending::Defeat => (&explorers, &enemies),
    };
    for (k, (unit, _)) in fallen.iter().enumerate() {
        events.push(Event::Destroyed {
            unit: unit.clone(),
            by: winners[k % winners.len()].0.clone(),
        });
    }
    encounter.events.extend(events);
    encounter.end(outcome);
}

/// One made-up attack for `play_sample_rounds`: the n-th of a fixed run of hits, misses and
/// crits, with the wound it gives.
fn sample_attack(events: &mut Vec<Event>, by: &Who, at: &Who, n: usize) {
    let rolls = [
        Outcome::Hit,
        Outcome::Miss,
        Outcome::Crit,
        Outcome::Hit,
        Outcome::Miss,
    ];
    let outcome = rolls[n % rolls.len()];
    events.push(Event::Attacked {
        attacker: by.clone(),
        victim: at.clone(),
        outcome,
        rerolled: false,
        distance: 2,
    });
    if outcome != Outcome::Miss {
        events.push(Event::Wounded {
            unit: at.clone(),
            by: by.clone(),
            wounds: 1,
            grievous: outcome == Outcome::Crit,
        });
    }
}

/// The camera a new deal starts with: the probe pose, aimed at the explorers when
/// `HEX_CRAWLER_FOCUS` is set. `None` frames the board on the first frame, when the live size
/// is known.
fn probe_camera(probe: Option<OrbitCamera>, encounter: &Encounter) -> Option<OrbitCamera> {
    let mut cam = probe?;
    if std::env::var("HEX_CRAWLER_FOCUS").is_ok() {
        let at = view::placements(encounter)
            .iter()
            .filter(|p| view::is_explorer(encounter, p.id))
            .map(|p| p.base)
            .fold((Vec3::ZERO, 0.0), |(sum, n), b| (sum + b, n + 1.0));
        cam.focus(&Framing::of(&encounter.board), at.0 / at.1);
    }
    Some(cam)
}

/// Smoke test for release builds: print what a click on each unit's card hits, then quit.
fn pick_check(encounter: &Encounter, view: &view::View) -> ! {
    for p in view::placements(encounter) {
        let at = p.base + vec3(0.0, 0.6 * view::card_height(p.radius), 0.0);
        let hit = view.project(at).and_then(|px| view.pick(px, encounter));
        eprintln!("pickcheck unit {} -> {:?}", p.id, hit);
    }
    std::process::exit(0);
}

/// Play frames drawn before `HEX_CRAWLER_SHOT` saves one, so the capture is not the start-up
/// frame.
const SHOT_FRAME: u32 = 10;

/// How far the cursor may move between a right press and release for it to count as a click.
const RIGHT_CLICK_SLOP_PX: f32 = 4.0;

/// `HEX_CRAWLER_SHOT=<path.png>`: save the screen as drawn so far, HUD included, then quit.
fn save_shot(path: &str) -> ! {
    let mut screen = get_screen_data();
    // Drawing see-through shapes lowers the screen's own alpha, which the window ignores but an
    // image viewer would not.
    for pixel in screen.get_image_data_mut() {
        pixel[3] = 255;
    }
    screen.export_png(path);
    std::process::exit(0);
}

/// The menu until the player opens a table. Device reads only; `Menu` decides. `shot` saves
/// the screen after `SHOT_FRAME` frames and quits.
async fn run_menu(
    menu: &mut Menu,
    pointer: &mut Pointer,
    scenery: &Scenery,
    art: &Art,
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
        clear_background(SKY);
        draw_backdrop(scenery, screen, get_time());
        let choice = match menu.screen() {
            MenuScreen::Title => title_frame(menu, screen, cursor, enter, clicked, fonts),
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
    fonts: &Fonts,
) -> Option<Choice> {
    if is_key_pressed(KeyCode::Escape) {
        menu.close_join();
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

/// `<n>` or `<n>,target`, as `HEX_CRAWLER_CARD` takes.
fn parse_card_hook(s: &str) -> Option<(usize, bool)> {
    let (n, target) = match s.trim().split_once(',') {
        Some((n, "target")) => (n, true),
        Some(_) => return None,
        None => (s.trim(), false),
    };
    Some((n.parse().ok()?, target))
}

/// `HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]`: a made-up strike shown in the roll
/// banner with its clock stopped `seconds` in, for screenshots. It changes nothing in the encounter.
fn strike_hook() -> Option<(Strike, f64)> {
    let hook = std::env::var("HEX_CRAWLER_STRIKE").ok()?;
    let usage = "HEX_CRAWLER_STRIKE=<seconds>[,hit|best|save|reroll|defence]";
    let (seconds, kind) = hook.split_once(',').unwrap_or((&hook, "hit"));
    let seconds: f64 = seconds.trim().parse().expect(usage);
    let attack = |die: ActionDie, face, set_aside, reroll| Throw::Attack {
        face,
        set_aside,
        outcome: die.outcome(face),
        reroll,
    };
    let at = hex::Hex::new(0, 0);
    let strike = |attacker, victim: &str, die, throws| Strike {
        attacker: Unit::new(1, attacker, at),
        victim: victim.to_string(),
        die,
        throws,
        melee: false,
        result: StrikeResult::Missed,
        before: Before {
            victim: Unit::new(0, Kind::Enemy(&drone::CARD), at),
            log: 0,
            phase: Phase::Over(stats::Finished::new(Ending::Defeat, &[])),
            threat: drone::Threat::default(),
        },
    };
    let (d6, d8, d12) = (ActionDie::D6, ActionDie::D8, ActionDie::D12);
    let sample = match kind.trim() {
        "hit" => strike(
            Kind::Character(&roster::JANUS_DRAIK),
            "Spindle Drone 2",
            d6,
            vec![attack(d6, 5, None, false)],
        ),
        "best" => strike(
            Kind::Character(&roster::TADDEUS_THE_PURIFIER),
            "Ur-Ghul 3",
            d8,
            vec![attack(d8, 7, Some(3), false)],
        ),
        "save" => strike(
            Kind::Character(&roster::JANUS_DRAIK),
            "Negavolt Cultist 4",
            d12,
            vec![
                attack(d12, 10, None, false),
                Throw::Save {
                    face: 17,
                    bonus: 4,
                    min_total: 20,
                    negated: true,
                },
            ],
        ),
        "defence" => strike(
            Kind::Enemy(&ur_ghul::CARD),
            "Espern Locarno",
            d8,
            vec![
                attack(d8, 8, None, false),
                Throw::Defence {
                    die: d8,
                    face: 6,
                    set_aside: None,
                    attack: attack::Outcome::Crit,
                    left: attack::Outcome::Hit,
                },
            ],
        ),
        "reroll" => strike(
            Kind::Enemy(&negavolt::CARD),
            "Espern Locarno",
            d8,
            vec![attack(d8, 2, None, false), attack(d8, 8, None, true)],
        ),
        _ => panic!("{usage}"),
    };
    Some((sample, seconds))
}

/// What `HEX_CRAWLER_ATTACK` asks for.
#[derive(Clone, Debug, PartialEq)]
struct AttackHook {
    /// How far into the strike the clock stops.
    seconds: f64,
    /// What each die shows, in the order they are rolled. The last one repeats.
    faces: Vec<u8>,
    /// Whether the enemy strikes the explorer and not the other way round.
    by_enemy: bool,
}

/// `<seconds>[,<faces>[,enemy]]`, faces split by `:`, as `HEX_CRAWLER_ATTACK` takes.
fn parse_attack_hook(s: &str) -> Option<AttackHook> {
    let mut parts = s.split(',').map(str::trim);
    let seconds = parts.next()?.parse().ok()?;
    let faces = (parts.next().unwrap_or("6").split(':'))
        .map(|face| face.trim().parse().ok())
        .collect::<Option<_>>()?;
    let by_enemy = match parts.next() {
        None => false,
        Some("enemy") => true,
        Some(_) => return None,
    };
    parts.next().is_none().then_some(AttackHook {
        seconds,
        faces,
        by_enemy,
    })
}

/// Rolls these faces in order, then the last one for ever.
struct Faces(std::collections::VecDeque<u8>);

impl rng::Rng for Faces {
    fn below(&mut self, n: u32) -> u32 {
        let face = match self.0.len() {
            0 | 1 => self.0.front().copied(),
            _ => self.0.pop_front(),
        };
        (face.unwrap_or(1) as u32).clamp(1, n) - 1
    }
}

/// `HEX_CRAWLER_ATTACK`, for screenshots of a strike: the active explorer, else the first one,
/// strikes the closest enemy with its first attack, or with `enemy` that enemy strikes it. The
/// attack is made in reach or not, but a melee attacker is first put next to its victim, so with
/// `enemy` an explorer with no free hex beside them is passed over.
fn strike_for_hook(encounter: &mut Encounter, hook: &AttackHook) {
    let is_explorer = |u: &&Unit| view::is_explorer(encounter, u.id);
    let room_beside = |hex: hex::Hex| {
        (hex.neighbors().into_iter())
            .filter(|&h| encounter.board.terrain(h) == Some(board::Terrain::Open))
            .find(|&h| encounter.units.iter().all(|u| u.pos != h))
    };
    let active = encounter.active_unit().and_then(|id| encounter.unit(id));
    let explorer = (active.into_iter().chain(&encounter.units))
        .filter(is_explorer)
        .find(|u| !hook.by_enemy || room_beside(u.pos).is_some())
        .expect("an explorer to strike or be struck");
    let enemy = (encounter.units.iter())
        .filter(|u| !is_explorer(u))
        .min_by_key(|u| (u.pos.distance(explorer.pos), u.id))
        .expect("an enemy");
    let (by, at) = match hook.by_enemy {
        true => (enemy, explorer),
        false => (explorer, enemy),
    };
    let attack = match stats(by.kind).role {
        Role::Enemy(card) => card.weapon.attack(encounter.threat),
        Role::Explorer { loadout, .. } => (loadout.abilities().iter())
            .find_map(|a| match a.effect {
                ability::Effect::Attack(attack) => Some(attack),
                _ => None,
            })
            .expect("an explorer with an attack"),
    };
    let (attacker, victim, victim_hex) = (by.id, at.id, at.pos);
    let mut from = by.pos;
    if attack.table.max_distance() == attack::Reach::Hexes(1) && from.distance(victim_hex) != 1 {
        from = room_beside(victim_hex).expect("room next to the victim");
    }
    let moved = encounter.units.iter_mut().find(|u| u.id == attacker);
    moved.expect("the attacker").pos = from;
    let dice = (0..=from.distance(victim_hex))
        .rev()
        .find_map(|d| attack.table.dice_at(d))
        .expect("dice at some distance");
    let mut faces = Faces(hook.faces.iter().copied().collect());
    encounter.strike(attacker, victim, attack, dice, false, &mut faces);
}

/// One table, from its first frame until Esc (`None`) or the table ending (`Some(why)`).
/// Dropping the session closes its connections.
async fn run_table(
    mut session: Session,
    pointer: &mut Pointer,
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
    // `HEX_CRAWLER_CARD_HOVER=<n>`: ability card n, from 0, counts as hovered.
    let card_hover_hook: Option<usize> = std::env::var("HEX_CRAWLER_CARD_HOVER")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_CARD_HOVER=<n>"));
    // `HEX_CRAWLER_DIE=<n>`: select own die n, from 0, on the first play frame.
    let die_hook: Option<usize> = std::env::var("HEX_CRAWLER_DIE")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_DIE=<n>"));
    // `HEX_CRAWLER_CARD=<n>[,target]`: choose ability card n, from 0, card first on the first
    // play frame, and with `target` its first target too, so the pay banner opens.
    let card_hook: Option<(usize, bool)> = std::env::var("HEX_CRAWLER_CARD")
        .ok()
        .map(|s| parse_card_hook(&s).expect("HEX_CRAWLER_CARD=<n>[,target]"));
    // `HEX_CRAWLER_LOG_SCROLL=<n>`: scroll the log up n rows once it has been drawn.
    let log_hook: Option<i32> = std::env::var("HEX_CRAWLER_LOG_SCROLL")
        .ok()
        .map(|s| s.trim().parse().expect("HEX_CRAWLER_LOG_SCROLL=<n>"));
    // `HEX_CRAWLER_STATS=total|<round>`: open a finished encounter's stats at that page on the
    // first play frame.
    let stats_hook: Option<StatsPage> = std::env::var("HEX_CRAWLER_STATS")
        .ok()
        .map(|s| parse_stats_page(&s).expect("HEX_CRAWLER_STATS=total|<round from 1>"));
    // `HEX_CRAWLER_LOG_OPEN`: start with the log drawer open.
    let mut log_open = std::env::var("HEX_CRAWLER_LOG_OPEN").is_ok();
    let mut play_frames = 0;
    let mut lobby_frames = 0;
    let mut camera = None;
    let mut turns = TurnCamera::default();
    let mut log = LogScroll::default();
    let mut feed = LogFeed::default();
    let mut banner = RollBanner::default();
    let strike_hook = strike_hook();
    let attack_hook = std::env::var("HEX_CRAWLER_ATTACK").ok().map(|s| {
        parse_attack_hook(&s).expect("HEX_CRAWLER_ATTACK=<seconds>[,<face>[:<face>...][,enemy]]")
    });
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
            } else if log_open {
                log_open = false;
            } else {
                return None;
            }
        }
        if in_play {
            let tab = HudLayout::new(vec2(screen_width(), screen_height()), log_open)
                .with_lift(lift)
                .hit(cursor);
            let tab_clicked = clicked && tab == Some(HudHit::LogTab) && end == EndView::Banner;
            if is_key_pressed(KeyCode::L) || tab_clicked {
                log_open = !log_open;
            }
        }
        let hud = HudLayout::new(vec2(screen_width(), screen_height()), log_open);
        let mut deal = false;
        let mut command = None;
        clear_background(SKY);
        match session.screen() {
            Screen::Connecting(code) => {
                draw_backdrop(scenery, hud.screen, get_time());
                draw_connecting(code, hud.screen, fonts);
            }
            Screen::Lobby(lobby) => {
                draw_backdrop(scenery, hud.screen, get_time());
                let layout = LobbyLayout::new(hud.screen);
                let on_start = layout.start.contains(cursor);
                let start = clicked && on_start;
                let start = start || is_key_pressed(KeyCode::Enter);
                deal = lobby.control == Control::You && start;
                draw_lobby(&lobby, &layout, on_start, fonts);
                lobby_frames += 1;
                if let Some(path) = &shot
                    && lobby_frames == SHOT_FRAME
                {
                    save_shot(path);
                }
            }
            Screen::Play(play) => {
                let now = held.unwrap_or_else(get_time);
                let encounter = &play.deal.encounter;
                if framed_deal != Some(play.deal.number) {
                    framed_deal = Some(play.deal.number);
                    camera = probe_camera(probe, encounter);
                    turns = TurnCamera::default();
                    log = LogScroll::default();
                    feed = LogFeed::default();
                    banner = RollBanner::past(encounter.strikes.len());
                    lift = HandLift::default();
                    pick = CardPick::None;
                    end = EndView::Banner;
                }
                banner.update(&encounter.strikes, now);
                // The HUD as it was drawn last frame, which is what the player clicked.
                let hud = hud
                    .with_lift(lift)
                    .with_paying(pick.paying(encounter).len());
                // The view was moving under the cursor, so a click or a camera move during a
                // close-up only brings back the player's own view.
                let mut input = read_camera_input(cursor, mouse, last_mouse, &touch);
                let (log_rows, camera_wheel) = hud.split_wheel(cursor, input.wheel);
                log.scroll(log_rows);
                input.wheel = camera_wheel;
                let in_close_up = (banner.shown(&encounter.strikes, now))
                    .is_some_and(|frame| CloseUp::of(&frame).is_some());
                let click_skips = clicked && in_close_up && hud.hit(cursor).is_none();
                let clicked = clicked && !click_skips;
                if click_skips || input.moves_camera() || is_key_pressed(KeyCode::Home) {
                    banner.skip_close_ups();
                }
                let landed = banner.landed(&encounter.strikes, now);
                let finished = banner.finished(&encounter.strikes, now);
                // Input reads the real encounter; drawing shows it as the dice have revealed it.
                let shown = (encounter.as_shown(landed, finished)).map(|encounter| Deal {
                    number: play.deal.number,
                    encounter,
                    seats: play.deal.seats.clone(),
                });
                let drawn = Play {
                    deal: shown.as_ref().unwrap_or(play.deal),
                    ..play
                };
                let drawn_encounter = &drawn.deal.encounter;
                feed.update(drawn_encounter.log.len(), now);
                // The ownership gate: off your turn the cursor aims at nothing and no key
                // acts. The host checks the same rule again.
                let yours = play.control == Control::You;
                pick = pick.checked(encounter, yours);
                let uses = pick.uses(encounter);
                let hovered_card = (card_hover_hook)
                    .or_else(|| hud.with_lift(lift).hovered_card(cursor))
                    .filter(|_| yours);
                let states = ability_states(encounter, &encounter.uses(), pick, hovered_card);
                let cards = (drawn_encounter.shown_explorer())
                    .and_then(|e| stats(e.kind).loadout())
                    .map_or(0, |l| l.abilities().len());
                let raise: Vec<bool> = (0..cards)
                    .map(|i| {
                        let state = states.get(i);
                        hovered_card == Some(i)
                            || state == Some(&AbilityState::Ready)
                            || state == Some(&AbilityState::Chosen)
                    })
                    .collect();
                // A screenshot is taken a few frames in, too soon for a card to finish rising.
                match shot {
                    Some(_) => lift = HandLift::settled(&raise),
                    None => lift.step(&raise, get_frame_time()),
                }
                let hud = hud
                    .with_lift(lift)
                    .with_paying(pick.paying(encounter).len());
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
                    cam.apply(&input, get_frame_time(), &framing, hud.canvas());
                }
                let close_up = (banner.shown(&encounter.strikes, now))
                    .and_then(|frame| CloseUp::of(&frame))
                    .map(|close_up| {
                        let look = close_up.look(drawn_encounter, hud.close_up_area());
                        (close_up, look)
                    });
                let view = match &close_up {
                    Some((_, look)) => cam.close_view(&framing, hud.canvas(), look),
                    None => cam.view(&framing, hud.canvas()),
                };
                let focus = cam.target(&framing);
                if pickcheck {
                    pick_check(encounter, &view);
                }

                let held = ABILITY_KEYS.iter().position(|&(key, _)| is_key_down(key));
                let aim = match yours {
                    true => Aim::resolve(cursor, &hud, &view, encounter, &uses, held),
                    false => Aim::Nothing,
                };
                // A click on the board during a close-up only skips it, so nothing there lights.
                let aim = match aim {
                    Aim::Board { .. } if close_up.is_some() => Aim::Nothing,
                    aim => aim,
                };
                let mut end_hover = None;
                let over = matches!(encounter.phase, Phase::Over(_));
                if over {
                    deal = yours && is_key_pressed(KeyCode::R);
                }
                // The end banner shows only once the last strike has finished playing, so it
                // takes input only then.
                if let (Phase::Over(finished), Phase::Over(_)) =
                    (&encounter.phase, &drawn_encounter.phase)
                {
                    let rounds = finished.summary.rounds.len();
                    end_hover = hud.end_hit(end, finished, yours, cursor);
                    let input = [
                        (is_key_pressed(KeyCode::Tab), Some(EndInput::Toggle)),
                        (is_key_pressed(KeyCode::Right), Some(EndInput::Next)),
                        (is_key_pressed(KeyCode::Left), Some(EndInput::Previous)),
                        (clicked, end_hover),
                    ]
                    .into_iter()
                    .find_map(|(pressed, input)| input.filter(|_| pressed));
                    match input {
                        Some(EndInput::PlayAgain) => deal = yours,
                        Some(input) => end = end.after(input, rounds),
                        None => {}
                    }
                }
                if !over && yours {
                    command = read_keyboard_command(encounter);
                    if let Some(Command::SelectDie(_)) = command {
                        pick = CardPick::None;
                    } else if clicked {
                        (pick, command) = pick.click(aim, encounter);
                    }
                }

                let hidden = close_up.as_ref().map_or(vec![], |(c, _)| c.hidden_units());
                set_camera(&view);
                draw_world(
                    drawn_encounter,
                    scenery,
                    focus,
                    &uses,
                    pick.ring(aim),
                    &hidden,
                    art,
                    &view,
                );
                set_default_camera();
                let struck = close_up.as_ref().map(|(c, _)| c.strike.before.victim.id);
                draw_nameplates(&drawn, &view, &hud, struck, fonts);
                if let Some((close_up, look)) = &close_up {
                    draw_close_up(&drawn, close_up, look, &view, scenery, &hud, art, fonts);
                }
                let hover_at = match hover_hook {
                    Some(n) => hud
                        .initiative_cards(drawn_encounter)
                        .nth(n)
                        .map(|(_, _, r)| r.center()),
                    None => Some(cursor),
                };
                let hovered = hover_at.and_then(|at| hud.hovered_enemy(drawn_encounter, at));
                let roll = match &strike_hook {
                    Some((sample, seconds)) => {
                        let sample = std::slice::from_ref(sample);
                        let mut banner = RollBanner::default();
                        banner.update(sample, 0.0);
                        banner.shown(sample, *seconds)
                    }
                    None => banner.shown(&encounter.strikes, now),
                };
                let state = HudState {
                    log: &mut log,
                    feed: &feed,
                    now,
                    roll,
                    end,
                    end_hover,
                    pick,
                    hovered_card,
                };
                draw_hud(&drawn, &hud, aim, art, fonts, hovered, state);
                draw_cursor_label(&aim.label(&uses, encounter), cursor, &hud, fonts);
                play_frames += 1;
                if play_frames == 1 {
                    if let (Some(n), true) = (die_hook, yours) {
                        command = Some(Command::SelectDie(DieRef::Own(n)));
                    }
                    if let (Some((n, target)), true) = (card_hook, yours) {
                        pick = pick.click(Aim::Hud(HudHit::Card(n)), encounter).0;
                        let first = encounter.uses_of(n).into_iter().min_by_key(|u| u.target);
                        if let (CardPick::Card { explorer, .. }, Some(chosen), true) =
                            (pick, first, target)
                        {
                            pick = CardPick::Target { explorer, chosen };
                        }
                    }
                    log.scroll(log_hook.unwrap_or(0));
                    if let Some(page) = stats_hook {
                        end = EndView::Stats(page);
                    }
                }
                if let Some(path) = &shot
                    && play_frames == SHOT_FRAME
                {
                    save_shot(path);
                }
            }
        }
        last_mouse = mouse;
        if let Some(hook) = &attack_hook
            && play_frames == 1
            && held.is_none()
            && let Some(encounter) = session.solo_encounter_mut()
        {
            strike_for_hook(encounter, hook);
            let now = get_time();
            banner.update(&encounter.strikes, now);
            held = Some(now + hook.seconds);
        }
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
    fn stats_page_parses_total_or_a_round_from_1() {
        assert_eq!(parse_stats_page("total"), Some(StatsPage::Total));
        assert_eq!(parse_stats_page(" 2 "), Some(StatsPage::Round(1)));
        for bad in ["", "0", "-1", "all"] {
            assert_eq!(parse_stats_page(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn card_hook_parses_a_slot_and_an_optional_target() {
        assert_eq!(parse_card_hook("0"), Some((0, false)));
        assert_eq!(parse_card_hook(" 2,target"), Some((2, true)));
        for bad in ["", "x", "1,hex", "1,"] {
            assert_eq!(parse_card_hook(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn attack_hook_parses_seconds_then_faces_then_the_enemy_striking() {
        let hook = |seconds, faces: &[u8], by_enemy| {
            Some(AttackHook {
                seconds,
                faces: faces.to_vec(),
                by_enemy,
            })
        };
        assert_eq!(parse_attack_hook("1.5"), hook(1.5, &[6], false));
        assert_eq!(parse_attack_hook("0.6,2"), hook(0.6, &[2], false));
        assert_eq!(
            parse_attack_hook(" 2, 5:1 ,enemy"),
            hook(2.0, &[5, 1], true)
        );
        for bad in ["", "x", "1,", "1,6:", "1,6,foe", "1,6,enemy,1", "1,enemy"] {
            assert_eq!(parse_attack_hook(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn size_parses_width_x_height() {
        assert_eq!(parse_size(" 800x600 "), Some((800, 600)));
        for bad in ["", "800", "800x", "ax600", "800*600"] {
            assert_eq!(parse_size(bad), None, "{bad:?}");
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
