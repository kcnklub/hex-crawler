//! Immediate-mode drawing. No decisions live here: positions come from `view`, rects from `hud`,
//! rules from `game`. Three passes per frame: 3D world, projected nameplates, 2D HUD.

use std::borrow::Cow;
use std::collections::HashSet;
use std::f32::consts::TAU;

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::ability::{AttackFacts, Cost, Effect, EffectFacts, Facts, HealReach, Target};
use crate::assets::{self, ENEMIES, EXPLORERS};
use crate::enemy::Card;
use crate::enemy_sheet::Sheet;
use crate::floor::{FLOOR_TOP, FloorModels};
use crate::game::{
    AbilityUse, DieRef, Game, Kind, MAX_DESTINY_PER_TURN, Phase, Pip, Turn, UnitId, stats,
};
use crate::hud::{
    AbilityRow, AbilityState, Aim, HudHit, HudLayout, LogScroll, TargetOdds, ability_rows,
    ability_states, log_round, visible_log_rows, wrap,
};
use crate::lighting::Lighting;
use crate::menu::{
    Field, LobbyLayout, Menu, MenuHit, MenuLayout, PartyMode, PartyPick, SelectHit, SelectLayout,
};
use crate::roster::{Character, PARTY_SIZE, ROSTER, Rgb};
use crate::session::{Lobby, Play};
use crate::sky::Sky;
use crate::table::Control;
use crate::view::{
    Canvas, Framing, HEX_R, OrbitCamera, Pick, Placement, View, card_height, facing, placements,
    screen_right, wall_span, world_of,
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
pub fn draw_nameplates(play: &Play, view: &View, hud: &HudLayout, fonts: &Fonts) {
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
    let font = &fonts.numbers_bold;
    for (_, top, slot, u) in plates {
        let label = match play.deal.seats.get(&u.id) {
            Some(owner) if shared => format!("{} {owner}", short_label(u.kind, u.id)),
            _ => short_label(u.kind, u.id),
        };
        let size = 16.0 * s;
        let text_w = text_width_in(font, &label, size);
        let pips = u.pips();
        let pip_w = 7.0 * s;
        let w = text_w.max(pips.len() as f32 * pip_w) + 10.0 * s;
        let h = 26.0 * s;
        let stagger = (slot % 2) as f32 * (h + 2.0 * s);
        let (x, y) = (top.x - w / 2.0, top.y - h - 4.0 * s - stagger);
        draw_rectangle(x, y, w, h, with_alpha(BG, 0.8));
        draw_rectangle(x, y, w, 2.0 * s, kind_color(u.kind));
        draw_text_in(font, &label, top.x - text_w / 2.0, y + 15.0 * s, size, TEXT);
        let start = top.x - pips.len() as f32 * pip_w / 2.0;
        for (i, &pip) in pips.iter().enumerate() {
            let r = Rect::new(
                start + i as f32 * pip_w,
                y + h - 7.0 * s,
                pip_w - 2.0 * s,
                4.0 * s,
            );
            draw_rectangle(r.x, r.y, r.w, r.h, pip_color(pip, 1.0));
        }
    }
}

/// Light for a wound not yet taken, red for a wound, bright red for a grievous wound, and dark
/// red for an enemy's wound.
fn pip_color(pip: Pip, alpha: f32) -> Color {
    let c = match pip {
        Pip::Full => Color::new(0.80, 0.84, 0.88, 1.0),
        Pip::Wound => RED_C,
        Pip::GrievousWound => Color::new(1.0, 0.25, 0.2, 1.0),
        Pip::EnemyWound => Color::new(0.42, 0.12, 0.1, 1.0),
    };
    with_alpha(c, alpha)
}

fn short_label(kind: Kind, id: UnitId) -> String {
    format!("{}{id}", stats(kind).label)
}

const fn hex(rgb: u32) -> Color {
    Color::new(
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        1.0,
    )
}

/// The near-black behind the panels.
const BG: Color = hex(0x101318);
const PANEL: Color = hex(0x171b22);
const RAISED: Color = hex(0x1e232c);
const EDGE: Color = hex(0x2c333f);
const TEXT: Color = hex(0xe8eaee);
const SOFT: Color = hex(0xa9afba);
const DIM: Color = hex(0x6b7280);
const TEAL: Color = hex(0x3fd0c0);
const AMBER: Color = hex(0xf0b43c);
const RED_C: Color = hex(0xe0503c);

fn with_alpha(c: Color, a: f32) -> Color {
    Color::new(c.r, c.g, c.b, c.a * a)
}

/// `a` moved toward `b` by `t`.
fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

fn fill(r: Rect, c: Color) {
    draw_rectangle(r.x, r.y, r.w, r.h, c);
}

fn edge(r: Rect, thickness: f32, c: Color) {
    draw_rectangle_lines(r.x, r.y, r.w, r.h, thickness, c);
}

/// A panel: slate with a 1 px edge.
fn panel(r: Rect) {
    fill(r, PANEL);
    draw_rectangle_lines(r.x, r.y, r.w, r.h, 1.0, EDGE);
}

/// The baseline that centres capitals of `size` in `r`.
fn mid_baseline(r: Rect, size: f32) -> f32 {
    r.y + r.h / 2.0 + 0.34 * size
}

fn text_centred(font: &Font, text: &str, r: Rect, size: f32, color: Color) {
    let x = r.x + (r.w - text_width_in(font, text, size)) / 2.0;
    draw_text_in(font, text, x, mid_baseline(r, size), size, color);
}

/// Draws `text` ending at `right` and returns where it starts.
fn text_right(font: &Font, text: &str, right: f32, y: f32, size: f32, color: Color) -> f32 {
    let x = right - text_width_in(font, text, size);
    draw_text_in(font, text, x, y, size, color);
    x
}

/// A key cap: a small raised square with the key's name on it.
fn key_cap(r: Rect, label: &str, fonts: &Fonts, lit: bool, s: f32) {
    fill(r, if lit { EDGE } else { RAISED });
    edge(r, 1.0, if lit { SOFT } else { EDGE });
    fill(Rect::new(r.x, r.bottom() - 2.0 * s, r.w, 2.0 * s), BG);
    let size = (r.h * 0.62).min(15.0 * s);
    text_centred(
        &fonts.numbers_bold,
        label,
        r,
        size,
        if lit { TEXT } else { SOFT },
    );
}

/// Pass 3: the 2D HUD, every position taken from `hud` and every pixel size scaled by it.
/// `hovered` is the enemy card whose initiative card is under the mouse, drawn on top of all.
/// `log` learns how many rows the log has, so its scroll stays inside it. `help` shows the
/// controls.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud(
    play: &Play,
    hud: &HudLayout,
    aim: Aim,
    uses: &[AbilityUse],
    art: &Art,
    fonts: &Fonts,
    hovered: Option<(&'static Card, Rect)>,
    log: &mut LogScroll,
    help: bool,
) {
    let game = &play.deal.game;
    draw_top_bar(game, hud, art, fonts, help);
    draw_sheet(play, hud, aim, uses, art, fonts);
    draw_log(game, hud, fonts, log);
    if matches!(game.phase, Phase::Victory | Phase::Defeat) {
        draw_banner(play, hud, fonts);
    }
    if help {
        draw_help(hud, fonts);
    }
    if let Some((card, anchor)) = hovered {
        draw_enemy_card(
            &card.sheet(game.threat),
            hud.enemy_card_popup(anchor),
            hud.scale,
            fonts,
        );
    }
}

/// After a game: what starts the next one, as this window sees it.
fn next_game_line(play: &Play) -> String {
    match play.control {
        Control::You => "Press R to play again".to_string(),
        _ => format!("Waiting for {} to start a new game", play.table.host()),
    }
}

fn draw_top_bar(game: &Game, hud: &HudLayout, art: &Art, fonts: &Fonts, help: bool) {
    let s = hud.scale;
    let bar = hud.top_bar;
    // Bars are opaque because the board renders full-window and bars swallow clicks.
    fill(bar, BG);
    fill(Rect::new(bar.x, bar.bottom() - 1.0, bar.w, 1.0), EDGE);
    draw_text_in(&fonts.numbers, "ROUND", 20.0 * s, 30.0 * s, 14.0 * s, DIM);
    let number = game.round.number.to_string();
    draw_text_in(
        &fonts.numbers_bold,
        &number,
        20.0 * s,
        58.0 * s,
        32.0 * s,
        TEXT,
    );
    let active = game.active_unit();
    for (i, turn, rect) in hud.initiative_cards(game) {
        let members = game.members(turn);
        let first = members[0];
        let done = i < game.round.index;
        let acting = members.iter().any(|u| Some(u.id) == active);
        let fade = if done { 0.35 } else { 1.0 };
        let caption = match turn {
            Turn::Unit(id) => short_label(first.kind, id),
            Turn::Group(_) => format!("{} ×{}", stats(first.kind).label, members.len()),
        };
        draw_initiative_card(rect, first.kind, &caption, fade, art, fonts, s);
        let strip = Rect::new(
            rect.x + 3.0 * s,
            rect.bottom() - 6.0 * s,
            rect.w - 6.0 * s,
            3.0 * s,
        );
        match turn {
            Turn::Unit(_) => {
                let pips = first.pips();
                for (&pip, r) in pips.iter().zip(split(strip, pips.len(), s)) {
                    fill(r, pip_color(pip, fade));
                }
            }
            Turn::Group(_) => {
                for (u, r) in members.iter().zip(split(strip, members.len(), s)) {
                    let acted = done || (i == game.round.index && active.is_some_and(|a| u.id < a));
                    let c = if Some(u.id) == active {
                        TEXT
                    } else if acted {
                        EDGE
                    } else {
                        with_alpha(kind_color(first.kind), fade)
                    };
                    fill(r, c);
                }
            }
        }
        if acting {
            let lit = Rect::new(
                rect.x - 2.0 * s,
                rect.y - 2.0 * s,
                rect.w + 4.0 * s,
                rect.h + 4.0 * s,
            );
            edge(lit, 2.0 * s, kind_color(first.kind));
            fill(
                Rect::new(rect.x, bar.bottom() - 3.0 * s, rect.w, 3.0 * s),
                kind_color(first.kind),
            );
        }
    }
    key_cap(hud.help_key, "?", fonts, help, s);
}

/// `n` equal slots along `strip`, one per wound or group member.
fn split(strip: Rect, n: usize, s: f32) -> impl Iterator<Item = Rect> {
    let w = strip.w / n.max(1) as f32;
    (0..n).map(move |k| Rect::new(strip.x + k as f32 * w, strip.y, w - 1.5 * s, strip.h))
}

/// An initiative card: the portrait with its caption over the foot, leaving the bottom strip to
/// the caller.
fn draw_initiative_card(
    rect: Rect,
    kind: Kind,
    caption: &str,
    fade: f32,
    art: &Art,
    fonts: &Fonts,
    s: f32,
) {
    panel(rect);
    let pic = Rect::new(rect.x + 1.0, rect.y + 1.0, rect.w - 2.0, rect.h - 9.0 * s);
    draw_portrait(pic, kind, art, fade);
    let foot = Rect::new(pic.x, pic.bottom() - 14.0 * s, pic.w, 14.0 * s);
    fill(foot, with_alpha(BG, 0.75));
    text_centred(
        &fonts.numbers_bold,
        caption,
        foot,
        13.0 * s,
        with_alpha(TEXT, fade),
    );
}

/// The unit's portrait filling `r`, or a block in its colour when there is no art.
fn draw_portrait(r: Rect, kind: Kind, art: &Art, alpha: f32) {
    match art.portraits.get(stats(kind).label) {
        Some(t) => draw_texture_ex(
            t,
            r.x,
            r.y,
            Color::new(1.0, 1.0, 1.0, alpha),
            DrawTextureParams {
                dest_size: Some(r.size()),
                ..Default::default()
            },
        ),
        None => fill(r, with_alpha(kind_color(kind), alpha)),
    }
}

/// The header's second line: whose turn it is, and what the player does next.
fn status_line(play: &Play) -> (String, Color) {
    let game = &play.deal.game;
    match &game.phase {
        Phase::ExplorerActivation { selected_die, .. } => match play.control {
            Control::Waiting(player) => (format!("WAITING FOR {}", player.to_uppercase()), AMBER),
            _ if selected_die.is_some() => ("YOUR TURN · PICK A LIT TARGET".into(), TEAL),
            _ => ("YOUR TURN · PICK A DIE".into(), TEAL),
        },
        Phase::EnemyActivation { unit, .. } => {
            let u = game.unit(*unit).unwrap();
            let name = u.label().to_uppercase();
            match u.group {
                Some(_) => {
                    let members = game.members(u.turn());
                    let k = members.iter().position(|m| m.id == u.id).unwrap() + 1;
                    (format!("{name} ACTING · {k}/{}", members.len()), RED_C)
                }
                None => (format!("{name} ACTING"), RED_C),
            }
        }
        Phase::Victory => ("VICTORY".into(), TEAL),
        Phase::Defeat => ("DEFEAT".into(), RED_C),
    }
}

fn draw_sheet(
    play: &Play,
    hud: &HudLayout,
    aim: Aim,
    uses: &[AbilityUse],
    art: &Art,
    fonts: &Fonts,
) {
    let game = &play.deal.game;
    let s = hud.scale;
    fill(hud.sheet, PANEL);
    fill(
        Rect::new(hud.sheet.right() - 1.0, hud.sheet.y, 1.0, hud.sheet.h),
        EDGE,
    );
    let Some(explorer) = game.shown_explorer() else {
        return;
    };
    let kind = explorer.kind;
    let accent = kind_color(kind);
    let h = hud.header;
    fill(h, mix(PANEL, accent, 0.22));
    fill(Rect::new(h.x, h.bottom() - 3.0 * s, h.w, 3.0 * s), accent);
    draw_portrait(hud.portrait, kind, art, 1.0);
    edge(hud.portrait, 1.0, accent);
    let x = hud.portrait.right() + 12.0 * s;
    let name = stats(kind).name.to_uppercase();
    draw_text_in(
        &fonts.numbers_bold,
        &name,
        x,
        h.y + 32.0 * s,
        22.0 * s,
        TEXT,
    );
    let (status, status_color) = status_line(play);
    draw_text_in(
        &fonts.numbers_bold,
        &status,
        x,
        h.y + 52.0 * s,
        14.0 * s,
        status_color,
    );
    let pips = explorer.pips();
    for (i, &pip) in pips.iter().enumerate() {
        let r = Rect::new(x + i as f32 * 18.0 * s, h.y + 62.0 * s, 15.0 * s, 7.0 * s);
        fill(r, pip_color(pip, 1.0));
    }

    let yours = play.control == Control::You;
    let activation = match &game.phase {
        Phase::ExplorerActivation {
            unit,
            dice,
            selected_die,
            destiny_spent,
        } => Some((*unit, dice, *selected_die, *destiny_spent)),
        _ => None,
    };
    for (i, &rect) in hud.dice.iter().enumerate() {
        match activation.and_then(|(_, dice, selected, _)| Some((dice.get(i)?, selected))) {
            Some((d, selected)) => {
                let lit = selected == Some(DieRef::Own(i));
                let lift = if lit { 4.0 * s } else { 0.0 };
                let r = Rect::new(rect.x, rect.y - lift, rect.w, rect.h);
                let (face, pip) = if d.spent { (RAISED, EDGE) } else { (TEXT, BG) };
                let hover = yours && aim == Aim::Hud(HudHit::Die(DieRef::Own(i))) && !d.spent;
                draw_die(r, d.value, if hover { WHITE } else { face }, pip);
                if lit {
                    edge(grow(r, 3.0 * s), 3.0 * s, accent);
                }
            }
            None => {
                let pips = explorer.pips();
                let lost = activation.map_or(0, |(_, dice, _, _)| dice.len());
                match pips.get(i).filter(|_| activation.is_some() && i >= lost) {
                    Some(&pip) => draw_lost_die(rect, pip, s),
                    None => edge(rect, 1.0, EDGE),
                }
            }
        }
    }

    let label = hud.destiny_label;
    let after = draw_text_in_returning(
        &fonts.numbers_bold,
        "DESTINY",
        label.x,
        label.y,
        15.0 * s,
        AMBER,
    );
    let spent = activation.map_or(0, |(_, _, _, spent)| spent);
    let used = format!("{spent}/{MAX_DESTINY_PER_TURN}");
    draw_text_in(
        &fonts.numbers,
        &used,
        after + 6.0 * s,
        label.y,
        15.0 * s,
        SOFT,
    );
    let at_limit = spent >= MAX_DESTINY_PER_TURN;
    let selected = activation.and_then(|(_, _, selected, _)| selected);
    for (i, &rect) in hud.destiny.iter().enumerate() {
        let Some(d) = game.round.destiny.get(i) else {
            edge(rect, 1.0, EDGE);
            continue;
        };
        let lit = selected == Some(DieRef::Destiny(i));
        let (face, pip) = if d.spent {
            (RAISED, EDGE)
        } else if at_limit || activation.is_none() {
            (mix(PANEL, AMBER, 0.35), PANEL)
        } else {
            (AMBER, BG)
        };
        let lift = if lit { 3.0 * s } else { 0.0 };
        let r = Rect::new(rect.x, rect.y - lift, rect.w, rect.h);
        draw_die(r, d.value, face, pip);
        if lit {
            edge(grow(r, 2.0 * s), 2.0 * s, accent);
        }
    }

    if let Some(loadout) = stats(kind).loadout() {
        let facts = loadout.facts();
        let states = match activation {
            Some(_) => ability_states(game, uses),
            None => vec![AbilityState::NoDieSelected; facts.len()],
        };
        let rows = ability_rows(hud.abilities, &facts, s);
        let sheet = AbilitySheet {
            facts: &facts,
            states: &states,
            aimed: aim.odds(game),
            selected: game.selected_value(),
        };
        sheet.draw(&rows, fonts, s);
    }

    let b = hud.end_button;
    match (activation, play.control) {
        (Some(_), Control::You) => {
            let hover = aim == Aim::Hud(HudHit::EndButton);
            fill(
                b,
                if hover {
                    mix(RAISED, accent, 0.35)
                } else {
                    mix(RAISED, accent, 0.18)
                },
            );
            edge(b, 1.0, accent);
            text_centred(&fonts.numbers_bold, "END ACTIVATION", b, 19.0 * s, TEXT);
            let key = Rect::new(b.right() - 62.0 * s, b.y + 12.0 * s, 50.0 * s, 22.0 * s);
            key_cap(key, "SPACE", fonts, false, s);
        }
        _ => {
            fill(b, RAISED);
            edge(b, 1.0, EDGE);
            let line = match game.phase {
                Phase::Victory | Phase::Defeat => next_game_line(play).to_uppercase(),
                _ => status_line(play).0,
            };
            text_centred(&fonts.numbers_bold, &line, b, 15.0 * s, DIM);
        }
    }
}

/// `r` grown by `by` on every side.
fn grow(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

/// Like `draw_text_in`, returning where the text ends.
fn draw_text_in_returning(font: &Font, text: &str, x: f32, y: f32, size: f32, color: Color) -> f32 {
    draw_text_in(font, text, x, y, size, color);
    x + text_width_in(font, text, size)
}

/// As in "1 hex" or "2 hexes".
fn hexes(n: u32) -> String {
    match n {
        1 => "1 hex".to_string(),
        n => format!("{n} hexes"),
    }
}

/// The cost badge's text: ANY, 4+ or 6.
fn cost_badge(cost: Cost) -> String {
    match cost {
        Cost::AnyDie => "ANY".to_string(),
        Cost::AtLeast(min_die) => format!("{min_die}+"),
        Cost::Six => "6".to_string(),
    }
}

/// What a move or a heal says on its header line.
fn header_detail(effect: &EffectFacts) -> Option<String> {
    match effect {
        EffectFacts::Move { max_distance } => Some(format!("up to {}", hexes(*max_distance))),
        EffectFacts::Heal { wounds, reach } => {
            let n = match wounds {
                1 => "+1 wound".to_string(),
                n => format!("+{n} wounds"),
            };
            Some(match reach {
                HealReach::SelfOnly => format!("{n}, self"),
                HealReach::Friends { max_distance } => {
                    format!("{n}, up to {}", hexes(*max_distance))
                }
            })
        }
        EffectFacts::Attack(_) => None,
    }
}

/// The tags under an attack's bands: its damage, what each die face buys, and torrent. A
/// volley the selected die buys is lit.
fn attack_tags(a: &AttackFacts, selected: Option<u8>) -> Vec<(String, bool)> {
    let damage = format!("DMG {} · CRIT {}", a.hit_damage, a.crit_damage);
    let volleys = a.volleys.iter().map(|v| {
        let faces = if v.min_die == v.max_die {
            v.min_die.to_string()
        } else {
            format!("{}-{}", v.min_die, v.max_die)
        };
        let reroll = if v.reroll_misses { " RE-ROLL MISS" } else { "" };
        let lit = selected.is_some_and(|d| (v.min_die..=v.max_die).contains(&d));
        (format!("{faces}: ×{}{reroll}", v.attacks), lit)
    });
    std::iter::once((damage, false))
        .chain(volleys)
        .chain(a.torrent.then(|| ("TORRENT".to_string(), false)))
        .collect()
}

/// One explorer's abilities as the sheet shows them, in game and on the select screen.
struct AbilitySheet<'a> {
    facts: &'a [Facts],
    states: &'a [AbilityState],
    /// The roll a click would make, which lights its row and band.
    aimed: Option<TargetOdds>,
    /// The selected die's face, which lights the volley it buys.
    selected: Option<u8>,
}

impl AbilitySheet<'_> {
    fn draw(&self, rows: &[AbilityRow], fonts: &Fonts, s: f32) {
        for (slot, ((f, &state), row)) in self.facts.iter().zip(self.states).zip(rows).enumerate() {
            let aimed = self.aimed.filter(|o| o.ability == slot);
            self.draw_row(f, state, aimed, row, fonts, s);
        }
    }

    fn draw_row(
        &self,
        f: &Facts,
        state: AbilityState,
        aimed: Option<TargetOdds>,
        row: &AbilityRow,
        fonts: &Fonts,
        s: f32,
    ) {
        use AbilityState::{NoDieSelected, NoTarget, Ready, TooLow};
        let r = row.rect;
        let ready = state == Ready;
        let back = match (aimed.is_some(), ready) {
            (true, _) => mix(RAISED, TEAL, 0.16),
            (false, true) => mix(RAISED, TEAL, 0.07),
            (false, false) => RAISED,
        };
        fill(r, back);
        if aimed.is_some() {
            edge(r, 1.0, TEAL);
        }
        if ready || aimed.is_some() {
            fill(Rect::new(r.x, r.y, 3.0 * s, r.h), TEAL);
        }
        let (name_color, detail_color) = match state {
            Ready => (TEXT, SOFT),
            NoDieSelected => (mix(TEXT, SOFT, 0.4), SOFT),
            TooLow | NoTarget => (DIM, DIM),
        };
        let h = row.header;
        let key = Rect::new(
            h.x + 9.0 * s,
            h.y + (h.h - 19.0 * s) / 2.0,
            19.0 * s,
            19.0 * s,
        );
        key_cap(key, f.key, fonts, ready, s);
        let base = mid_baseline(h, 16.0 * s) + 1.0 * s;
        draw_text_in(
            &fonts.body_bold,
            f.name,
            key.right() + 9.0 * s,
            base,
            16.0 * s,
            name_color,
        );
        let badge = Rect::new(
            h.right() - 46.0 * s,
            h.y + (h.h - 18.0 * s) / 2.0,
            38.0 * s,
            18.0 * s,
        );
        let (badge_edge, badge_text) = match state {
            TooLow => (RED_C, RED_C),
            Ready => (TEAL, TEAL),
            NoDieSelected | NoTarget => (EDGE, SOFT),
        };
        fill(
            badge,
            if state == TooLow {
                mix(RAISED, RED_C, 0.15)
            } else {
                PANEL
            },
        );
        edge(badge, 1.0, badge_edge);
        text_centred(
            &fonts.numbers_bold,
            &cost_badge(f.cost),
            badge,
            14.0 * s,
            badge_text,
        );
        let right = badge.x - 8.0 * s;
        if state == NoTarget {
            let tag = "NO TARGET";
            let w = text_width_in(&fonts.numbers_bold, tag, 12.0 * s) + 10.0 * s;
            let t = Rect::new(right - w, h.y + (h.h - 16.0 * s) / 2.0, w, 16.0 * s);
            edge(t, 1.0, DIM);
            text_centred(&fonts.numbers_bold, tag, t, 12.0 * s, DIM);
        } else if let Some(detail) = header_detail(&f.effect) {
            text_right(&fonts.body, &detail, right, base, 14.0 * s, detail_color);
        }
        let EffectFacts::Attack(a) = &f.effect else {
            return;
        };
        for (i, (band, line)) in a.bands.iter().zip(&row.bands).enumerate() {
            let lit = aimed.is_some_and(|o| o.band == i);
            if lit {
                fill(
                    Rect::new(line.x + 3.0 * s, line.y, line.w - 3.0 * s, line.h),
                    with_alpha(TEAL, 0.22),
                );
            }
            let base = mid_baseline(*line, 14.0 * s);
            let (strong, weak) = if lit {
                (TEXT, TEXT)
            } else {
                (detail_color, DIM)
            };
            draw_text_in(
                &fonts.body,
                &band.distance,
                line.x + 12.0 * s,
                base,
                13.5 * s,
                weak,
            );
            let Some(roll) = &band.roll else {
                draw_text_in(
                    &fonts.body,
                    "no attack",
                    line.x + 74.0 * s,
                    base,
                    13.5 * s,
                    DIM,
                );
                continue;
            };
            draw_text_in(
                &fonts.body,
                &roll.dice,
                line.x + 74.0 * s,
                base,
                13.5 * s,
                strong,
            );
            let crit = format!("crit {}%", roll.crit.percent());
            text_right(
                &fonts.numbers,
                &crit,
                line.right() - 8.0 * s,
                base,
                14.0 * s,
                if lit { AMBER } else { weak },
            );
            let hit = format!("{}%", roll.hit.percent());
            text_right(
                &fonts.numbers_bold,
                &hit,
                line.right() - 60.0 * s,
                base,
                15.0 * s,
                strong,
            );
            let bar_right = line.right() - 96.0 * s;
            let bar_w = (bar_right - line.x - 166.0 * s).clamp(30.0 * s, 130.0 * s);
            let bar = Rect::new(
                bar_right - bar_w,
                line.y + line.h / 2.0 - 3.0 * s,
                bar_w,
                6.0 * s,
            );
            fill(bar, BG);
            let hit_w = bar.w * roll.hit.percent() as f32 / 100.0;
            let crit_w = bar.w * roll.crit.percent() as f32 / 100.0;
            let hit_color = if lit || ready { TEAL } else { SOFT };
            fill(
                Rect::new(bar.x, bar.y, hit_w, bar.h),
                with_alpha(hit_color, 0.75),
            );
            fill(
                Rect::new(bar.x, bar.y, crit_w, bar.h),
                if lit { AMBER } else { hit_color },
            );
        }
        if let Some(line) = row.tags {
            let mut x = line.x + 12.0 * s;
            for (tag, lit) in attack_tags(a, self.selected) {
                let size = 12.0 * s;
                let w = text_width_in(&fonts.numbers_bold, &tag, size) + 10.0 * s;
                let t = Rect::new(x, line.y + 2.0 * s, w, line.h - 4.0 * s);
                let (edge_c, text_c) = if lit {
                    (AMBER, AMBER)
                } else {
                    (EDGE, detail_color)
                };
                fill(t, PANEL);
                edge(t, 1.0, edge_c);
                text_centred(&fonts.numbers_bold, &tag, t, size, text_c);
                x += w + 5.0 * s;
            }
        }
    }
}

