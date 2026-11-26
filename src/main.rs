#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ability;
mod assets;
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
#[allow(dead_code)]
mod net;
mod render;
mod rng;
mod roster;
#[allow(dead_code)]
mod table;
mod view;
mod walls;

use game::{Game, Phase};
use hud::{ABILITY_KEYS, Aim, Command, HudLayout};
use macroquad::prelude::*;
use render::{Art, SKY, Scenery, draw_cursor_label, draw_hud, draw_nameplates, draw_world};
use rng::Rng;
use roster::MAX_ACTION_DICE;
use view::{CameraInput, Framing, Look, OrbitCamera};

struct MacroRng;

impl Rng for MacroRng {
    fn below(&mut self, n: u32) -> u32 {
        macroquad::rand::gen_range(0, n)
    }
}

fn window_conf() -> Conf {
    Conf {
        window_title: "Hex Crawler".into(),
        window_width: 1280,
        window_height: 800,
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
    die_keys
        .into_iter()
        .position(is_key_pressed)
        .map(Command::SelectDie)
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
    let clock = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
    };
    let seed = std::env::var("HEX_CRAWLER_SEED")
        .ok()
        .map(|s| parse_seed(&s).expect("HEX_CRAWLER_SEED=<u64>"))
        .unwrap_or_else(clock);
    eprintln!("seed {seed}");
    macroquad::rand::srand(seed);
    let mut rng = MacroRng;
    let mut game = Game::new(&mut rng);
    let scenery = Scenery::load();
    let art = Art::load();
    if let Ok(l) = std::env::var("HEX_CRAWLER_LOOK") {
        Look::set(Look::parse(&l).expect("HEX_CRAWLER_LOOK=orbs|standees|tokens"));
    }
    let probe = std::env::var("HEX_CRAWLER_PROBE")
        .ok()
        .map(|s| parse_probe(&s).expect("HEX_CRAWLER_PROBE=yaw,pitch,zoom"));
    // Prototype screenshot hooks: put the second explorer on the first one's hex, and aim a
    // probe camera at the explorers.
    if std::env::var("HEX_CRAWLER_STACK").is_ok() {
        let explorers: Vec<usize> = (0..game.units.len())
            .filter(|&i| view::is_explorer(&game, game.units[i].id))
            .collect();
        game.units[explorers[1]].pos = game.units[explorers[0]].pos;
    }
    let mut probe = probe;
    if let (Some(cam), Ok(_)) = (probe.as_mut(), std::env::var("HEX_CRAWLER_FOCUS")) {
        let at = view::placements(&game)
            .iter()
            .filter(|p| view::is_explorer(&game, p.id))
            .map(|p| p.base())
            .fold((Vec3::ZERO, 0.0), |(sum, n), b| (sum + b, n + 1.0));
        cam.focus(&Framing::of(&game.board), at.0 / at.1);
    }
    let mut camera = probe; // otherwise framed on the first frame, when the live size is known
    let mut last_cursor: Vec2 = mouse_position().into();
    loop {
        let hud = HudLayout::new(vec2(screen_width(), screen_height()));
        let framing = Framing::of(&game.board);
        let framed = || OrbitCamera::framed(&framing, &game.board, hud.canvas());
        let cam = camera.get_or_insert_with(framed);
        let cursor: Vec2 = mouse_position().into();
        if probe.is_none() {
            if is_key_pressed(KeyCode::Home) {
                *cam = framed();
            }
            cam.apply(
                &read_camera_input(cursor, last_cursor),
                get_frame_time(),
                &framing,
                hud.canvas(),
            );
        }
        last_cursor = cursor;
        if is_key_pressed(KeyCode::P) {
            Look::set(Look::current().next());
        }
        let view = cam.view(&framing, hud.canvas());
        let focus = cam.target(&framing);
        if std::env::var("HEX_CRAWLER_PICKCHECK").is_ok() {
            let start = view::Look::current();
            for look in [Look::Orbs, Look::Standees, Look::Tokens] {
                Look::set(look);
                for p in view::placements(&game) {
                    if !view::is_explorer(&game, p.id) {
                        continue;
                    }
                    let at = match look {
                        Look::Orbs => p.centre,
                        Look::Standees => {
                            p.base() + vec3(0.0, 0.6 * view::standee_height(p.radius), 0.0)
                        }
                        Look::Tokens => vec3(p.centre.x, view::TOKEN_Y, p.centre.z),
                    };
                    let hit = view.project(at).and_then(|px| view.pick(px, &game));
                    eprintln!("pickcheck {} unit {} -> {:?}", look.name(), p.id, hit);
                }
            }
            Look::set(start);
            std::process::exit(0);
        }

        // One resolution per frame: hover feedback and the click both read it.
        let uses = game.uses();
        let held = ABILITY_KEYS.iter().position(|&(key, _)| is_key_down(key));
        let aim = Aim::resolve(cursor, &hud, &view, &game, &uses, held);
        let label = aim.label(&uses, &game);
        if matches!(game.phase, Phase::Victory | Phase::Defeat) {
            if is_key_pressed(KeyCode::R) {
                game = Game::new(&mut rng);
                camera = probe;
            }
        } else {
            let command = read_keyboard_command(&game).or_else(|| {
                is_mouse_button_pressed(MouseButton::Left)
                    .then(|| aim.click())
                    .flatten()
            });
            if let Some(c) = command {
                c.apply(&mut game, &mut rng);
            }
        }
        game.update(get_frame_time(), &mut rng);

        let uses = game.uses();

        clear_background(SKY);
        set_camera(&view);
        draw_world(&game, &scenery, focus, &uses, aim.hover(), &art, view.eye);
        set_default_camera();
        draw_nameplates(&game, &view, &hud);
        draw_hud(&game, &hud, aim, &art);
        if let Some(label) = &label {
            draw_cursor_label(label, cursor, &hud);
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
