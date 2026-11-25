//! Immediate-mode drawing. No decisions live here: positions come from `view`, rects from `hud`,
//! rules from `game`. Three passes per frame: 3D world, projected nameplates, 2D HUD.

use std::collections::HashSet;
use std::f32::consts::{PI, TAU};

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::ability::{Effect, HealReach, Target};
use crate::board::Terrain;
use crate::game::{
    AbilityUse, DRONE_MAX_MOVE_DISTANCE, DRONE_MIN_HIT_ROLL, Game, Kind, Phase, Turn, UnitId, stats,
};
use crate::hud::{Aim, HudHit, HudLayout, wrap};
use crate::roster::Rgb;
use crate::view::{HEX_R, Pick, View, placements, wall_span, world_of};

const TILE_DEPTH: f32 = 0.25;
const INLAY_LIFT: f32 = 0.015; // tile top face rises this far above y = 0
const HINT_Y: f32 = INLAY_LIFT + 0.012; // every flat overlay sits at or above this

const PIECE_INLAYS: [Color; 4] = [
    Color::new(0.20, 0.21, 0.25, 1.0),
    Color::new(0.25, 0.23, 0.27, 1.0),
    Color::new(0.18, 0.24, 0.25, 1.0),
    Color::new(0.25, 0.24, 0.21, 1.0),
];
const FLOOR_EDGE: Color = Color::new(0.30, 0.32, 0.37, 1.0);
const BLOCK: Color = Color::new(0.42, 0.37, 0.31, 1.0);
const BLOCK_TOP: Color = Color::new(0.62, 0.56, 0.46, 1.0);
const BLOCK_HEIGHT: f32 = 0.30;
const WALL: Color = Color::new(0.47, 0.42, 0.35, 1.0);
const WALL_TOP: Color = Color::new(0.70, 0.64, 0.53, 1.0);
const WALL_HEIGHT: f32 = 0.16;
const WALL_THICK: f32 = 0.10 * HEX_R;
const MOVE_HINT: Color = Color::new(0.30, 0.80, 0.45, 0.55);
const ATTACK_HINT: Color = Color::new(1.0, 0.80, 0.20, 1.0);
const HEAL_HINT: Color = Color::new(0.25, 0.85, 0.80, 1.0);
const HEAL_FRIENDS_HINT: Color = Color::new(0.72, 0.52, 1.0, 1.0);
const SHADOW: Color = Color::new(0.0, 0.0, 0.0, 0.35);
const PANEL: Color = Color::new(0.12, 0.12, 0.15, 1.0);
pub const SKY: Color = Color::new(0.07, 0.07, 0.09, 1.0);

pub fn kind_color(kind: Kind) -> Color {
    let Rgb(r, g, b) = stats(kind).color;
    Color::from_rgba(r, g, b, 255)
}

fn hint_color(effect: Effect) -> Color {
    match effect {
        Effect::Move { .. } => MOVE_HINT,
        Effect::Attack(_) => ATTACK_HINT,
        Effect::Heal {
            reach: HealReach::SelfOnly,
            ..
        } => HEAL_HINT,
        Effect::Heal {
            reach: HealReach::Friends { .. },
            ..
        } => HEAL_FRIENDS_HINT,
    }
}

/// A unit sphere with world-fixed Lambert light baked into vertex colours (macroquad has no
/// lighting, so a flat `draw_sphere` would read as a disc). Built once, drawn per unit.
pub struct SphereMesh {
    /// Unit-sphere position and light intensity per vertex.
    verts: Vec<(Vec3, f32)>,
    indices: Vec<u16>,
}

impl SphereMesh {
    pub fn new(rings: u16, slices: u16) -> SphereMesh {
        let light = vec3(-0.4, 0.8, 0.45).normalize();
        let mut verts = Vec::new();
        for i in 0..=rings {
            let lat = PI * i as f32 / rings as f32 - PI / 2.0;
            for j in 0..slices {
                let lon = TAU * j as f32 / slices as f32;
                let n = vec3(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin());
                verts.push((n, 0.40 + 0.60 * n.dot(light).max(0.0)));
            }
        }
        let mut indices = Vec::new();
        for i in 0..rings {
            for j in 0..slices {
                let a = i * slices + j;
                let b = i * slices + (j + 1) % slices;
                let (c, d) = (a + slices, b + slices);
                indices.extend([a, b, d, a, d, c]);
            }
        }
        SphereMesh { verts, indices }
    }