/// The log column: newest at the bottom and brightest, a rule at each new round, and a cue
/// while scrolled up. Folded, just its tab.
fn draw_log(game: &Game, hud: &HudLayout, fonts: &Fonts, scroll: &mut LogScroll) {
    let s = hud.scale;
    let l = hud.log;
    fill(l, PANEL);
    fill(Rect::new(l.x, l.y, 1.0, l.h), EDGE);
    if !hud.log_open {
        for (i, c) in ["L", "O", "G"].iter().enumerate() {
            let r = Rect::new(l.x, l.y + 14.0 * s + i as f32 * 18.0 * s, l.w, 18.0 * s);
            text_centred(&fonts.numbers_bold, c, r, 15.0 * s, SOFT);
        }
        let c = vec2(l.center().x, l.y + 84.0 * s);
        let k = 5.0 * s;
        draw_triangle(
            c + vec2(k * 0.6, -k),
            c + vec2(k * 0.6, k),
            c + vec2(-k * 0.6, 0.0),
            DIM,
        );
        return;
    }
    let tab = hud.log_tab;
    fill(Rect::new(tab.x, tab.bottom() - 1.0, tab.w, 1.0), EDGE);
    draw_text_in(
        &fonts.numbers_bold,
        "LOG",
        tab.x + 12.0 * s,
        mid_baseline(tab, 16.0 * s),
        16.0 * s,
        TEXT,
    );
    let key = Rect::new(tab.right() - 52.0 * s, tab.y + 7.0 * s, 20.0 * s, 20.0 * s);
    key_cap(key, "L", fonts, false, s);
    let c = vec2(tab.right() - 18.0 * s, tab.center().y);
    let k = 5.0 * s;
    draw_triangle(
        c + vec2(-k * 0.6, -k),
        c + vec2(-k * 0.6, k),
        c + vec2(k * 0.6, 0.0),
        DIM,
    );

    let body = hud.log_body;
    let size = 14.5 * s;
    let rows: Vec<(usize, LogRow)> = game
        .log
        .iter()
        .enumerate()
        .flat_map(|(i, line)| {
            let rows = match log_round(line) {
                Some(n) => vec![LogRow::Round(n)],
                None => wrap(line, body.w, |t| text_width_in(&fonts.body, t, size))
                    .into_iter()
                    .map(LogRow::Text)
                    .collect(),
            };
            rows.into_iter().map(move |r| (i, r))
        })
        .collect();
    let window = hud.log_rows();
    scroll.update(rows.len(), window);
    let shown = visible_log_rows(rows.len(), window, scroll.rows_up());
    let newest = game.log.len().saturating_sub(1);
    for (k, (line, row)) in rows[shown].iter().enumerate() {
        let r = Rect::new(
            body.x,
            body.y + k as f32 * hud.log_step,
            body.w,
            hud.log_step,
        );
        match row {
            LogRow::Round(n) => {
                let label = format!("ROUND {n}");
                let w = text_width_in(&fonts.numbers_bold, &label, 12.0 * s);
                let mid = r.center().y;
                let gap = 6.0 * s;
                let lx = r.center().x - w / 2.0;
                draw_line(r.x, mid, lx - gap, mid, 1.0, EDGE);
                draw_line(lx + w + gap, mid, r.right(), mid, 1.0, EDGE);
                draw_text_in(
                    &fonts.numbers_bold,
                    &label,
                    lx,
                    mid_baseline(r, 12.0 * s),
                    12.0 * s,
                    DIM,
                );
            }
            LogRow::Text(text) => {
                let age = (newest - line) as f32;
                let color = if age == 0.0 {
                    WHITE
                } else {
                    mix(SOFT, DIM, (age / 10.0).min(1.0))
                };
                let font = if age == 0.0 {
                    &fonts.body_semibold
                } else {
                    &fonts.body
                };
                draw_text_in(font, text, r.x, r.y + 0.75 * hud.log_step, size, color);
            }
        }
    }
    if scroll.rows_up() > 0 {
        let cue = Rect::new(l.x + 1.0, l.bottom() - 26.0 * s, l.w - 1.0, 26.0 * s);
        fill(cue, mix(PANEL, AMBER, 0.12));
        fill(Rect::new(cue.x, cue.y, cue.w, 1.0), AMBER);
        let n = scroll.rows_up();
        let text = format!(
            "{n} NEWER {} · SCROLL DOWN",
            if n == 1 { "ROW" } else { "ROWS" }
        );
        text_centred(&fonts.numbers_bold, &text, cue, 13.0 * s, AMBER);
    }
}

