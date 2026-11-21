mod game;
mod hex;
mod hud;
mod render;
mod view;

use game::{Game, Phase, Rng};
use hud::{Aim, Command, HudLayout};
use macroquad::prelude::*;
use render::{SKY, SphereMesh, draw_hud, draw_nameplates, draw_world};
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
        ..Default::default()
    }
}

/// Right-drag orbits, middle-drag pans, wheel zooms, arrows orbit, `-`/`=` zoom.
/// Pure device reads, no policy.
fn read_camera_input(cursor: Vec2, last_cursor: Vec2) -> CameraInput {
    let axis = |neg: KeyCode, pos: KeyCode| is_key_down(pos) as i8 as f32 - is_key_down(neg) as i8 as f32;
    let drag = |button| if is_mouse_button_down(button) { cursor - last_cursor } else { Vec2::ZERO };
    CameraInput {
        cursor,
        orbit_drag_px: drag(MouseButton::Right),
        pan_drag_px: drag(MouseButton::Middle),
        key_orbit: vec2(axis(KeyCode::Left, KeyCode::Right), axis(KeyCode::Up, KeyCode::Down)),
        wheel: mouse_wheel().1,
        key_zoom: axis(KeyCode::Minus, KeyCode::Equal),
    }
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
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    macroquad::rand::srand(seed);
    let mut rng = MacroRng;
    let mut game = Game::new(&mut rng);
    let spheres = SphereMesh::new(12, 20);
    let mut camera: Option<OrbitCamera> = None; // framed on the first frame, when the live size is known
    let mut last_cursor: Vec2 = mouse_position().into();
    loop {
        let hud = HudLayout::new(vec2(screen_width(), screen_height()));
        let framing = Framing::of(&game.board);
        let framed = || OrbitCamera::framed(&framing, &game.board.floor, hud.canvas());
        let cam = camera.get_or_insert_with(framed);
        if is_key_pressed(KeyCode::Home) {
            *cam = framed();
        }
        let cursor: Vec2 = mouse_position().into();
        cam.apply(&read_camera_input(cursor, last_cursor), get_frame_time(), &framing, hud.canvas());
        last_cursor = cursor;
        let view = cam.view(&framing, hud.canvas());

        // One resolution per frame: hover feedback and the click both read it.
        let aim = Aim::resolve(cursor, &hud, &view, &game);
        if matches!(game.phase, Phase::Victory | Phase::Defeat) {
            if is_key_pressed(KeyCode::R) {
                game = Game::new(&mut rng);
            }
        } else {
            let command = read_keyboard_command(&game)
                .or_else(|| is_mouse_button_pressed(MouseButton::Left).then(|| aim.click()).flatten());
            if let Some(c) = command {
                c.apply(&mut game, &mut rng);
            }
        }
        game.update(get_frame_time(), &mut rng);

        let moves = game.move_targets();
        let attacks = game.attack_targets();
        let hover = if let Aim::Board(p) = aim { Some(p) } else { None };

        clear_background(SKY);
        set_camera(&view);
        draw_world(&game, &spheres, &moves, &attacks, hover);
        set_default_camera();
        draw_nameplates(&game, &view, &hud);
        draw_hud(&game, &hud, aim);
        next_frame().await;
    }
}
