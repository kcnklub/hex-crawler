//! Immediate-mode drawing. No decisions live here: positions come from `view`, rects from `hud`,
//! rules from `game`. Three passes per frame: 3D world, projected nameplates, 2D HUD.

use std::borrow::Cow;
use std::collections::HashSet;
use std::f32::consts::TAU;

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::ability::{Effect, EffectFacts, Facts, HealReach, Target};
use crate::assets::{self, ENEMIES, EXPLORERS};
use crate::enemy::Card;
use crate::enemy_sheet::Sheet;
use crate::floor::{FLOOR_TOP, FloorModels};
use crate::game::{
    AbilityUse, DieRef, Game, Kind, MAX_DESTINY_PER_TURN, Phase, Pip, Turn, UnitId, stats,
};
use crate::hud::{
    AbilityState, Aim, HudHit, HudLayout, LogScroll, ability_states, panel_rules, visible_log_rows,
    wrap,
};
use crate::lighting::Lighting;
use crate::menu::{
    Field, LobbyLayout, Menu, MenuHit, MenuLayout, PartyMode, PartyPick, SelectHit, SelectLayout,
};
use crate::roster::{ROSTER, Rgb};
use crate::session::{Lobby, Play};
use crate::sky::Sky;
use crate::table::Control;
use crate::view::{
    HEX_R, Pick, Placement, View, card_height, facing, placements, screen_right, wall_span,
    world_of,
};
use crate::walls::WallModels;

/// Unit art by label. Drawn from the art compiled into the exe, or from the PNGs in
/// `HEX_CRAWLER_ART_DIR` when it is set. A missing or unreadable file there leaves no entry,
/// and drawing falls back to a card in the roster colour.
#[derive(Default)]
pub struct Art {
    portraits: std::collections::HashMap<&'static str, Texture2D>,
    figures: std::collections::HashMap<&'static str, Texture2D>,
}

impl Art {
    pub fn load() -> Art {
        let dir = std::env::var("HEX_CRAWLER_ART_DIR").ok();
        let mut art = Art::default();
        for e in EXPLORERS.iter().chain(&ENEMIES) {
            for (suffix, embedded, map) in [
                ("portrait", e.portrait, &mut art.portraits),
                ("figure", e.figure, &mut art.figures),
            ] {
                let png: Cow<[u8]> = match &dir {
                    None => embedded.into(),
                    Some(dir) => {
                        let path = format!("{dir}/{}_{suffix}.png", e.label);
                        match std::fs::read(&path) {
                            Ok(png) => png.into(),
                            Err(err) => {
                                eprintln!("no art at {path} ({err}), using the roster colour");
                                continue;
                            }
                        }
                    }
                };
                match Image::from_file_with_format(&png, Some(ImageFormat::Png)) {
                    Ok(image) => {
                        let t = Texture2D::from_image(&image);
                        t.set_filter(FilterMode::Linear);
                        map.insert(e.label, t);
                    }
                    Err(err) => eprintln!(
                        "bad {} {suffix} art ({err}), using the roster colour",
                        e.label
                    ),
                }
            }
        }
        art
    }
}

/// The bundled fonts, loaded once. Text drawn without one uses macroquad's built-in font.
pub struct Fonts {
    /// Cinzel, for titles and names.
    pub display: Font,
    /// Barlow Semi Condensed, for body text.
    pub body: Font,
    pub body_semibold: Font,
    pub body_bold: Font,
    /// Rajdhani, for numbers such as dice, odds and counts.
    pub numbers: Font,
    pub numbers_bold: Font,
}

impl Fonts {
    pub fn load() -> Fonts {
        let load = |bytes: &[u8], name: &str| {
            let mut font = load_ttf_font_from_bytes(bytes)
                .unwrap_or_else(|err| panic!("the bundled {name} font is bad: {err}"));
            font.set_filter(FilterMode::Linear);
            font
        };
        Fonts {
            display: load(assets::CINZEL, "Cinzel"),
            body: load(assets::BARLOW_REGULAR, "Barlow Regular"),
            body_semibold: load(assets::BARLOW_SEMIBOLD, "Barlow SemiBold"),
            body_bold: load(assets::BARLOW_BOLD, "Barlow Bold"),
            numbers: load(assets::RAJDHANI_MEDIUM, "Rajdhani Medium"),
            numbers_bold: load(assets::RAJDHANI_BOLD, "Rajdhani Bold"),
        }
    }
}

/// Draws `text` in `font` with its baseline at `y`, `size` pixels tall.
pub fn draw_text_in(font: &Font, text: &str, x: f32, y: f32, size: f32, color: Color) {
    draw_text_ex(
        text,
        x,
        y,
        TextParams {
            font: Some(font),
            font_size: size.round().max(1.0) as u16,
            color,
            ..Default::default()
        },
    );
}

/// The size `text` takes in `font` at `size` pixels; `offset_y` is the baseline's depth from
/// the top.
pub fn measure_in(font: &Font, text: &str, size: f32) -> TextDimensions {
    measure_text(text, Some(font), size.round().max(1.0) as u16, 1.0)
}

/// How wide `text` is in `font`; pass it to `hud::wrap` as the width closure.
pub fn text_width_in(font: &Font, text: &str, size: f32) -> f32 {
    measure_in(font, text, size).width
}

const HINT_Y: f32 = FLOOR_TOP + 0.012; // every flat overlay sits at or above this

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

/// A lit-material vertex that never glows. `normal` points out of the surface.
fn lit_vertex(at: Vec3, normal: Vec3, color: Color) -> Vertex {
    Vertex {
        position: at,
        uv: Vec2::ZERO,
        color: color.into(),
        normal: normal.extend(0.0),
    }
}

