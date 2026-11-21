mod game;
mod hex;
mod hud;
mod view;

use std::collections::HashSet;

use game::{Game, Kind, Phase, Rng, stats};
use hex::Hex;
use macroquad::prelude::*;

const HEX_SIZE: f32 = 28.0;
const BOARD_AREA: Rect = Rect {
    x: 10.0,
    y: 80.0,
    w: 880.0,
    h: 560.0,
};
const DIE_SIZE: f32 = 64.0;
const DICE_ORIGIN: Vec2 = vec2(30.0, 670.0);
const END_BUTTON: Rect = Rect {
    x: 340.0,
    y: 680.0,
    w: 190.0,
    h: 44.0,
};

const FLOOR: Color = Color::new(0.20, 0.21, 0.25, 1.0);
const FLOOR_EDGE: Color = Color::new(0.30, 0.32, 0.37, 1.0);
const EXPLORER: Color = Color::new(0.25, 0.60, 0.95, 1.0);
const DRONE: Color = Color::new(0.90, 0.35, 0.30, 1.0);
const MOVE_HINT: Color = Color::new(0.30, 0.80, 0.45, 0.55);
const ATTACK_HINT: Color = Color::new(1.0, 0.80, 0.20, 1.0);
const PANEL: Color = Color::new(0.12, 0.12, 0.15, 1.0);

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

/// Screen offset that centres the board's hexes inside `BOARD_AREA`.
fn board_origin(game: &Game) -> Vec2 {
    let pts: Vec<(f32, f32)> = game
        .board
        .floor
        .iter()
        .map(|h| h.to_pixel(HEX_SIZE))
        .collect();
    let min_x = pts.iter().map(|p| p.0).fold(f32::MAX, f32::min);
    let max_x = pts.iter().map(|p| p.0).fold(f32::MIN, f32::max);
    let min_y = pts.iter().map(|p| p.1).fold(f32::MAX, f32::min);
    let max_y = pts.iter().map(|p| p.1).fold(f32::MIN, f32::max);
    vec2(
        BOARD_AREA.x + BOARD_AREA.w / 2.0 - (min_x + max_x) / 2.0,
        BOARD_AREA.y + BOARD_AREA.h / 2.0 - (min_y + max_y) / 2.0,
    )
}

fn hex_center(origin: Vec2, h: Hex) -> Vec2 {
    let (x, y) = h.to_pixel(HEX_SIZE);
    origin + vec2(x, y)
}

fn die_rect(i: usize) -> Rect {
    Rect::new(
        DICE_ORIGIN.x + i as f32 * (DIE_SIZE + 12.0),
        DICE_ORIGIN.y,
        DIE_SIZE,
        DIE_SIZE,
    )
}

fn kind_color(kind: Kind) -> Color {
    match kind {
        Kind::Explorer => EXPLORER,
        Kind::Drone => DRONE,
    }
}

fn short_label(kind: Kind, id: u32) -> String {
    match kind {
        Kind::Explorer => format!("E{id}"),
        Kind::Drone => format!("D{id}"),
    }
}