/// One wrapped row of the log as drawn.
enum LogRow {
    Round(u32),
    Text(String),
}

/// The controls, over the board below the help key.
fn draw_help(hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let r = hud.help;
    fill(r, with_alpha(BG, 0.94));
    edge(r, 1.0, EDGE);
    draw_text_in(
        &fonts.numbers_bold,
        "CONTROLS",
        r.x + 16.0 * s,
        r.y + 26.0 * s,
        16.0 * s,
        TEXT,
    );
    let destiny = format!("Destiny die, shared, {MAX_DESTINY_PER_TURN} per activation");
    let lines = [
        ("1-4", "Pick an action die"),
        ("5-9", destiny.as_str()),
        ("CLICK", "Use the die on a lit target"),
        ("Z X C V B", "Hold to use that ability instead"),
        ("SPACE", "End the activation"),
        ("L", "Fold or unfold the log"),
        ("RIGHT-DRAG, ARROWS", "Orbit the camera"),
        ("MIDDLE-DRAG, WASD", "Pan"),
        ("WHEEL, - =", "Zoom at the cursor"),
        ("HOME", "Frame the whole board"),
        ("ESC", "Leave the table"),
    ];
    for (i, (keys, what)) in lines.iter().enumerate() {
        let y = r.y + 52.0 * s + i as f32 * 17.0 * s;
        draw_text_in(
            &fonts.numbers_bold,
            keys,
            r.x + 16.0 * s,
            y,
            13.0 * s,
            AMBER,
        );
        draw_text_in(&fonts.body, what, r.x + 160.0 * s, y, 14.0 * s, SOFT);
    }
}

