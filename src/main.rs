mod ability;
mod attack;
mod baked;
mod board;
mod deployment;
mod drones;
mod floor;
mod game;
mod hex;
mod hud;
mod lighting;
mod map;
mod prof;
mod render;
mod rng;
mod view;
mod walls;

use game::{Game, Phase};
use hud::{ABILITY_KEYS, Aim, Command, HudLayout};
use macroquad::prelude::*;
use render::{SKY, SphereMesh, draw_cursor_label, draw_hud, draw_nameplates, draw_world};
use rng::Rng;
use view::{CameraInput, Framing, OrbitCamera};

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
        platform: macroquad::miniquad::conf::Platform {
            swap_interval: std::env::var("HEX_CRAWLER_BENCH").ok().map(|_| 0),
            ..Default::default()
        },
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
    [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4]
        .into_iter()
        .position(is_key_pressed)
        .map(Command::SelectDie)
}

#[macroquad::main(window_conf)]
async fn main() {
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
    let spheres = SphereMesh::new(12, 20);
    let floor = floor::FloorModels::load().await;
    let walls = walls::WallModels::load().await;
    let drones = drones::DroneModels::load().await;
    let lighting = lighting::Lighting::load().await;
    let shot = std::env::var("HEX_CRAWLER_SHOT").ok();
    let mut frame = 0u32;
    let bench: Option<u32> = std::env::var("HEX_CRAWLER_BENCH")
        .ok()
        .map(|s| s.parse().unwrap());
    let mut frame_times: Vec<f64> = Vec::new();
    let mut last_frame = std::time::Instant::now();
    let probe = std::env::var("HEX_CRAWLER_PROBE")
        .ok()
        .map(|s| parse_probe(&s).expect("HEX_CRAWLER_PROBE=yaw,pitch,zoom"));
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
        let view = cam.view(&framing, hud.canvas());
        let focus = cam.target(&framing);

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
        if bench.is_none() {
            game.update(get_frame_time(), &mut rng);
        }

        let uses = game.uses();

        clear_background(SKY);
        set_camera(&view);
        let t = std::time::Instant::now();
        if std::env::var("HEX_CRAWLER_UNLIT").is_err() {
            lighting.begin(&game, focus);
        }
        prof::add("lights", t);
        draw_world(
            &game,
            &spheres,
            &floor,
            &walls,
            &drones,
            &lighting,
            &uses,
            aim.hover(),
        );
        set_default_camera();
        let t = std::time::Instant::now();
        draw_nameplates(&game, &view, &hud);
        draw_hud(&game, &hud, aim);
        if let Some(label) = &label {
            draw_cursor_label(label, cursor, &hud);
        }
        prof::add("hud", t);
        frame += 1;
        if let Some(n) = bench {
            let now = std::time::Instant::now();
            if frame > 30 {
                frame_times.push((now - last_frame).as_secs_f64() * 1000.0);
            }
            last_frame = now;
            if frame == 30 {
                prof::reset();
            }
            if frame == 30 + n {
                eprintln!("screen {}x{}", screen_width(), screen_height());
                prof::report(n, &frame_times);
                std::process::exit(0);
            }
        }
        if let Some(path) = &shot
            && frame == 10
        {
            get_screen_data().export_png(path);
            std::process::exit(0);
        }
        let t = std::time::Instant::now();
        next_frame().await;
        prof::add("next_frame", t);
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