fn draw_die(rect: Rect, value: u8, spent: bool, selected: bool) {
    let (face, pip) = if spent {
        (GRAY, DARKGRAY)
    } else {
        (WHITE, BLACK)
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, face);
    if selected {
        draw_rectangle_lines(
            rect.x - 3.0,
            rect.y - 3.0,
            rect.w + 6.0,
            rect.h + 6.0,
            4.0,
            ATTACK_HINT,
        );
    }
    let c = rect.center();
    let o = rect.w * 0.27;
    let pips: &[(f32, f32)] = match value {
        1 => &[(0.0, 0.0)],
        2 => &[(-1.0, -1.0), (1.0, 1.0)],
        3 => &[(-1.0, -1.0), (0.0, 0.0), (1.0, 1.0)],
        4 => &[(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)],
        5 => &[
            (-1.0, -1.0),
            (1.0, -1.0),
            (0.0, 0.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
        _ => &[
            (-1.0, -1.0),
            (1.0, -1.0),
            (-1.0, 0.0),
            (1.0, 0.0),
            (-1.0, 1.0),
            (1.0, 1.0),
        ],
    };
    for (dx, dy) in pips {
        draw_circle(c.x + dx * o, c.y + dy * o, rect.w * 0.08, pip);
    }
}

fn draw_board(game: &Game, origin: Vec2, moves: &HashSet<Hex>, attacks: &[u32]) {
    for &h in &game.board.floor {
        let c = hex_center(origin, h);
        draw_poly(c.x, c.y, 6, HEX_SIZE - 1.0, 30.0, FLOOR);
        draw_poly_lines(c.x, c.y, 6, HEX_SIZE - 1.0, 30.0, 1.5, FLOOR_EDGE);
        if moves.contains(&h) {
            draw_poly(c.x, c.y, 6, HEX_SIZE - 4.0, 30.0, MOVE_HINT);
        }
    }
    let active = game.active_unit();
    for u in &game.units {
        let c = hex_center(origin, u.pos);
        if attacks.contains(&u.id) {
            draw_poly_lines(c.x, c.y, 6, HEX_SIZE - 3.0, 30.0, 4.0, ATTACK_HINT);
        }
        draw_circle(c.x, c.y, HEX_SIZE * 0.6, kind_color(u.kind));
        if active == Some(u.id) {
            draw_circle_lines(c.x, c.y, HEX_SIZE * 0.6 + 3.0, 3.0, WHITE);
        }
        let label = short_label(u.kind, u.id);
        let dims = measure_text(&label, None, 18, 1.0);
        draw_text(&label, c.x - dims.width / 2.0, c.y + 2.0, 18.0, BLACK);
        let max = stats(u.kind).max_hp;
        let pip_w = 7.0;
        let start = c.x - (max as f32 * pip_w) / 2.0;
        for i in 0..max {
            let color = if i < u.hp {
                GREEN
            } else {
                Color::new(0.3, 0.1, 0.1, 1.0)
            };
            draw_rectangle(start + i as f32 * pip_w, c.y + 7.0, pip_w - 2.0, 5.0, color);
        }
    }
}

fn draw_initiative(game: &Game) {
    draw_text(
        format!("Round {}", game.round.number),
        20.0,
        42.0,
        26.0,
        WHITE,
    );
    let mut x = 130.0;
    for (i, &id) in game.round.order.iter().enumerate() {
        let Some(u) = game.unit(id) else { continue };
        let rect = Rect::new(x, 15.0, 52.0, 44.0);
        let mut color = kind_color(u.kind);
        if i < game.round.index {
            color.a = 0.35;
        }
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, color);
        if game.active_unit() == Some(id) {
            draw_rectangle_lines(
                rect.x - 3.0,
                rect.y - 3.0,
                rect.w + 6.0,
                rect.h + 6.0,
                4.0,
                WHITE,
            );
        }
        draw_text(
            short_label(u.kind, id),
            rect.x + 10.0,
            rect.y + 29.0,
            24.0,
            BLACK,
        );
        x += 62.0;
    }
}

fn draw_side_panel(game: &Game) {
    let x = 905.0;
    draw_rectangle(x, 80.0, 365.0, 560.0, PANEL);
    draw_text("Log", x + 14.0, 108.0, 24.0, WHITE);
    for (i, line) in game.log.iter().rev().take(6).rev().enumerate() {
        draw_text(line, x + 14.0, 140.0 + i as f32 * 24.0, 18.0, LIGHTGRAY);
    }
    let status = match &game.phase {
        Phase::ExplorerActivation { unit, .. } => {
            format!("{}'s activation", game.unit(*unit).unwrap().label())
        }
        Phase::EnemyActivation { unit, .. } => {
            format!("{} is acting...", game.unit(*unit).unwrap().label())
        }
        Phase::Victory => "VICTORY! Press R to play again".into(),
        Phase::Defeat => "DEFEAT. Press R to try again".into(),
    };
    draw_text(&status, x + 14.0, 320.0, 20.0, YELLOW);
    let rules = [
        "Move: any die, up to 3 hexes",
        "Attack: die 3+ vs adjacent drone",
        "  1 damage, 2 on a 6",
        "Drones: move 2, hit on 4+",
    ];
    for (i, line) in rules.iter().enumerate() {
        draw_text(line, x + 14.0, 370.0 + i as f32 * 22.0, 18.0, GRAY);
    }
}

fn draw_controls(game: &Game) {
    if let Phase::ExplorerActivation {
        dice, selected_die, ..
    } = &game.phase
    {
        for (i, d) in dice.iter().enumerate() {
            draw_die(die_rect(i), d.value, d.spent, *selected_die == Some(i));
        }
        let hover = END_BUTTON.contains(mouse_position().into());
        let fill = if hover {
            Color::new(0.45, 0.30, 0.20, 1.0)
        } else {
            Color::new(0.35, 0.22, 0.15, 1.0)
        };
        draw_rectangle(END_BUTTON.x, END_BUTTON.y, END_BUTTON.w, END_BUTTON.h, fill);
        draw_rectangle_lines(
            END_BUTTON.x,
            END_BUTTON.y,
            END_BUTTON.w,
            END_BUTTON.h,
            2.0,
            ORANGE,
        );
        draw_text(
            "End Activation",
            END_BUTTON.x + 18.0,
            END_BUTTON.y + 29.0,
            26.0,
            WHITE,
        );
    }
    draw_text(
        "Click a die (or 1-4), then a green hex to move or a gold-outlined drone to attack. Space ends the activation.",
        20.0,
        780.0,
        20.0,
        GRAY,
    );
}

fn handle_input(game: &mut Game, origin: Vec2, rng: &mut MacroRng) {
    if matches!(game.phase, Phase::Victory | Phase::Defeat) {
        if is_key_pressed(KeyCode::R) {
            *game = Game::new(rng);
        }
        return;
    }
    if !matches!(game.phase, Phase::ExplorerActivation { .. }) {
        return;
    }
    if is_key_pressed(KeyCode::Space) {
        game.end_activation(rng);
        return;
    }
    for (i, key) in [KeyCode::Key1, KeyCode::Key2, KeyCode::Key3, KeyCode::Key4]
        .into_iter()
        .enumerate()
    {
        if is_key_pressed(key) {
            game.select_die(i);
        }
    }
    if !is_mouse_button_pressed(MouseButton::Left) {
        return;
    }
    let mouse: Vec2 = mouse_position().into();
    if END_BUTTON.contains(mouse) {
        game.end_activation(rng);
        return;
    }
    if let Some(i) = (0..4).find(|&i| die_rect(i).contains(mouse)) {
        game.select_die(i);
        return;
    }
    let local = mouse - origin;
    let hex = Hex::from_pixel(local.x, local.y, HEX_SIZE);
    // Invalid clicks are simply ignored; the highlights already show what is legal.
    match game.unit_at(hex).map(|u| u.id) {
        Some(target) => {
            let _ = game.try_attack(target);
        }
        None => {
            let _ = game.try_move(hex);
        }
    }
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
    loop {
        let origin = board_origin(&game);
        handle_input(&mut game, origin, &mut rng);
        game.update(get_frame_time(), &mut rng);

        clear_background(Color::new(0.07, 0.07, 0.09, 1.0));
        let moves = game.move_targets();
        let attacks = game.attack_targets();
        draw_initiative(&game);
        draw_board(&game, origin, &moves, &attacks);
        draw_side_panel(&game);
        draw_controls(&game);
        next_frame().await;
    }
}