    pub fn draw(&self, centre: Vec3, radius: f32, tint: Color) {
        let vertices = self
            .verts
            .iter()
            .map(|&(n, l)| {
                let c = Color::new(tint.r * l, tint.g * l, tint.b * l, 1.0);
                Vertex::new2(centre + n * radius, Vec2::ZERO, c)
            })
            .collect();
        draw_mesh(&Mesh {
            vertices,
            indices: self.indices.clone(),
            texture: None,
        });
    }
}

/// Flat annulus on the y = `y` plane: a hex ring (`sides == 6`, corners as `hex_corner`) or a
/// round one. Triangles, so it has real thickness (GL lines are 1px).
fn flat_ring(centre: Vec3, r_in: f32, r_out: f32, sides: usize, y: f32, color: Color) {
    let at = |k: usize, r: f32| {
        let a = k as f32 * TAU / sides as f32;
        centre + vec3(a.sin() * r, y - centre.y, a.cos() * r)
    };
    let mut vertices = Vec::new();
    let mut indices: Vec<u16> = Vec::new();
    for k in 0..sides {
        vertices.push(Vertex::new2(at(k, r_out), Vec2::ZERO, color));
        vertices.push(Vertex::new2(at(k, r_in), Vec2::ZERO, color));
        let (o0, i0) = (2 * k as u16, 2 * k as u16 + 1);
        let (o1, i1) = (
            (2 * ((k + 1) % sides)) as u16,
            (2 * ((k + 1) % sides)) as u16 + 1,
        );
        indices.extend([o0, i0, i1, o0, i1, o1]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

/// Darker sides under a lighter cap, since macroquad has no lighting.
fn draw_wall(from: Vec3, to: Vec3) {
    let along = (to - from).normalize();
    let across = vec3(-along.z, 0.0, along.x) * (WALL_THICK / 2.0);
    let corner_overlap = along * WALL_THICK / 2.0;
    let (start, end) = (from - corner_overlap, to + corner_overlap);
    let footprint = [start - across, start + across, end + across, end - across];
    let up = vec3(0.0, WALL_HEIGHT, 0.0);
    let vertex = |at: Vec3, color: Color| Vertex::new2(at, Vec2::ZERO, color);
    let mut vertices: Vec<Vertex> = footprint.iter().map(|&c| vertex(c, WALL)).collect();
    vertices.extend(footprint.iter().map(|&c| vertex(c + up, WALL)));
    vertices.extend(footprint.iter().map(|&c| vertex(c + up, WALL_TOP)));
    let mut indices: Vec<u16> = Vec::new();
    for i in 0..4 {
        let j = (i + 1) % 4;
        indices.extend([i, j, 4 + j, i, 4 + j, 4 + i]);
    }
    indices.extend([8, 9, 10, 8, 10, 11]);
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

fn flat_disc(centre: Vec3, r: f32, y: f32, color: Color) {
    draw_cylinder_ex(
        vec3(centre.x, y, centre.z),
        r,
        r,
        0.004,
        None,
        color,
        DrawCylinderParams {
            sides: 20,
            ..Default::default()
        },
    );
}

/// Pass 1, under `set_camera(view)`. Opaque first (tiles, cover, spheres), translucent last
/// (hints, shadows, rings): the depth buffer is written by everything, so order is the contract.
pub fn draw_world(game: &Game, spheres: &SphereMesh, uses: &[AbilityUse], hover: Option<Pick>) {
    let hex = DrawCylinderParams {
        sides: 6,
        ..Default::default()
    };
    for (h, cell) in game.board.cells() {
        let c = world_of(h);
        let inlay = PIECE_INLAYS[cell.piece as usize % PIECE_INLAYS.len()];
        draw_cylinder_ex(
            c - vec3(0.0, TILE_DEPTH, 0.0),
            0.97 * HEX_R,
            0.97 * HEX_R,
            TILE_DEPTH,
            None,
            FLOOR_EDGE,
            hex.clone(),
        );
        draw_cylinder_ex(
            c,
            0.90 * HEX_R,
            0.90 * HEX_R,
            INLAY_LIFT,
            None,
            inlay,
            hex.clone(),
        );
        if cell.terrain == Terrain::Blocked {
            // macroquad has no lighting: a lighter cap over darker sides reads as a solid block.
            let base = c + vec3(0.0, INLAY_LIFT, 0.0);
            draw_cylinder_ex(
                base,
                0.62 * HEX_R,
                0.62 * HEX_R,
                BLOCK_HEIGHT,
                None,
                BLOCK,
                hex.clone(),
            );
            draw_cylinder_ex(
                base + vec3(0.0, BLOCK_HEIGHT, 0.0),
                0.62 * HEX_R,
                0.62 * HEX_R,
                0.01,
                None,
                BLOCK_TOP,
                hex.clone(),
            );
        }
    }
    for e in game.board.cover_edges() {
        let (from, to) = wall_span(e);
        draw_wall(from, to);
    }
    let placed = placements(game);
    for p in &placed {
        spheres.draw(
            p.centre,
            p.radius,
            kind_color(game.unit(p.id).unwrap().kind),
        );
    }

    // Translucent pass. One mark per target, in the colour of the ability a plain click uses.
    let abilities = game.active_loadout().map_or(&[][..], |l| l.abilities());
    let mut marked = HashSet::new();
    let marks: Vec<(Target, Color)> = uses
        .iter()
        .filter(|u| marked.insert(u.target))
        .map(|u| (u.target, hint_color(abilities[u.ability].effect)))
        .collect();
    for &(target, color) in &marks {
        if let Target::Hex(h) = target {
            draw_cylinder_ex(
                world_of(h) + vec3(0.0, INLAY_LIFT, 0.0),
                0.78 * HEX_R,
                0.78 * HEX_R,
                0.01,
                None,
                color,
                hex.clone(),
            );
        }
    }
    let active = game.active_unit();
    for p in &placed {
        let (g, r) = (p.base(), p.radius);
        flat_disc(g, 0.9 * r, HINT_Y, SHADOW);
        if let Some(&(_, color)) = marks.iter().find(|(t, _)| *t == Target::Unit(p.id)) {
            flat_ring(g, r + 0.06, r + 0.14, 24, HINT_Y + 0.005, color);
        }
        if active == Some(p.id) {
            flat_ring(g, r + 0.16, r + 0.22, 24, HINT_Y + 0.005, WHITE);
        }
    }
    let hover_color = Color::new(1.0, 1.0, 1.0, 0.6);
    match hover {
        Some(Pick::Hex(h)) => flat_ring(
            world_of(h),
            0.93 * HEX_R,
            0.99 * HEX_R,
            6,
            HINT_Y + 0.01,
            hover_color,
        ),
        Some(Pick::Unit(id)) => {
            if let Some(p) = placed.iter().find(|p| p.id == id) {
                flat_ring(
                    p.base(),
                    p.radius + 0.01,
                    p.radius + 0.05,
                    24,
                    HINT_Y + 0.01,
                    hover_color,
                );
            }
        }
        None => {}
    }
}

/// Pass 2, after `set_default_camera()`: nameplates pinned above each sphere by projection,
/// far to near so closer units paint over farther ones.
pub fn draw_nameplates(game: &Game, view: &View, hud: &HudLayout) {
    let s = hud.scale;
    let mut plates: Vec<_> = placements(game)
        .into_iter()
        .filter_map(|p| {
            let top = view.project(p.top())?;
            Some((view.eye.distance(p.centre), top, p.slot, game.unit(p.id)?))
        })
        .collect();
    plates.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, top, slot, u) in plates {
        let label = short_label(u.kind, u.id);
        let size = (18.0 * s).round() as u16;
        let dims = measure_text(&label, None, size, 1.0);
        let max = stats(u.kind).max_hp;
        let pip_w = 7.0 * s;
        let w = dims.width.max(max as f32 * pip_w) + 8.0 * s;
        let h = dims.height + 5.0 * s + 8.0 * s;
        let stagger = (slot % 2) as f32 * (h + 2.0 * s);
        let (x, y) = (top.x - w / 2.0, top.y - h - 4.0 * s - stagger);
        draw_rectangle(x, y, w, h, Color::new(0.0, 0.0, 0.0, 0.55));
        draw_text(
            &label,
            top.x - dims.width / 2.0,
            y + 4.0 * s + dims.height,
            size as f32,
            WHITE,
        );
        let start = top.x - max as f32 * pip_w / 2.0;
        for i in 0..max {
            let color = if i < u.hp {
                GREEN
            } else {
                Color::new(0.3, 0.1, 0.1, 1.0)
            };
            draw_rectangle(
                start + i as f32 * pip_w,
                y + h - 7.0 * s,
                pip_w - 2.0 * s,
                5.0 * s,
                color,
            );
        }
    }
}

fn short_label(kind: Kind, id: UnitId) -> String {
    format!("{}{id}", stats(kind).label)
}

/// Pass 3: the 2D HUD, every position taken from `hud` and every pixel size scaled by it.
pub fn draw_hud(game: &Game, hud: &HudLayout, aim: Aim) {
    draw_initiative(game, hud);
    draw_side_panel(game, hud);
    draw_controls(game, hud, aim);
    if matches!(game.phase, Phase::Victory | Phase::Defeat) {
        draw_banner(game, hud);
    }
}

fn draw_initiative(game: &Game, hud: &HudLayout) {
    let s = hud.scale;
    let bar = hud.top_bar;
    // Bars are opaque because the board renders full-window and bars swallow clicks.
    draw_rectangle(bar.x, bar.y, bar.w, bar.h, PANEL);
    draw_text(
        format!("Round {}", game.round.number),
        20.0 * s,
        42.0 * s,
        26.0 * s,
        WHITE,
    );
    let active = game.active_unit();
    let mut x = 130.0 * s;
    for (i, &turn) in game.round.order.iter().enumerate() {
        let members = game.members(turn);
        let Some(first) = members.first() else {
            continue;
        };
        let rect = Rect::new(x, 15.0 * s, 52.0 * s, 44.0 * s);
        let mut color = kind_color(first.kind);
        if i < game.round.index {
            color.a = 0.35;
        }
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, color);
        if members.iter().any(|u| Some(u.id) == active) {
            draw_rectangle_lines(
                rect.x - 3.0 * s,
                rect.y - 3.0 * s,
                rect.w + 6.0 * s,
                rect.h + 6.0 * s,
                4.0 * s,
                WHITE,
            );
        }
        let label = match turn {
            Turn::Unit(id) => short_label(first.kind, id),
            Turn::Group(_) => format!("Dx{}", members.len()),
        };
        draw_text(label, rect.x + 10.0 * s, rect.y + 29.0 * s, 24.0 * s, BLACK);
        if let Turn::Group(_) = turn {
            let pip_w = (rect.w - 8.0 * s) / members.len() as f32;
            for (k, u) in members.iter().enumerate() {
                let acted = i < game.round.index
                    || (i == game.round.index && active.is_some_and(|a| u.id < a));
                let pip = if Some(u.id) == active {
                    WHITE
                } else if acted {
                    Color::new(0.0, 0.0, 0.0, 0.25)
                } else {
                    BLACK
                };
                draw_rectangle(
                    rect.x + 4.0 * s + k as f32 * pip_w,
                    rect.y + rect.h - 9.0 * s,
                    pip_w - 2.0 * s,
                    5.0 * s,
                    pip,
                );
            }
        }
        x += 62.0 * s;
    }
}

fn draw_side_panel(game: &Game, hud: &HudLayout) {
    let s = hud.scale;
    let p = hud.side_panel;
    let x = p.x + 14.0 * s;
    let size = 18.0 * s;
    let fit = |line: &str| {
        wrap(line, p.w - 28.0 * s, |t| {
            measure_text(t, None, size as u16, 1.0).width
        })
    };
    draw_rectangle(p.x, p.y, p.w, p.h, PANEL);
    draw_text("Log", x, p.y + 28.0 * s, 24.0 * s, WHITE);
    let status = match &game.phase {
        Phase::ExplorerActivation { unit, .. } => {
            format!("{}'s activation", game.unit(*unit).unwrap().label())
        }
        Phase::EnemyActivation { unit, .. } => {
            let u = game.unit(*unit).unwrap();
            match u.group {
                Some(_) => {
                    let members = game.members(u.turn());
                    let k = members.iter().position(|m| m.id == u.id).unwrap() + 1;
                    format!("{} is acting... ({k}/{})", u.label(), members.len())
                }
                None => format!("{} is acting...", u.label()),
            }
        }
        Phase::Victory => "VICTORY! Press R to play again".into(),
        Phase::Defeat => "DEFEAT. Press R to try again".into(),
    };
    let rules: Vec<String> = game
        .shown_explorer()
        .into_iter()
        .flat_map(|u| {
            let s = stats(u.kind);
            std::iter::once(format!("{}:", s.name)).chain(
                s.loadout()
                    .into_iter()
                    .flat_map(|l| l.abilities().iter().flat_map(|a| a.rules_lines())),
            )
        })
        .chain([format!(
            "Drones: move {DRONE_MAX_MOVE_DISTANCE}, hit on {DRONE_MIN_HIT_ROLL}+"
        )])
        .flat_map(|line| fit(&line))
        .collect();
    let (rule_step, log_step) = (20.0 * s, 22.0 * s);
    let rules_top = p.bottom() - 12.0 * s - (rules.len() as f32 - 1.0) * rule_step;
    for (i, line) in rules.iter().enumerate() {
        draw_text(line, x, rules_top + i as f32 * rule_step, size, GRAY);
    }
    let status_y = rules_top - 34.0 * s;
    draw_text(&status, x, status_y, 20.0 * s, YELLOW);
    let log_top = p.y + 60.0 * s;
    let log_rows = ((status_y - 30.0 * s - log_top) / log_step + 1.0) as usize;
    let recent = &game.log[game.log.len().saturating_sub(log_rows)..];
    let log: Vec<String> = recent.iter().flat_map(|line| fit(line)).collect();
    for (i, line) in log[log.len().saturating_sub(log_rows)..].iter().enumerate() {
        draw_text(line, x, log_top + i as f32 * log_step, size, LIGHTGRAY);
    }
}

fn draw_controls(game: &Game, hud: &HudLayout, aim: Aim) {
    let s = hud.scale;
    let t = hud.tray;
    draw_rectangle(t.x, t.y, t.w, t.h, PANEL);
    if let Phase::ExplorerActivation {
        dice, selected_die, ..
    } = &game.phase
    {
        for (i, d) in dice.iter().enumerate() {
            draw_die(hud.dice[i], d.value, d.spent, *selected_die == Some(i), s);
        }
        let b = hud.end_button;
        let fill = if aim == Aim::Hud(HudHit::EndButton) {
            Color::new(0.45, 0.30, 0.20, 1.0)
        } else {
            Color::new(0.35, 0.22, 0.15, 1.0)
        };
        draw_rectangle(b.x, b.y, b.w, b.h, fill);
        draw_rectangle_lines(b.x, b.y, b.w, b.h, 2.0 * s, ORANGE);
        draw_text(
            "End Activation",
            b.x + 18.0 * s,
            b.y + 29.0 * s,
            26.0 * s,
            WHITE,
        );
    }
    let help = [
        "Click a die (1-4), then a highlighted target. Space ends the activation.",
        "Camera: right-drag orbit, middle-drag or WASD pan, wheel zoom at cursor, arrows orbit, -/= zoom, Home re-frame.",
    ];
    for (line, at) in help.iter().zip(hud.help) {
        draw_text(line, at.x, at.y, 18.0 * s, GRAY);
    }
}

/// A small tag beside the cursor naming what a click there will do.
pub fn draw_cursor_label(label: &str, cursor: Vec2, hud: &HudLayout) {
    let s = hud.scale;
    let size = (18.0 * s).round() as u16;
    let dims = measure_text(label, None, size, 1.0);
    let pad = 5.0 * s;
    let (w, h) = (dims.width + 2.0 * pad, dims.height + 2.0 * pad);
    let x = (cursor.x + 16.0 * s).min(hud.screen.x - w);
    let y = cursor.y + 16.0 * s;
    draw_rectangle(x, y, w, h, Color::new(0.0, 0.0, 0.0, 0.7));
    draw_text(label, x + pad, y + pad + dims.offset_y, size as f32, WHITE);
}

fn draw_die(rect: Rect, value: u8, spent: bool, selected: bool, s: f32) {
    let (face, pip) = if spent {
        (GRAY, DARKGRAY)
    } else {
        (WHITE, BLACK)
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, face);
    if selected {
        draw_rectangle_lines(
            rect.x - 3.0 * s,
            rect.y - 3.0 * s,
            rect.w + 6.0 * s,
            rect.h + 6.0 * s,
            4.0 * s,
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

/// The outcome over the stage centre; the panel status line alone is easy to miss in 3D.
fn draw_banner(game: &Game, hud: &HudLayout) {
    let s = hud.scale;
    let (title, color) = if game.phase == Phase::Victory {
        ("VICTORY", GREEN)
    } else {
        ("DEFEAT", RED)
    };
    let centre = hud.canvas().stage.center();
    let lines = [
        (title, (64.0 * s) as u16, color),
        ("Press R to play again", (24.0 * s) as u16, WHITE),
    ];
    let w = lines
        .iter()
        .map(|(t, size, _)| measure_text(t, None, *size, 1.0).width)
        .fold(0.0, f32::max)
        + 48.0 * s;
    draw_rectangle(
        centre.x - w / 2.0,
        centre.y - 70.0 * s,
        w,
        120.0 * s,
        Color::new(0.0, 0.0, 0.0, 0.7),
    );
    for ((text, size, color), y) in lines.into_iter().zip([0.0, 36.0 * s]) {
        let d = measure_text(text, None, size, 1.0);
        draw_text(
            text,
            centre.x - d.width / 2.0,
            centre.y + y,
            size as f32,
            color,
        );
    }
}