/// A low box along a cover edge, each face with its own flat normal for the lit material.
fn draw_wall(from: Vec3, to: Vec3) {
    let along = (to - from).normalize();
    let across = vec3(-along.z, 0.0, along.x) * (WALL_THICK / 2.0);
    let corner_overlap = along * WALL_THICK / 2.0;
    let (start, end) = (from - corner_overlap, to + corner_overlap);
    let footprint = [start - across, start + across, end + across, end - across];
    let middle = (start + end) / 2.0;
    let up = vec3(0.0, WALL_HEIGHT, 0.0);
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u16> = Vec::new();
    for i in 0..4 {
        let (a, b) = (footprint[i], footprint[(i + 1) % 4]);
        let n = ((a + b) / 2.0 - middle).normalize();
        let k = vertices.len() as u16;
        vertices.extend([a, b, b + up, a + up].map(|p| lit_vertex(p, n, WALL)));
        indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
    }
    let k = vertices.len() as u16;
    vertices.extend(footprint.map(|p| lit_vertex(p + up, Vec3::Y, WALL_TOP)));
    indices.extend([k, k + 1, k + 2, k, k + 2, k + 3]);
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

/// The meshes and lit materials the 3D pass draws with, loaded once.
pub struct Scenery {
    floor: FloorModels,
    walls: WallModels,
    lighting: Lighting,
    sky: Sky,
}

impl Scenery {
    pub fn load() -> Scenery {
        Scenery {
            floor: FloorModels::load(),
            walls: WallModels::load(),
            lighting: Lighting::load(),
            sky: Sky::load(),
        }
    }
}

/// Pass 1, under `set_camera(view)`. Draws the sky behind everything, then solid things
/// (floor, cover, walls), then see-through things (hints, shadows, rings), because everything
/// writes the depth buffer and a see-through mark drawn early would hide what is behind it.
/// The solid things use the lit material, the rest do not.
pub fn draw_world(
    game: &Game,
    scenery: &Scenery,
    focus: Vec3,
    uses: &[AbilityUse],
    hover: Option<Pick>,
    art: &Art,
    view: &View,
) {
    let eye = view.eye;
    let hex = DrawCylinderParams {
        sides: 6,
        ..Default::default()
    };
    let Scenery {
        floor,
        walls,
        lighting,
        sky,
    } = scenery;
    sky.draw(view);
    lighting.begin(game, focus);
    floor.draw(game, lighting);
    for e in game.board.cover_edges() {
        let (from, to) = wall_span(e);
        draw_wall(from, to);
    }
    walls.draw(game, lighting);
    lighting.end();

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
                world_of(h) + vec3(0.0, FLOOR_TOP, 0.0),
                0.78 * HEX_R,
                0.78 * HEX_R,
                0.01,
                None,
                color,
                hex.clone(),
            );
        }
    }
    let placed = placements(game);
    let active = game.active_unit();
    for p in &placed {
        let (g, r) = (p.base, p.radius);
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
                    p.base,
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

    // Cards drawn last, far to near: their see-through corners still write depth, so anything
    // drawn after them behind would vanish.
    let mut cards: Vec<&Placement> = placed.iter().collect();
    cards.sort_by(|a, b| b.base.distance(eye).total_cmp(&a.base.distance(eye)));
    for p in cards {
        let kind = game.unit(p.id).unwrap().kind;
        let label = stats(kind).label;
        let color = kind_color(kind);
        draw_card(p, art.figures.get(label), color, eye);
    }
}

fn quad(corners: [Vec3; 4], uvs: [Vec2; 4], color: Color, texture: Option<Texture2D>) {
    let vertices = corners
        .iter()
        .zip(uvs)
        .map(|(&p, uv)| Vertex::new2(p, uv, color))
        .collect();
    draw_mesh(&Mesh {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
        texture,
    });
}

fn draw_card(p: &Placement, figure: Option<&Texture2D>, color: Color, eye: Vec3) {
    let base = p.base + vec3(0.0, HINT_Y + 0.01, 0.0);
    flat_ring(
        p.base,
        0.7 * p.radius,
        0.9 * p.radius,
        24,
        HINT_Y + 0.008,
        color,
    );
    let f = facing(base, eye);
    let height = card_height(p.radius);
    let half_width = match figure {
        Some(t) => 0.5 * height * t.width() / t.height(),
        None => p.radius,
    };
    let right = screen_right(f) * half_width;
    let up = vec3(0.0, height, 0.0);
    let corners = [
        base - right + up,
        base + right + up,
        base + right,
        base - right,
    ];
    let uvs = [
        vec2(0.0, 0.0),
        vec2(1.0, 0.0),
        vec2(1.0, 1.0),
        vec2(0.0, 1.0),
    ];
    match figure {
        Some(t) => quad(corners, uvs, WHITE, Some(t.clone())),
        None => {
            let dark = Color::new(color.r * 0.4, color.g * 0.4, color.b * 0.4, 1.0);
            quad(corners, uvs, dark, None);
            let inset = |c: Vec3, sx: f32, sy: f32| c + right * 0.12 * sx + up * 0.08 * sy;
            let inner = [
                inset(corners[0], 1.0, -1.0),
                inset(corners[1], -1.0, -1.0),
                inset(corners[2], -1.0, 1.0),
                inset(corners[3], 1.0, 1.0),
            ];
            let nudge = f * 0.002;
            quad(inner.map(|c| c + nudge), uvs, color, None);
        }
    }
}