const CARD_FACE: Color = PANEL;
const CARD_EDGE: Color = EDGE;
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
struct CardPen<'f> {
    x: f32,
    y: f32,
    width: f32,
    s: f32,
    fonts: &'f Fonts,
}

impl<'f> CardPen<'f> {
    fn new(face: Rect, s: f32, fonts: &'f Fonts) -> CardPen<'f> {
        draw_rectangle(face.x, face.y, face.w, face.h, CARD_FACE);
        draw_rectangle_lines(face.x, face.y, face.w, face.h, 2.0 * s, CARD_EDGE);
        let pad = 12.0 * s;
        CardPen {
            x: face.x + pad,
            y: face.y + pad,
            width: face.w - 2.0 * pad,
            s,
            fonts,
        }
    }

    /// A black bar across the face with a heading on it, like the printed card's section bars.
    fn bar(&mut self, heading: &str) {
        let s = self.s;
        let h = 24.0 * s;
        draw_rectangle(self.x, self.y, self.width, h, BLACK);
        let heading = heading.to_uppercase();
        let (x, y) = (self.x + 8.0 * s, self.y + 17.0 * s);
        draw_text_in(
            &self.fonts.numbers_bold,
            &heading,
            x,
            y,
            17.0 * s,
            CARD_TEXT,
        );
        self.y += h + 6.0 * s;
    }

    /// Wrapped lines of text across the full width.
    fn paragraph(&mut self, line: &str, size: f32, color: Color) {
        let step = size * 1.15;
        let font = &self.fonts.body;
        for row in wrap(line, self.width, |t| text_width_in(font, t, size)) {
            draw_text_in(font, &row, self.x, self.y + size * 0.8, size, color);
            self.y += step;
        }
        self.y += 4.0 * self.s;
    }

    /// A grid with the given column widths, each row as tall as its most wrapped cell.
    fn table(&mut self, widths: &[f32], rows: &[CardRow]) {
        let pad = 4.0 * self.s;
        let top = self.y;
        let font = &self.fonts.body;
        for row in rows {
            let wrapped: Vec<Vec<String>> = row
                .cells
                .iter()
                .zip(widths)
                .map(|(cell, &w)| {
                    let rows = wrap(cell, w - 2.0 * pad, |t| text_width_in(font, t, row.size));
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
                    draw_text_in(font, line, x + pad, baseline, row.size, row.color);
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

/// `first` for the leftmost column, and the rest of `width` shared by the other `n - 1`.
fn column_widths(width: f32, first: f32, n: usize) -> Vec<f32> {
    let rest = (width - first) / (n - 1) as f32;
    std::iter::once(first)
        .chain(std::iter::repeat_n(rest, n - 1))
        .collect()
}

/// The hovered enemy's card, its front and back side by side.
fn draw_enemy_card(sheet: &Sheet, [front, back]: [Rect; 2], s: f32, fonts: &Fonts) {
    let text = 15.0 * s;
    let mut pen = CardPen::new(front, s, fonts);
    let name = sheet.name.to_uppercase();
    let (x, y) = (pen.x, pen.y + 22.0 * s);
    draw_text_in(&fonts.numbers_bold, &name, x, y, 28.0 * s, CARD_TEXT);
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

    let mut pen = CardPen::new(back, s, fonts);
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

/// A small tag beside the cursor naming what a click there will do.
pub fn draw_cursor_label(label: &str, cursor: Vec2, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let size = 16.0 * s;
    let pad = 7.0 * s;
    let (w, h) = (
        text_width_in(&fonts.body_semibold, label, size) + 2.0 * pad,
        26.0 * s,
    );
    let x = (cursor.x + 18.0 * s).min(hud.screen.x - w);
    let y = cursor.y + 18.0 * s;
    let r = Rect::new(x, y, w, h);
    fill(r, with_alpha(BG, 0.92));
    edge(r, 1.0, EDGE);
    fill(Rect::new(r.x, r.y, 3.0 * s, r.h), TEAL);
    draw_text_in(
        &fonts.body_semibold,
        label,
        x + pad,
        mid_baseline(r, size),
        size,
        TEXT,
    );
}

fn draw_die(rect: Rect, value: u8, face: Color, pip: Color) {
    fill(rect, face);
    fill(
        Rect::new(rect.x, rect.bottom() - rect.h * 0.08, rect.w, rect.h * 0.08),
        mix(face, BLACK, 0.3),
    );
    let c = rect.center();
    let o = rect.w * 0.26;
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
        draw_circle(c.x + dx * o, c.y + dy * o, rect.w * 0.085, pip);
    }
}

/// The outcome as a wide band across the middle of the board.
fn draw_banner(play: &Play, hud: &HudLayout, fonts: &Fonts) {
    let game = &play.deal.game;
    let s = hud.scale;
    let (title, color) = if game.phase == Phase::Victory {
        ("VICTORY", TEAL)
    } else {
        ("DEFEAT", RED_C)
    };
    let stage = hud.canvas().stage;
    let band = Rect::new(stage.x, stage.center().y - 70.0 * s, stage.w, 130.0 * s);
    fill(band, with_alpha(BG, 0.88));
    fill(Rect::new(band.x, band.y, band.w, 2.0 * s), color);
    fill(
        Rect::new(band.x, band.bottom() - 2.0 * s, band.w, 2.0 * s),
        color,
    );
    let head = Rect::new(band.x, band.y + 14.0 * s, band.w, 64.0 * s);
    text_centred(&fonts.numbers_bold, title, head, 68.0 * s, color);
    let next = Rect::new(band.x, band.y + 88.0 * s, band.w, 24.0 * s);
    text_centred(
        &fonts.body_semibold,
        &next_game_line(play),
        next,
        20.0 * s,
        TEXT,
    );
}

/// One line while a joiner dials or waits for the host's first table.
pub fn draw_connecting(address: &str, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let line = format!("CONNECTING TO {address}");
    let mid = Rect::new(0.0, hud.screen.y / 2.0 - 40.0 * s, hud.screen.x, 40.0 * s);
    text_centred(&fonts.numbers_bold, &line, mid, 30.0 * s, TEXT);
    let below = Rect::new(0.0, mid.bottom() + 6.0 * s, hud.screen.x, 24.0 * s);
    text_centred(&fonts.body, "Esc goes back", below, 18.0 * s, SOFT);
}

/// The sky behind the menu screens, looking out at the fortress.
pub fn draw_backdrop(scenery: &Scenery, screen: Vec2) {
    let full = Canvas {
        size: screen,
        stage: Rect::new(0.0, 0.0, screen.x, screen.y),
    };
    let framing = Framing {
        centre: Vec3::ZERO,
        radius: 10.0,
        half_extents: Vec2::ZERO,
    };
    let pose = OrbitCamera::posed(MENU_YAW.to_radians(), MENU_PITCH.to_radians(), 1.0);
    scenery.sky.draw(&pose.view(&framing, full));
}

/// The menu camera's pose, in degrees, which puts the fortress right of the menu column.
const MENU_YAW: f32 = 15.0;
const MENU_PITCH: f32 = 12.0;

/// A shade from the left edge, darkest there and clear at `width`, so text over the sky reads.
fn shade_left(screen: Vec2, width: f32) {
    let solid = width * 0.55;
    fill(Rect::new(0.0, 0.0, solid, screen.y), with_alpha(BG, 0.85));
    let strips = 24;
    let w = (width - solid) / strips as f32;
    for i in 0..strips {
        let a = 0.85 * (1.0 - (i as f32 + 0.5) / strips as f32);
        fill(
            Rect::new(solid + i as f32 * w, 0.0, w + 0.5, screen.y),
            with_alpha(BG, a),
        );
    }
}

/// How a button looks: plain slate, filled in the accent colour, or greyed out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    Accent,
    Off,
}

fn button(r: Rect, label: &str, look: Look, hovered: bool, fonts: &Fonts, s: f32) {
    let (back, rim, text) = match (look, hovered) {
        (Look::Accent, false) => (mix(PANEL, TEAL, 0.75), TEAL, BG),
        (Look::Accent, true) => (TEAL, WHITE, BG),
        (Look::Plain, false) => (PANEL, EDGE, SOFT),
        (Look::Plain, true) => (RAISED, SOFT, TEXT),
        (Look::Off, _) => (with_alpha(PANEL, 0.8), EDGE, DIM),
    };
    fill(r, back);
    edge(r, 1.0, rim);
    text_centred(&fonts.numbers_bold, label, r, 19.0 * s, text);
}

/// A labelled text field. The focused one has an accent edge and a caret.
#[allow(clippy::too_many_arguments)]
fn field(
    r: Rect,
    label_at: Vec2,
    label: &str,
    text: &str,
    focused: bool,
    accent: Color,
    fonts: &Fonts,
    s: f32,
) {
    draw_text_in(
        &fonts.numbers_bold,
        label,
        label_at.x,
        label_at.y,
        13.0 * s,
        DIM,
    );
    fill(r, with_alpha(PANEL, 0.92));
    edge(r, 1.0, if focused { accent } else { EDGE });
    if focused {
        fill(Rect::new(r.x, r.y, 3.0 * s, r.h), accent);
    }
    let base = mid_baseline(r, 18.0 * s);
    let end = draw_text_in_returning(&fonts.body, text, r.x + 12.0 * s, base, 18.0 * s, TEXT);
    if focused {
        fill(
            Rect::new(end + 2.0 * s, r.y + 9.0 * s, 2.0 * s, r.h - 18.0 * s),
            accent,
        );
    }
}

/// One line of the title screen's list. Hovered, it slides right beside an accent bar.
fn menu_item(r: Rect, label: &str, hovered: bool, accent: Color, fonts: &Fonts, s: f32) {
    let slide = if hovered { 14.0 * s } else { 0.0 };
    if hovered {
        fill(r, with_alpha(accent, 0.10));
        fill(
            Rect::new(r.x, r.y + 8.0 * s, 4.0 * s, r.h - 16.0 * s),
            accent,
        );
    }
    let color = if hovered { TEXT } else { SOFT };
    let base = mid_baseline(r, 30.0 * s);
    draw_text_in(
        &fonts.numbers_bold,
        label,
        r.x + 16.0 * s + slide,
        base,
        30.0 * s,
        color,
    );
}

/// Two side by side halves, the chosen one filled.
#[allow(clippy::too_many_arguments)]
fn segment(r: Rect, label: &str, on: bool, hovered: bool, accent: Color, fonts: &Fonts, s: f32) {
    let (back, text) = match (on, hovered) {
        (true, _) => (mix(PANEL, accent, 0.55), TEXT),
        (false, true) => (RAISED, TEXT),
        (false, false) => (with_alpha(PANEL, 0.92), DIM),
    };
    fill(r, back);
    edge(r, 1.0, if on { accent } else { EDGE });
    text_centred(&fonts.numbers_bold, label, r, 16.0 * s, text);
}

/// The stat line under an explorer's name, as in "4 ACTION DICE · MOVE 3 · MEDIUM".
fn stat_line(c: &Character) -> String {
    let size = format!("{:?}", c.size).to_uppercase();
    format!(
        "{} ACTION DICE · MOVE {} · {size}",
        c.action_dice,
        c.loadout.max_move_distance()
    )
}

pub fn draw_menu(
    menu: &Menu,
    layout: &MenuLayout,
    hover: Option<MenuHit>,
    art: &Art,
    fonts: &Fonts,
) {
    let s = layout.scale;
    let screen = vec2(screen_width(), screen_height());
    shade_left(screen, layout.alone.right() + 260.0 * s);
    let teaser = menu.teaser();
    let Rgb(r, g, b) = teaser.color;
    let accent = Color::from_rgba(r, g, b, 255);
    let t = layout.title;
    draw_text_in(&fonts.display, "HEX CRAWLER", t.x, t.y, 66.0 * s, TEXT);
    fill(Rect::new(t.x, t.y + 18.0 * s, 120.0 * s, 3.0 * s), accent);
    let lit = |hit: MenuHit| hover == Some(hit);
    for (rect, hit, label) in [
        (layout.alone, MenuHit::Alone, "PLAY SOLO"),
        (layout.host, MenuHit::Host, "HOST A TABLE"),
        (layout.join, MenuHit::Join, "JOIN A TABLE"),
    ] {
        menu_item(rect, label, lit(hit), accent, fonts, s);
    }
    let p = layout.party_label;
    draw_text_in(&fonts.numbers_bold, "PARTY", p.x, p.y, 13.0 * s, DIM);
    for (rect, mode, label) in [
        (layout.random_party, PartyMode::Random, "RANDOM"),
        (layout.choose_party, PartyMode::Choose, "CHOOSE"),
    ] {
        let on = menu.party_mode() == mode;
        segment(rect, label, on, lit(MenuHit::Party(mode)), accent, fonts, s);
    }
    let focus = menu.focus();
    field(
        layout.name_box,
        layout.name_label,
        "YOUR NAME",
        menu.name(),
        focus == Field::Name,
        accent,
        fonts,
        s,
    );
    field(
        layout.address_box,
        layout.address_label,
        "HOST ADDRESS, TO JOIN",
        menu.address(),
        focus == Field::Address,
        accent,
        fonts,
        s,
    );
    if let Some(notice) = menu.notice() {
        let n = layout.notice;
        draw_text_in(&fonts.body_semibold, notice, n.x, n.y, 18.0 * s, AMBER);
    }
    let help = "Tab switches fields · Ctrl+V pastes · the game uses TCP port 47474";
    let h = layout.help;
    draw_text_in(&fonts.body, help, h.x, h.y, 15.0 * s, DIM);

    let pic = layout.teaser;
    if let Some(t) = art.portraits.get(teaser.label) {
        let params = DrawTextureParams {
            dest_size: Some(pic.size()),
            ..Default::default()
        };
        draw_texture_ex(t, pic.x, pic.y, WHITE, params);
    }
    edge(pic, 1.0, accent);
    fill(Rect::new(pic.x, pic.bottom(), pic.w, 4.0 * s), accent);
    let name = teaser.name.to_uppercase();
    draw_text_in(
        &fonts.numbers_bold,
        &name,
        pic.x,
        pic.bottom() + 38.0 * s,
        30.0 * s,
        TEXT,
    );
    let stats = stat_line(teaser);
    draw_text_in(
        &fonts.numbers,
        &stats,
        pic.x,
        pic.bottom() + 60.0 * s,
        16.0 * s,
        SOFT,
    );
}

/// The character select screen: portrait tiles numbered in pick order, the party's seats, the
/// shown explorer's sheet, and the buttons. `hover` is what the mouse is over.
pub fn draw_select(
    pick: &PartyPick,
    notice: Option<&str>,
    layout: &SelectLayout,
    hover: Option<SelectHit>,
    art: &Art,
    fonts: &Fonts,
) {
    let s = layout.scale;
    fill(
        Rect::new(0.0, 0.0, screen_width(), screen_height()),
        with_alpha(BG, 0.7),
    );
    let roster = ROSTER.characters();
    let t = layout.title;
    draw_text_in(
        &fonts.numbers_bold,
        "CHOOSE YOUR PARTY",
        t.x,
        t.y,
        34.0 * s,
        TEXT,
    );
    let hint = format!("Click an explorer to add them, again to drop them. Pick {PARTY_SIZE}.");
    let h = layout.hint;
    draw_text_in(&fonts.body, &hint, h.x, h.y, 16.0 * s, SOFT);
    let picked = pick.picked();
    let hovered = match hover {
        Some(SelectHit::Explorer(i)) => roster.get(i),
        _ => None,
    };
    let shown = pick.detail(hovered);
    for (i, (c, &tile)) in roster.iter().zip(&layout.tiles).enumerate() {
        let accent = character_color(c);
        let seat = picked.iter().position(|p| *p == c);
        let lit = hover == Some(SelectHit::Explorer(i));
        fill(tile, PANEL);
        let pic = Rect::new(tile.x, tile.y, tile.w, tile.w);
        if let Some(t) = art.portraits.get(c.label) {
            let alpha = if lit || seat.is_some() { 1.0 } else { 0.72 };
            let params = DrawTextureParams {
                dest_size: Some(pic.size()),
                ..Default::default()
            };
            draw_texture_ex(t, pic.x, pic.y, Color::new(1.0, 1.0, 1.0, alpha), params);
        }
        let foot = Rect::new(tile.x, pic.bottom(), tile.w, tile.h - tile.w);
        fill(
            foot,
            if seat.is_some() {
                mix(PANEL, accent, 0.3)
            } else {
                PANEL
            },
        );
        let name = c
            .name
            .split_whitespace()
            .next()
            .unwrap_or(c.name)
            .to_uppercase();
        let color = if lit || seat.is_some() { TEXT } else { SOFT };
        text_centred(&fonts.numbers_bold, &name, foot, 17.0 * s, color);
        let rim = match (seat, lit, c == shown) {
            (Some(_), _, _) => accent,
            (None, true, _) | (None, _, true) => SOFT,
            _ => EDGE,
        };
        let thick = if seat.is_some() { 2.0 * s } else { 1.0 };
        edge(tile, thick, rim);
        if let Some(seat) = seat {
            let badge = Rect::new(tile.x + 6.0 * s, tile.y + 6.0 * s, 26.0 * s, 26.0 * s);
            fill(badge, accent);
            text_centred(
                &fonts.numbers_bold,
                &(seat + 1).to_string(),
                badge,
                18.0 * s,
                BG,
            );
        }
    }
    let p = layout.party_label;
    let count = format!("PARTY {}/{PARTY_SIZE}", picked.len());
    draw_text_in(&fonts.numbers_bold, &count, p.x, p.y, 14.0 * s, DIM);
    for (i, &seat) in layout.seats.iter().enumerate() {
        fill(seat, PANEL);
        match picked.get(i) {
            Some(c) => {
                let accent = character_color(c);
                edge(seat, 1.0, accent);
                let thumb = Rect::new(
                    seat.x + 6.0 * s,
                    seat.y + 6.0 * s,
                    seat.h - 12.0 * s,
                    seat.h - 12.0 * s,
                );
                if let Some(t) = art.portraits.get(c.label) {
                    let params = DrawTextureParams {
                        dest_size: Some(thumb.size()),
                        ..Default::default()
                    };
                    draw_texture_ex(t, thumb.x, thumb.y, WHITE, params);
                }
                let x = thumb.right() + 10.0 * s;
                let name = c
                    .name
                    .split_whitespace()
                    .next()
                    .unwrap_or(c.name)
                    .to_uppercase();
                draw_text_in(
                    &fonts.numbers,
                    &format!("{}", i + 1),
                    x,
                    seat.y + 24.0 * s,
                    14.0 * s,
                    accent,
                );
                draw_text_in(
                    &fonts.numbers_bold,
                    &name,
                    x,
                    seat.y + 46.0 * s,
                    17.0 * s,
                    TEXT,
                );
            }
            None => {
                edge(seat, 1.0, EDGE);
                let label = format!("SEAT {}", i + 1);
                text_centred(&fonts.numbers_bold, &label, seat, 15.0 * s, DIM);
            }
        }
    }
    let lit = |hit: SelectHit| hover == Some(hit);
    button(
        layout.back,
        "BACK",
        Look::Plain,
        lit(SelectHit::Back),
        fonts,
        s,
    );
    button(
        layout.clear,
        "CLEAR",
        Look::Plain,
        lit(SelectHit::Clear),
        fonts,
        s,
    );
    let fill_look = if picked.len() < PARTY_SIZE {
        Look::Plain
    } else {
        Look::Off
    };
    button(
        layout.random_fill,
        "RANDOM FILL",
        fill_look,
        lit(SelectHit::RandomFill),
        fonts,
        s,
    );
    let begin = if pick.party().is_some() {
        Look::Accent
    } else {
        Look::Off
    };
    button(
        layout.begin,
        "BEGIN",
        begin,
        lit(SelectHit::Begin),
        fonts,
        s,
    );
    if let Some(notice) = notice {
        let n = layout.notice;
        draw_text_in(&fonts.body_semibold, notice, n.x, n.y, 18.0 * s, AMBER);
    }

    let d = layout.detail;
    let accent = character_color(shown);
    panel(d);
    let head = Rect::new(d.x, d.y, d.w, layout.portrait.bottom() + 16.0 * s - d.y);
    fill(head, mix(PANEL, accent, 0.22));
    fill(
        Rect::new(head.x, head.bottom() - 3.0 * s, head.w, 3.0 * s),
        accent,
    );
    let pic = layout.portrait;
    if let Some(t) = art.portraits.get(shown.label) {
        let params = DrawTextureParams {
            dest_size: Some(pic.size()),
            ..Default::default()
        };
        draw_texture_ex(t, pic.x, pic.y, WHITE, params);
    }
    edge(pic, 1.0, accent);
    let x = pic.right() + 16.0 * s;
    let name = shown.name.to_uppercase();
    draw_text_in(
        &fonts.numbers_bold,
        &name,
        x,
        pic.y + 38.0 * s,
        30.0 * s,
        TEXT,
    );
    draw_text_in(
        &fonts.numbers,
        &stat_line(shown),
        x,
        pic.y + 64.0 * s,
        16.0 * s,
        SOFT,
    );
    let status = match picked.iter().position(|p| *p == shown) {
        Some(seat) => (format!("IN SEAT {}", seat + 1), accent),
        None if picked.len() < PARTY_SIZE => ("CLICK TO ADD".to_string(), DIM),
        None => ("PARTY FULL".to_string(), DIM),
    };
    draw_text_in(
        &fonts.numbers_bold,
        &status.0,
        x,
        pic.y + 96.0 * s,
        15.0 * s,
        status.1,
    );
    let facts = shown.loadout.facts();
    let states = vec![AbilityState::NoDieSelected; facts.len()];
    let sheet = AbilitySheet {
        facts: &facts,
        states: &states,
        aimed: None,
        selected: None,
    };
    sheet.draw(&ability_rows(layout.abilities, &facts, s), fonts, s);
}

fn character_color(c: &Character) -> Color {
    let Rgb(r, g, b) = c.color;
    Color::from_rgba(r, g, b, 255)
}

pub fn draw_lobby(lobby: &Lobby, layout: &LobbyLayout, start_lit: bool, fonts: &Fonts) {
    let s = layout.scale;
    let Some(host) = lobby.players.first() else {
        return;
    };
    shade_left(
        vec2(screen_width(), screen_height()),
        layout.address_box.right() + 260.0 * s,
    );
    let t = layout.title;
    let title = format!("{}'S TABLE", host.name.to_uppercase());
    draw_text_in(&fonts.numbers_bold, &title, t.x, t.y, 44.0 * s, TEXT);
    let (label, text) = match lobby.address {
        Some(address) => (
            "FRIENDS JOIN AT",
            format!("{address}  or your Tailscale IP"),
        ),
        None => ("YOU JOINED", format!("{}'s table", host.name)),
    };
    field(
        layout.address_box,
        layout.address_label,
        label,
        &text,
        false,
        TEAL,
        fonts,
        s,
    );
    let p = layout.players_label;
    let count = format!("PLAYERS {}", lobby.players.len());
    draw_text_in(&fonts.numbers_bold, &count, p.x, p.y, 13.0 * s, DIM);
    for (i, (player, &row)) in lobby.players.iter().zip(&layout.rows).enumerate() {
        fill(row, with_alpha(PANEL, 0.92));
        edge(row, 1.0, EDGE);
        let dot = if player.connected { TEAL } else { DIM };
        draw_circle(row.x + 18.0 * s, row.center().y, 5.0 * s, dot);
        let number = format!("{}", i + 1);
        draw_text_in(
            &fonts.numbers,
            &number,
            row.x + 32.0 * s,
            mid_baseline(row, 15.0 * s),
            15.0 * s,
            DIM,
        );
        let color = if player.connected { TEXT } else { DIM };
        let base = mid_baseline(row, 18.0 * s);
        draw_text_in(
            &fonts.body_semibold,
            &player.name,
            row.x + 52.0 * s,
            base,
            18.0 * s,
            color,
        );
        let tags = [
            (i == 0, "HOST"),
            (player.name == lobby.me, "YOU"),
            (!player.connected, "AWAY"),
        ];
        let mut right = row.right() - 8.0 * s;
        for (_, tag) in tags.iter().rev().filter(|(on, _)| *on) {
            let w = text_width_in(&fonts.numbers_bold, tag, 12.0 * s) + 12.0 * s;
            let r = Rect::new(right - w, row.y + 8.0 * s, w, row.h - 16.0 * s);
            edge(r, 1.0, if *tag == "YOU" { TEAL } else { EDGE });
            text_centred(&fonts.numbers_bold, tag, r, 12.0 * s, SOFT);
            right = r.x - 6.0 * s;
        }
    }
    let h = layout.hint;
    let hint = "Explorers are dealt in this order. Esc leaves the table.";
    draw_text_in(&fonts.body, hint, h.x, h.y, 16.0 * s, SOFT);
    match lobby.control {
        Control::You => button(layout.start, "START", Look::Accent, start_lit, fonts, s),
        _ => {
            let line = format!("WAITING FOR {}", host.name.to_uppercase());
            button(layout.start, &line, Look::Off, false, fonts, s);
        }
    }
}