/// Pass 2, after `set_default_camera()`: nameplates pinned above each card by projection,
/// far to near so closer units paint over farther ones.
pub fn draw_nameplates(play: &Play, view: &View, hud: &HudLayout) {
    let game = &play.deal.game;
    let shared = play.table.players().len() > 1;
    let s = hud.scale;
    let mut plates: Vec<_> = placements(game)
        .into_iter()
        .filter_map(|p| {
            let top = view.project(p.plate_anchor())?;
            Some((view.eye.distance(p.base), top, p.slot, game.unit(p.id)?))
        })
        .collect();
    plates.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, top, slot, u) in plates {
        let label = match play.deal.seats.get(&u.id) {
            Some(owner) if shared => format!("{} ({owner})", short_label(u.kind, u.id)),
            _ => short_label(u.kind, u.id),
        };
        let size = (18.0 * s).round() as u16;
        let dims = measure_text(&label, None, size, 1.0);
        let pips = u.pips();
        let max = pips.len();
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
        for (i, &pip) in pips.iter().enumerate() {
            let color = pip_color(pip, 1.0);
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

/// Green for a wound not yet taken, grey for an explorer's normal wound, bright red for a
/// grievous wound, and dark red for an enemy's wound.
fn pip_color(pip: Pip, alpha: f32) -> Color {
    let (r, g, b) = match pip {
        Pip::Full => (0.2, 0.85, 0.3),
        Pip::Wound => (0.45, 0.45, 0.45),
        Pip::GrievousWound => (0.95, 0.1, 0.1),
        Pip::EnemyWound => (0.3, 0.1, 0.1),
    };
    Color::new(r, g, b, alpha)
}

fn short_label(kind: Kind, id: UnitId) -> String {
    format!("{}{id}", stats(kind).label)
}

/// Pass 3: the 2D HUD, every position taken from `hud` and every pixel size scaled by it.
/// `hovered` is the enemy card whose initiative card is under the mouse, drawn on top of all.
/// `log` learns how many rows the log has, so its scroll stays inside it.
pub fn draw_hud(
    play: &Play,
    hud: &HudLayout,
    aim: Aim,
    art: &Art,
    hovered: Option<(&'static Card, Rect)>,
    log: &mut LogScroll,
) {
    let game = &play.deal.game;
    draw_initiative(game, hud, art);
    draw_side_panel(play, hud, log);
    draw_controls(play, hud, aim);
    if matches!(game.phase, Phase::Victory | Phase::Defeat) {
        draw_banner(play, hud);
    }
    if let Some((card, anchor)) = hovered {
        draw_enemy_card(
            &card.sheet(game.threat),
            hud.enemy_card_popup(anchor),
            hud.scale,
        );
    }
}

const CARD_FACE: Color = Color::new(0.09, 0.09, 0.11, 1.0);
const CARD_EDGE: Color = Color::new(0.55, 0.50, 0.42, 1.0);
const CARD_GRID: Color = Color::new(0.38, 0.36, 0.33, 1.0);
const CARD_TEXT: Color = Color::new(0.90, 0.88, 0.84, 1.0);
const CARD_DIM: Color = Color::new(0.66, 0.64, 0.60, 1.0);
const CARD_CURRENT: Color = Color::new(0.42, 0.32, 0.10, 1.0);

/// One row of a card table: a cell per column, each wrapped to its column's width.
struct CardRow<'a> {
    cells: Vec<Cow<'a, str>>,
    size: f32,
    color: Color,
    fill: Option<Color>,
}

/// Writes top to bottom down one face of an enemy card.
struct CardPen {
    x: f32,
    y: f32,
    width: f32,
    s: f32,
}

impl CardPen {
    fn new(face: Rect, s: f32) -> CardPen {
        draw_rectangle(face.x, face.y, face.w, face.h, CARD_FACE);
        draw_rectangle_lines(face.x, face.y, face.w, face.h, 2.0 * s, CARD_EDGE);
        let pad = 12.0 * s;
        CardPen {
            x: face.x + pad,
            y: face.y + pad,
            width: face.w - 2.0 * pad,
            s,
        }
    }

    /// A black bar across the face with a heading on it, like the printed card's section bars.
    fn bar(&mut self, heading: &str) {
        let s = self.s;
        let h = 24.0 * s;
        draw_rectangle(self.x, self.y, self.width, h, BLACK);
        draw_text(
            heading,
            self.x + 8.0 * s,
            self.y + 17.0 * s,
            18.0 * s,
            CARD_TEXT,
        );
        self.y += h + 6.0 * s;
    }

    /// Wrapped lines of text across the full width.
    fn paragraph(&mut self, line: &str, size: f32, color: Color) {
        let step = size * 1.15;
        for row in wrap(line, self.width, |t| text_width(t, size)) {
            draw_text(&row, self.x, self.y + size * 0.8, size, color);
            self.y += step;
        }
        self.y += 4.0 * self.s;
    }

    /// A grid with the given column widths, each row as tall as its most wrapped cell.
    fn table(&mut self, widths: &[f32], rows: &[CardRow]) {
        let pad = 4.0 * self.s;
        let top = self.y;
        for row in rows {
            let wrapped: Vec<Vec<String>> = row
                .cells
                .iter()
                .zip(widths)
                .map(|(cell, &w)| {
                    let rows = wrap(cell, w - 2.0 * pad, |t| text_width(t, row.size));
                    rows.iter().map(|r| r.trim_start().to_string()).collect()
                })
                .collect();
            let lines = wrapped.iter().map(Vec::len).max().unwrap_or(1);
            let step = row.size * 1.15;
            let h = lines as f32 * step + 2.0 * pad;
            if let Some(fill) = row.fill {
                draw_rectangle(self.x, self.y, self.width, h, fill);
            }
            let mut x = self.x;
            for (cell, &w) in wrapped.iter().zip(widths) {
                for (k, line) in cell.iter().enumerate() {
                    let baseline = self.y + pad + row.size * 0.8 + k as f32 * step;
                    draw_text(line, x + pad, baseline, row.size, row.color);
                }
                x += w;
            }
            self.y += h;
            draw_line(self.x, self.y, self.x + self.width, self.y, 1.0, CARD_GRID);
        }
        draw_rectangle_lines(
            self.x,
            top,
            self.width,
            self.y - top,
            1.0 * self.s,
            CARD_GRID,
        );
        let mut x = self.x;
        for &w in &widths[..widths.len() - 1] {
            x += w;
            draw_line(x, top, x, self.y, 1.0, CARD_GRID);
        }
        self.y += 8.0 * self.s;
    }
}

fn text_width(text: &str, size: f32) -> f32 {
    measure_text(text, None, size as u16, 1.0).width
}

/// `first` for the leftmost column, and the rest of `width` shared by the other `n - 1`.
fn column_widths(width: f32, first: f32, n: usize) -> Vec<f32> {
    let rest = (width - first) / (n - 1) as f32;
    std::iter::once(first)
        .chain(std::iter::repeat_n(rest, n - 1))
        .collect()
}

/// The hovered enemy's card, its front and back side by side.
fn draw_enemy_card(sheet: &Sheet, [front, back]: [Rect; 2], s: f32) {
    let text = 15.0 * s;
    let mut pen = CardPen::new(front, s);
    draw_text(sheet.name, pen.x, pen.y + 22.0 * s, 28.0 * s, CARD_TEXT);
    pen.y += 34.0 * s;
    let stat_row = CardRow {
        cells: sheet
            .stats
            .iter()
            .map(|(_, v)| Cow::from(v.as_str()))
            .collect(),
        size: 22.0 * s,
        color: CARD_TEXT,
        fill: None,
    };
    let stat_heads = CardRow {
        cells: sheet.stats.iter().map(|&(h, _)| Cow::from(h)).collect(),
        size: 13.0 * s,
        color: CARD_DIM,
        fill: Some(BLACK),
    };
    let thirds = vec![pen.width / 3.0; 3];
    pen.table(&thirds, &[stat_heads, stat_row]);

    pen.bar("Weapon");
    let head = CardRow {
        cells: std::iter::once(Cow::from("Range (hexes)"))
            .chain(sheet.ranges.iter().map(|r| Cow::from(r.as_str())))
            .collect(),
        size: 13.0 * s,
        color: CARD_DIM,
        fill: Some(BLACK),
    };
    let rows = sheet.weapon_rows.iter().map(|r| CardRow {
        cells: std::iter::once(Cow::from(r.label.as_str()))
            .chain(r.cells.iter().map(|c| Cow::from(c.as_str())))
            .collect(),
        size: text,
        color: CARD_TEXT,
        fill: r.current.then_some(CARD_CURRENT),
    });
    let weapon: Vec<CardRow> = std::iter::once(head).chain(rows).collect();
    pen.table(
        &column_widths(pen.width, 150.0 * s, sheet.ranges.len() + 1),
        &weapon,
    );
    for line in &sheet.weapon_lines {
        pen.paragraph(line, text, CARD_DIM);
    }
    pen.y += 4.0 * s;
    pen.bar("Special rules");
    if sheet.special_rules.is_empty() {
        pen.paragraph("None.", text, CARD_DIM);
    }
    for line in &sheet.special_rules {
        pen.paragraph(line, text, CARD_TEXT);
    }

    let mut pen = CardPen::new(back, s);
    pen.bar("Behaviour");
    pen.paragraph(
        "Roll a d20 and read the first column, from the left, whose situation holds.",
        14.0 * s,
        CARD_DIM,
    );
    let names = CardRow {
        cells: std::iter::once("d20")
            .chain(sheet.columns.iter().map(|&(n, _)| n))
            .map(Cow::from)
            .collect(),
        size: 14.0 * s,
        color: CARD_TEXT,
        fill: Some(BLACK),
    };
    let situations = CardRow {
        cells: std::iter::once("")
            .chain(sheet.columns.iter().map(|&(_, w)| w))
            .map(Cow::from)
            .collect(),
        size: 12.0 * s,
        color: CARD_DIM,
        fill: None,
    };
    let rows = sheet.behaviour_rows.iter().map(|r| CardRow {
        cells: std::iter::once(r.rolls.as_str())
            .chain(r.actions.iter().copied())
            .map(Cow::from)
            .collect(),
        size: 14.0 * s,
        color: CARD_TEXT,
        fill: None,
    });
    let behaviour: Vec<CardRow> = [names, situations].into_iter().chain(rows).collect();
    pen.table(
        &column_widths(pen.width, 44.0 * s, sheet.columns.len() + 1),
        &behaviour,
    );
    pen.bar("Actions");
    for line in &sheet.action_lines {
        pen.paragraph(line, 14.0 * s, CARD_TEXT);
    }
}

/// After a game: what starts the next one, as this window sees it.
fn next_game_line(play: &Play) -> String {
    match play.control {
        Control::You => "Press R to play again".to_string(),
        _ => format!("Waiting for {} to start a new game", play.table.host()),
    }
}

fn draw_initiative(game: &Game, hud: &HudLayout, art: &Art) {
    let s = hud.scale;
    let bar = hud.top_bar;
    // Bars are opaque because the board renders full-window and bars swallow clicks.
    draw_rectangle(bar.x, bar.y, bar.w, bar.h, PANEL);
    draw_text(
        format!("Round {}", game.round.number),
        20.0 * s,
        54.0 * s,
        26.0 * s,
        WHITE,
    );
    let active = game.active_unit();
    for (i, turn, rect) in hud.initiative_cards(game) {
        let members = game.members(turn);
        let first = members[0];
        let done = i < game.round.index;
        if members.iter().any(|u| Some(u.id) == active) {
            draw_rectangle_lines(
                rect.x - 4.0 * s,
                rect.y - 4.0 * s,
                rect.w + 8.0 * s,
                rect.h + 8.0 * s,
                4.0 * s,
                WHITE,
            );
        }
        let fade = if done { 0.4 } else { 1.0 };
        match turn {
            Turn::Unit(id) => {
                let label = short_label(first.kind, id);
                draw_initiative_card_face(rect, first.kind, &label, fade, art, s);
                let pips = first.pips();
                for (&pip, r) in pips.iter().zip(initiative_card_pips(rect, pips.len(), s)) {
                    draw_rectangle(r.x, r.y, r.w, r.h, pip_color(pip, fade));
                }
            }
            Turn::Group(_) => {
                let label = format!("{} x{}", stats(first.kind).label, members.len());
                draw_initiative_card_face(rect, first.kind, &label, fade, art, s);
                // A strip in the kind colour, so the black markers of waiting members show.
                let mut strip = kind_color(first.kind);
                strip.a = fade;
                let b = INITIATIVE_CARD_BORDER * s;
                draw_rectangle(
                    rect.x + b,
                    rect.bottom() - b - 8.0 * s,
                    rect.w - 2.0 * b,
                    8.0 * s,
                    strip,
                );
                for (u, pip) in members
                    .iter()
                    .zip(initiative_card_pips(rect, members.len(), s))
                {
                    let acted = done || (i == game.round.index && active.is_some_and(|a| u.id < a));
                    let c = if Some(u.id) == active {
                        WHITE
                    } else if acted {
                        Color::new(0.0, 0.0, 0.0, 0.25)
                    } else {
                        BLACK
                    };
                    draw_rectangle(pip.x, pip.y, pip.w, pip.h, c);
                }
            }
        }
    }
}

const INITIATIVE_CARD_BORDER: f32 = 3.0;

/// Draws an initiative card's portrait, frame, and caption, leaving the bottom row to the caller.
fn draw_initiative_card_face(rect: Rect, kind: Kind, caption: &str, fade: f32, art: &Art, s: f32) {
    let label = stats(kind).label;
    let color = kind_color(kind);
    let frame = Color::new(color.r, color.g, color.b, fade);
    draw_rectangle(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        Color::new(0.05, 0.05, 0.06, 1.0),
    );
    let b = INITIATIVE_CARD_BORDER * s;
    let pic = Rect::new(rect.x + b, rect.y + b, rect.w - 2.0 * b, rect.w - 2.0 * b);
    match art.portraits.get(label) {
        Some(t) => draw_texture_ex(
            t,
            pic.x,
            pic.y,
            Color::new(1.0, 1.0, 1.0, fade),
            DrawTextureParams {
                dest_size: Some(vec2(pic.w, pic.h)),
                ..Default::default()
            },
        ),
        None => {
            draw_rectangle(pic.x, pic.y, pic.w, pic.h, frame);
            draw_text(label, pic.x + 10.0 * s, pic.y + 34.0 * s, 28.0 * s, BLACK);
        }
    }
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, b * 2.0, frame);
    let size = 16.0 * s;
    let d = measure_text(caption, None, size as u16, 1.0);
    draw_text(
        caption,
        rect.x + (rect.w - d.width) / 2.0,
        pic.bottom() + 12.0 * s,
        size,
        Color::new(1.0, 1.0, 1.0, fade),
    );
}

/// `n` equal slots along an initiative card's bottom edge, one per wound or group member.
fn initiative_card_pips(rect: Rect, n: usize, s: f32) -> impl Iterator<Item = Rect> {
    let b = INITIATIVE_CARD_BORDER * s;
    let w = (rect.w - 2.0 * b - 4.0 * s) / n as f32;
    let (x, y) = (rect.x + b + 2.0 * s, rect.bottom() - b - 7.0 * s);
    (0..n).map(move |k| Rect::new(x + k as f32 * w, y, w - 1.5 * s, 5.0 * s))
}

fn draw_side_panel(play: &Play, hud: &HudLayout, scroll: &mut LogScroll) {
    let game = &play.deal.game;
    let s = hud.scale;
    let p = hud.side_panel;
    let text = hud.panel_text();
    let fit = |line: &str| {
        wrap(line, text.width, |t| {
            measure_text(t, None, text.size as u16, 1.0).width
        })
    };
    draw_rectangle(p.x, p.y, p.w, p.h, PANEL);
    draw_text("Log", text.x, p.y + 28.0 * s, 24.0 * s, WHITE);
    let status = match &game.phase {
        Phase::ExplorerActivation { unit, .. } => {
            let label = game.unit(*unit).unwrap().label();
            match play.control {
                Control::Waiting(player) => format!("{label}'s activation ({player})"),
                _ => format!("{label}'s activation"),
            }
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
        Phase::Victory if play.control == Control::You => "VICTORY! Press R to play again".into(),
        Phase::Defeat if play.control == Control::You => "DEFEAT. Press R to try again".into(),
        Phase::Victory => format!("VICTORY! {}", next_game_line(play)),
        Phase::Defeat => format!("DEFEAT. {}", next_game_line(play)),
    };
    let explorer = game.shown_explorer().map(|u| stats(u.kind));
    let (mut lines, shown): (Vec<(String, Color)>, _) = match (game.active_loadout(), explorer) {
        (Some(loadout), Some(explorer)) => {
            let states = ability_states(game, &game.uses());
            let lines = std::iter::once((format!("{}:", explorer.name), GRAY))
                .chain(ability_lines(&loadout.facts(), &states))
                .collect();
            (lines, None)
        }
        (_, explorer) => (Vec::new(), explorer),
    };
    lines.extend(
        panel_rules(shown, &game.enemy_cards(), game.threat)
            .into_iter()
            .map(|line| (line, GRAY)),
    );
    let rules: Vec<(String, Color)> = lines
        .iter()
        .flat_map(|(line, color)| fit(line).into_iter().map(|row| (row, *color)))
        .collect();
    let rules_top = text.rules_top(rules.len());
    for (i, (line, color)) in rules.iter().enumerate() {
        draw_text(
            line,
            text.x,
            rules_top + i as f32 * text.rule_step,
            text.size,
            *color,
        );
    }
    let status_y = text.status_y(rules.len());
    draw_text(&status, text.x, status_y, 20.0 * s, YELLOW);
    let log_rows = text.log_rows(rules.len());
    let log: Vec<String> = game.log.iter().flat_map(|line| fit(&line.text)).collect();
    scroll.update(log.len(), log_rows);
    let shown = visible_log_rows(log.len(), log_rows, scroll.rows_up());
    for (i, line) in log[shown].iter().enumerate() {
        draw_text(
            line,
            text.x,
            text.log_top + i as f32 * text.log_step,
            text.size,
            LIGHTGRAY,
        );
    }
    if scroll.rows_up() > 0 {
        let cue = format!(
            "{} below, scroll down",
            count(scroll.rows_up() as u64, "newer row")
        );
        let at = p.right() - 14.0 * s - text_width(&cue, 16.0 * s);
        draw_text(&cue, at, p.y + 28.0 * s, 16.0 * s, YELLOW);
    }
}

/// As in "1 wound" or "2 wounds".
fn count(n: impl Into<u64>, noun: &str) -> String {
    match n.into() {
        1 => format!("1 {noun}"),
        n => format!("{n} {noun}s"),
    }
}

/// As in "1 hex" or "2 hexes".
fn hexes(n: u32) -> String {
    match n {
        1 => "1 hex".to_string(),
        n => format!("{n} hexes"),
    }
}

/// The active explorer's abilities as panel lines, each header lit when it is ready to use.
fn ability_lines(facts: &[Facts], states: &[AbilityState]) -> Vec<(String, Color)> {
    let mut lines = Vec::new();
    for (f, state) in facts.iter().zip(states) {
        let (now, color) = match state {
            AbilityState::NoDieSelected => ("", LIGHTGRAY),
            AbilityState::TooLow => (" (die too low)", DARKGRAY),
            AbilityState::NoTarget => (" (no target)", DARKGRAY),
            AbilityState::Ready => (" (ready)", WHITE),
        };
        let (reach, details): (String, Vec<String>) = match &f.effect {
            EffectFacts::Move { max_distance } => {
                (format!("up to {}", hexes(*max_distance)), vec![])
            }
            EffectFacts::Heal { wounds, reach } => {
                let reach = match reach {
                    HealReach::SelfOnly => "yourself only".to_string(),
                    HealReach::Friends { max_distance } => {
                        format!("you and explorers up to {} away", hexes(*max_distance))
                    }
                };
                (
                    reach,
                    vec![format!("  removes {}", count(*wounds as u64, "wound"))],
                )
            }
            EffectFacts::Attack(a) => {
                let volleys = (!a.volleys.is_empty()).then(|| {
                    let parts: Vec<String> = (a.volleys.iter())
                        .map(|v| {
                            let reroll = if v.reroll_misses {
                                ", re-roll a miss"
                            } else {
                                ""
                            };
                            let attacks = count(v.attacks, "attack");
                            format!("{}-{}: {attacks}{reroll}", v.min_die, v.max_die)
                        })
                        .collect();
                    format!("  {}", parts.join(", "))
                });
                let bands = a.bands.iter().map(|b| match &b.roll {
                    Some(r) => format!(
                        "  {}: {}, hit {}%, crit {}%",
                        b.distance,
                        r.dice,
                        r.hit.percent(),
                        r.crit.percent()
                    ),
                    None => format!("  {}: no attack", b.distance),
                });
                let torrent = a
                    .torrent
                    .then(|| "  also attacks others in the target's hex".to_string());
                let damage = format!("  hit {} damage, crit {}", a.hit_damage, a.crit_damage);
                let details = volleys
                    .into_iter()
                    .chain(bands)
                    .chain(torrent)
                    .chain([damage]);
                (a.reach.clone(), details.collect())
            }
        };
        let header = format!("{} {}: {}, {reach}{now}", f.key, f.name, f.cost.label());
        lines.push((header, color));
        lines.extend(details.into_iter().map(|line| (line, GRAY)));
    }
    lines
}

fn draw_controls(play: &Play, hud: &HudLayout, aim: Aim) {
    let game = &play.deal.game;
    let s = hud.scale;
    let t = hud.tray;
    draw_rectangle(t.x, t.y, t.w, t.h, PANEL);
    let mut how_to_play = format!(
        "Click a die, then a highlighted target. Gold Destiny dice are shared, {MAX_DESTINY_PER_TURN} per activation. Space ends the activation."
    );
    draw_destiny(game, hud);
    if let Phase::ExplorerActivation {
        unit,
        dice,
        selected_die,
        ..
    } = &game.phase
    {
        for (i, d) in dice.iter().enumerate() {
            let selected = *selected_die == Some(DieRef::Own(i));
            let (face, pip) = if d.spent {
                (GRAY, DARKGRAY)
            } else {
                (WHITE, BLACK)
            };
            draw_die(hud.dice[i], d.value, face, pip, selected, s);
        }
        let pips = game.unit(*unit).map(|u| u.pips()).unwrap_or_default();
        for (&pip, &rect) in pips.iter().zip(&hud.dice).skip(dice.len()) {
            draw_lost_die(rect, pip, s);
        }
        let b = hud.end_button;
        if let Control::Waiting(player) = play.control {
            let label = game.unit(*unit).map(|u| u.label()).unwrap_or_default();
            how_to_play = format!("{player} is playing {label}.");
            let waiting = format!("Waiting for {player}");
            draw_text(&waiting, b.x, b.y + 29.0 * s, 26.0 * s, LIGHTGRAY);
        } else {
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
    }
    let help = [
        how_to_play.as_str(),
        "Camera: right-drag orbit, middle-drag or WASD pan, wheel zoom at cursor, arrows orbit, -/= zoom, Home re-frame.",
    ];
    for (line, at) in help.iter().zip(hud.help) {
        draw_text(line, at.x, at.y, 18.0 * s, GRAY);
    }
}

/// The round's Destiny pool in gold, and how many the active explorer has used. Once they have
/// used their limit the unspent ones dim, since they cannot pick more.
fn draw_destiny(game: &Game, hud: &HudLayout) {
    let s = hud.scale;
    let gold = Color::new(0.95, 0.74, 0.3, 1.0);
    let [name_at, used_at] = hud.destiny_label;
    draw_text("Destiny", name_at.x, name_at.y, 20.0 * s, gold);
    let (selected, at_limit) = match &game.phase {
        Phase::ExplorerActivation {
            selected_die,
            destiny_spent,
            ..
        } => {
            let used = format!("{destiny_spent}/{MAX_DESTINY_PER_TURN} used");
            draw_text(&used, used_at.x, used_at.y, 18.0 * s, LIGHTGRAY);
            (*selected_die, *destiny_spent >= MAX_DESTINY_PER_TURN)
        }
        _ => (None, false),
    };
    for (i, &rect) in hud.destiny.iter().enumerate() {
        let Some(d) = game.round.destiny.get(i) else {
            draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0 * s, DARKGRAY);
            continue;
        };
        let (face, pip) = if d.spent {
            (GRAY, DARKGRAY)
        } else if at_limit {
            (
                Color::new(0.42, 0.34, 0.18, 1.0),
                Color::new(0.2, 0.16, 0.1, 1.0),
            )
        } else {
            (gold, BLACK)
        };
        let is_selected = selected == Some(DieRef::Destiny(i));
        draw_die(rect, d.value, face, pip, is_selected, s);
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

/// The slot of a die the explorer did not roll. A wound shows the board game's wound tile: a
/// white square with a skull in a dark upside-down triangle. A grievous wound shows the same
/// tile on red. A wound healed this activation leaves the slot empty.
fn draw_lost_die(rect: Rect, pip: Pip, s: f32) {
    let tile = match pip {
        Pip::Wound => Color::new(0.9, 0.88, 0.84, 1.0),
        Pip::GrievousWound => Color::new(0.62, 0.1, 0.1, 1.0),
        Pip::Full | Pip::EnemyWound => {
            draw_rectangle(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                Color::new(0.15, 0.15, 0.15, 1.0),
            );
            draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0 * s, DARKGRAY);
            return;
        }
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, tile);
    draw_rectangle_lines(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        2.0 * s,
        Color::new(0.1, 0.1, 0.1, 1.0),
    );
    draw_wound_triangle(rect);
    draw_skull(rect.center() - vec2(0.0, rect.h * 0.1), rect.w * 0.13);
}

/// The dark upside-down triangle on a wound tile, edged in red.
fn draw_wound_triangle(rect: Rect) {
    let corners = |inset: f32| {
        let top = rect.y + rect.h * 0.14 + inset * 0.5;
        let half = rect.w * 0.4 - inset * 0.87;
        let c = rect.center().x;
        (
            vec2(c - half, top),
            vec2(c + half, top),
            vec2(c, rect.y + rect.h * 0.9 - inset),
        )
    };
    let (a, b, c) = corners(0.0);
    draw_triangle(a, b, c, Color::new(0.7, 0.08, 0.08, 1.0));
    let (a, b, c) = corners(rect.w * 0.05);
    draw_triangle(a, b, c, Color::new(0.08, 0.07, 0.07, 1.0));
}

/// A small white skull: a round head, a jaw, two dark eyes and a nose.
fn draw_skull(center: Vec2, r: f32) {
    let bone = Color::new(0.93, 0.92, 0.88, 1.0);
    let hole = Color::new(0.08, 0.07, 0.07, 1.0);
    draw_circle(center.x, center.y, r, bone);
    draw_rectangle(
        center.x - r * 0.6,
        center.y + r * 0.5,
        r * 1.2,
        r * 0.8,
        bone,
    );
    draw_circle(center.x - r * 0.42, center.y + r * 0.05, r * 0.3, hole);
    draw_circle(center.x + r * 0.42, center.y + r * 0.05, r * 0.3, hole);
    draw_triangle(
        vec2(center.x, center.y + r * 0.4),
        vec2(center.x - r * 0.13, center.y + r * 0.65),
        vec2(center.x + r * 0.13, center.y + r * 0.65),
        hole,
    );
    for dx in [-0.25, 0.25] {
        let x = center.x + r * dx;
        draw_line(x, center.y + r * 0.95, x, center.y + r * 1.3, r * 0.1, hole);
    }
}

fn draw_die(rect: Rect, value: u8, face: Color, pip: Color, selected: bool, s: f32) {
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
fn draw_banner(play: &Play, hud: &HudLayout) {
    let game = &play.deal.game;
    let s = hud.scale;
    let (title, color) = if game.phase == Phase::Victory {
        ("VICTORY", GREEN)
    } else {
        ("DEFEAT", RED)
    };
    let centre = hud.canvas().stage.center();
    let next = next_game_line(play);
    let lines = [
        (title, (64.0 * s) as u16, color),
        (next.as_str(), (24.0 * s) as u16, WHITE),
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

/// One line while a joiner dials or waits for the host's first table.
pub fn draw_connecting(address: &str, hud: &HudLayout) {
    let s = hud.scale;
    let line = format!("Connecting to {address}...   Esc goes back.");
    let size = (28.0 * s) as u16;
    let d = measure_text(&line, None, size, 1.0);
    let at = hud.screen / 2.0;
    draw_text(&line, at.x - d.width / 2.0, at.y, size as f32, WHITE);
}

fn draw_button(rect: Rect, label: &str, lit: bool, s: f32) {
    let fill = if lit {
        Color::new(0.45, 0.30, 0.20, 1.0)
    } else {
        Color::new(0.35, 0.22, 0.15, 1.0)
    };
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, fill);
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0 * s, ORANGE);
    let size = (26.0 * s) as u16;
    let d = measure_text(label, None, size, 1.0);
    let x = rect.x + (rect.w - d.width) / 2.0;
    draw_text(
        label,
        x,
        rect.y + rect.h / 2.0 + 9.0 * s,
        size as f32,
        WHITE,
    );
}

fn draw_text_box(rect: Rect, text: &str, focused: bool, s: f32) {
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, PANEL);
    let edge = if focused { YELLOW } else { GRAY };
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0 * s, edge);
    let caret = if focused { "_" } else { "" };
    let y = rect.y + rect.h / 2.0 + 9.0 * s;
    let shown = format!("{text}{caret}");
    draw_text(shown, rect.x + 10.0 * s, y, 26.0 * s, WHITE);
}

pub fn draw_menu(menu: &Menu, layout: &MenuLayout, hover: Option<MenuHit>) {
    let s = layout.scale;
    let label = |text: &str, at: Vec2, color: Color| {
        draw_text(text, at.x, at.y, 22.0 * s, color);
    };
    draw_text(
        "HEX CRAWLER",
        layout.title.x,
        layout.title.y,
        56.0 * s,
        WHITE,
    );
    label("Your name", layout.name_label, LIGHTGRAY);
    let focus = menu.focus();
    draw_text_box(layout.name_box, menu.name(), focus == Field::Name, s);
    let lit = |hit: MenuHit| hover == Some(hit);
    for (rect, mode, text) in [
        (layout.random_party, PartyMode::Random, "Random party"),
        (layout.choose_party, PartyMode::Choose, "Choose party"),
    ] {
        let on = menu.party_mode() == mode;
        draw_rectangle(rect.x, rect.y, rect.w, rect.h, PANEL);
        let edge = if on { YELLOW } else { GRAY };
        draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0 * s, edge);
        let color = if on || lit(MenuHit::Party(mode)) {
            WHITE
        } else {
            GRAY
        };
        draw_text(text, rect.x + 12.0 * s, rect.y + 24.0 * s, 22.0 * s, color);
    }
    draw_button(layout.alone, "Play alone", lit(MenuHit::Alone), s);
    draw_button(layout.host, "Host", lit(MenuHit::Host), s);
    label(
        "Join a friend: type the address their game shows",
        layout.address_label,
        LIGHTGRAY,
    );
    let address_focused = focus == Field::Address;
    draw_text_box(layout.address_box, menu.address(), address_focused, s);
    draw_button(layout.join, "Join", lit(MenuHit::Join), s);
    if let Some(notice) = menu.notice() {
        label(notice, layout.notice, ORANGE);
    }
    label(
        "The game uses TCP port 47474. Tab switches boxes, Ctrl+V pastes.",
        layout.help,
        GRAY,
    );
}

/// The character select screen, plainly: portrait tiles numbered in pick order, the party's
/// seats, the shown explorer's abilities, and the buttons. `hover` is what the mouse is over.
pub fn draw_select(
    pick: &PartyPick,
    notice: Option<&str>,
    layout: &SelectLayout,
    hover: Option<SelectHit>,
    art: &Art,
    fonts: &Fonts,
) {
    let s = layout.scale;
    let roster = ROSTER.characters();
    let title = "Choose your party";
    draw_text_in(
        &fonts.display,
        title,
        layout.title.x,
        layout.title.y,
        36.0 * s,
        WHITE,
    );
    let picked = pick.picked();
    for (i, (c, &tile)) in roster.iter().zip(&layout.tiles).enumerate() {
        draw_rectangle(tile.x, tile.y, tile.w, tile.h, PANEL);
        let pic = Rect::new(tile.x, tile.y, tile.w, tile.w);
        if let Some(t) = art.portraits.get(c.label) {
            let params = DrawTextureParams {
                dest_size: Some(pic.size()),
                ..Default::default()
            };
            draw_texture_ex(t, pic.x, pic.y, WHITE, params);
        }
        let name = c.name.split_whitespace().next().unwrap_or(c.name);
        let size = 18.0 * s;
        let x = tile.x + (tile.w - text_width_in(&fonts.body_semibold, name, size)) / 2.0;
        draw_text_in(
            &fonts.body_semibold,
            name,
            x,
            tile.bottom() - 10.0 * s,
            size,
            WHITE,
        );
        let seat = picked.iter().position(|p| *p == c);
        let edge = match (seat, hover == Some(SelectHit::Explorer(i))) {
            (Some(_), _) => YELLOW,
            (None, true) => LIGHTGRAY,
            (None, false) => DARKGRAY,
        };
        draw_rectangle_lines(tile.x, tile.y, tile.w, tile.h, 3.0 * s, edge);
        if let Some(seat) = seat {
            let n = (seat + 1).to_string();
            draw_circle(tile.x + 16.0 * s, tile.y + 16.0 * s, 13.0 * s, YELLOW);
            let at = vec2(tile.x + 10.0 * s, tile.y + 24.0 * s);
            draw_text_in(&fonts.numbers_bold, &n, at.x, at.y, 22.0 * s, BLACK);
        }
    }
    for (i, seat) in layout.seats.iter().enumerate() {
        draw_rectangle_lines(seat.x, seat.y, seat.w, seat.h, 2.0 * s, GRAY);
        let (text, color) = match picked.get(i) {
            Some(c) => (format!("{}. {}", i + 1, c.name), WHITE),
            None => (format!("{}. Empty seat", i + 1), GRAY),
        };
        let y = seat.y + seat.h / 2.0 + 7.0 * s;
        let font = if picked.len() > i {
            &fonts.body_bold
        } else {
            &fonts.body
        };
        draw_text_in(font, &text, seat.x + 10.0 * s, y, 20.0 * s, color);
    }

    let hovered = match hover {
        Some(SelectHit::Explorer(i)) => roster.get(i),
        _ => None,
    };
    let shown = pick.detail(hovered);
    let d = layout.detail;
    draw_rectangle(d.x, d.y, d.w, d.h, PANEL);
    let pad = 14.0 * s;
    let name_at = vec2(d.x + pad, d.y + 34.0 * s);
    draw_text_in(
        &fonts.display,
        shown.name,
        name_at.x,
        name_at.y,
        28.0 * s,
        WHITE,
    );
    let dice = format!("{} action dice", shown.action_dice);
    let at = vec2(d.x + pad, d.y + 58.0 * s);
    draw_text_in(&fonts.numbers, &dice, at.x, at.y, 20.0 * s, LIGHTGRAY);
    let facts = shown.loadout.facts();
    let states = vec![AbilityState::NoDieSelected; facts.len()];
    let (size, step) = (17.0 * s, 19.0 * s);
    let width = d.w - 2.0 * pad;
    let rows: Vec<(String, Color)> = ability_lines(&facts, &states)
        .into_iter()
        .flat_map(|(line, color)| {
            let rows = wrap(&line, width, |t| text_width_in(&fonts.body, t, size));
            rows.into_iter().map(move |row| (row, color))
        })
        .collect();
    let first = d.y + 84.0 * s;
    for (i, (row, color)) in rows.iter().enumerate() {
        let y = first + i as f32 * step;
        if y > d.bottom() - 6.0 * s {
            break;
        }
        draw_text_in(&fonts.body, row, d.x + pad, y, size, *color);
    }

    let lit = |hit: SelectHit| hover == Some(hit);
    draw_button(layout.back, "Back", lit(SelectHit::Back), s);
    draw_button(layout.clear, "Clear", lit(SelectHit::Clear), s);
    draw_button(
        layout.random_fill,
        "Random fill",
        lit(SelectHit::RandomFill),
        s,
    );
    let full = pick.party().is_some();
    draw_button(layout.begin, "Begin", full && lit(SelectHit::Begin), s);
    if let Some(notice) = notice {
        draw_text(notice, layout.notice.x, layout.notice.y, 22.0 * s, ORANGE);
    }
}

pub fn draw_lobby(lobby: &Lobby, layout: &LobbyLayout, start_lit: bool) {
    let s = layout.scale;
    let Some(host) = lobby.players.first() else {
        return;
    };
    let title = format!("{}'s table", host.name);
    draw_text(&title, layout.title.x, layout.title.y, 40.0 * s, WHITE);
    if let Some(address) = lobby.address {
        let line = format!("Friends join at {address} (or your Tailscale IP)");
        draw_text(&line, layout.address.x, layout.address.y, 22.0 * s, YELLOW);
    }
    for (i, player) in lobby.players.iter().enumerate() {
        let mut row = format!("{}. {}", i + 1, player.name);
        if i == 0 {
            row.push_str(" (host)");
        }
        if player.name == lobby.me {
            row.push_str(" (you)");
        }
        if !player.connected {
            row.push_str(" (away)");
        }
        let y = layout.first_row.y + i as f32 * layout.row_step;
        let color = if player.connected { WHITE } else { GRAY };
        draw_text(&row, layout.first_row.x, y, 26.0 * s, color);
    }
    let hint = "Explorers are dealt in this order. Esc leaves the table.";
    draw_text(hint, layout.hint.x, layout.hint.y, 20.0 * s, GRAY);
    match lobby.control {
        Control::You => draw_button(layout.start, "Start", start_lit, s),
        _ => {
            let line = format!("Waiting for {} to start", host.name);
            let y = layout.start.y + layout.start.h / 2.0 + 9.0 * s;
            draw_text(&line, layout.start.x, y, 26.0 * s, LIGHTGRAY);
        }
    }
}
