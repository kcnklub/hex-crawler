//! Immediate-mode drawing. No decisions live here: positions come from `view`, rects from `hud`,
//! rules from `encounter`. Up to four passes per frame: 3D world, projected nameplates, the
//! close-up of a strike while one plays, 2D HUD.

use std::borrow::Cow;
use std::collections::HashSet;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::ability::{
    AttackFacts, Cost, Effect, EffectFacts, Facts, HealReach, Target, VolleyFacts,
};
use crate::assets::{self, ENEMIES, EXPLORERS};
use crate::attack::{Dice, Outcome};
use crate::effects::{Blow, EffectLight};
use crate::encounter::{
    AbilityUse, DieRef, Encounter, Kind, LineKind, MAX_DESTINY_PER_TURN, Phase, Pip, Throw, Turn,
    Unit, UnitId, Wounds, stats,
};
use crate::enemy::{CARDS, Card};
use crate::enemy_sheet::Sheet;
use crate::floor::FLOOR_TOP;
use crate::gear::{FreeAction, Gear, WARES};
use crate::hud::{
    AbilityState, Aim, Banner, CardPick, EndInput, EndView, FACE_W, GearState, HandCards, HudHit,
    HudLayout, LogFeed, LogScroll, StatsLayout, StatsPage, TakeOverBanner, TextSpot,
    ability_states, deal_cards, gear_cost, gear_state, visible_log_rows, wrap,
};
use crate::loading::all;
use crate::menu::{
    Field, JoinRow, LobbyLayout, Menu, MenuHit, MenuLayout, PartyMode, PartyPick, SelectHit,
    SelectLayout,
};
use crate::phone_hud::{STATS_COUNTS, STATS_FACES};
use crate::precipice::{RecoveryRoll, Visitor};
use crate::precipice_layout::{PrecipiceHit, PrecipiceLayout, Sizes, WareTile};
use crate::rng::mixed;
use crate::roster::{Character, MAX_ACTION_DICE, PARTY_SIZE, ROSTER, Rgb};
use crate::round_banner;
use crate::session::{AtPrecipice, Lobby, Play};
use crate::sky::Sky;
use crate::stats::{Ending, Finished, KindTally, Tally};
use crate::strike_playback::{CloseUp, Frame, Showing, faces};
use crate::table::{Control, Deal, Presence, Step};
use crate::view::{
    Canvas, CloseLook, Framing, HEX_R, OrbitCamera, Pick, Placement, View, card_height, facing,
    placements, screen_right, world_of,
};

/// Unit art by label. Drawn from the game's own art, or from the PNGs in `HEX_CRAWLER_ART_DIR`
/// when it is set. A missing or unreadable file leaves no entry, and drawing falls back to a
/// card in the roster colour.
#[derive(Default)]
pub struct Art {
    portraits: std::collections::HashMap<&'static str, Texture2D>,
    figures: std::collections::HashMap<&'static str, Texture2D>,
    /// How tall each figure stands on its card, as a part of the card's height.
    figure_heights: std::collections::HashMap<&'static str, f32>,
}

impl Art {
    pub async fn load() -> Art {
        let dir = std::env::var("HEX_CRAWLER_ART_DIR").ok();
        let files = EXPLORERS.iter().chain(&ENEMIES).flat_map(|e| {
            [
                (e.label, "portrait", e.portrait),
                (e.label, "figure", e.figure),
            ]
        });
        let pngs = all(files.map(|(label, suffix, embedded)| {
            let path = (dir.as_ref()).map(|dir| format!("{dir}/{label}_{suffix}.png"));
            async move {
                let png = match path {
                    None => embedded.load().await.map_err(|err| err.to_string()),
                    Some(path) => std::fs::read(&path)
                        .map(Cow::from)
                        .map_err(|err| format!("{path}: {err}")),
                };
                (label, suffix, png)
            }
        }))
        .await;
        let mut art = Art::default();
        for (label, suffix, png) in pngs {
            let image = png.and_then(|png| {
                Image::from_file_with_format(&png, Some(ImageFormat::Png))
                    .map_err(|err| err.to_string())
            });
            match image {
                Ok(image) => {
                    let t = Texture2D::from_image(&image);
                    t.set_filter(FilterMode::Linear);
                    if suffix == "figure" {
                        art.figure_heights.insert(label, figure_height(&image));
                        art.figures.insert(label, t);
                    } else {
                        art.portraits.insert(label, t);
                    }
                }
                Err(err) => {
                    eprintln!("no {label} {suffix} art ({err}), using the roster colour");
                }
            }
        }
        art
    }
}

/// How much of `image`, up from its bottom edge, the figure on it takes.
fn figure_height(image: &Image) -> f32 {
    let pixels = image.get_image_data();
    let first = pixels.iter().position(|p| p[3] > 128).unwrap_or(0);
    1.0 - (first / image.width().max(1)) as f32 / image.height().max(1) as f32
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

/// What the 3D pass draws around the board, loaded once.
pub struct Scenery {
    sky: Sky,
    effects: EffectLight,
}

impl Scenery {
    pub fn load() -> Scenery {
        Scenery {
            sky: Sky::load(),
            effects: EffectLight::load(),
        }
    }
}

/// Pass 1, under `set_camera(view)`, after `BoardModel::draw` has drawn everything solid. Draws
/// the sky where the board leaves gaps, so no pixel pays for both. See-through things (hints,
/// shadows, rings) come last, because everything else writes the depth buffer and a see-through
/// mark drawn early would hide what is behind it. Units in `hidden` are left out, for
/// `draw_close_up` to draw.
pub fn draw_world(
    encounter: &Encounter,
    scenery: &Scenery,
    uses: &[AbilityUse],
    hover: Option<Pick>,
    hidden: &[UnitId],
    art: &Art,
    view: &View,
) {
    let eye = view.eye;
    let hex = DrawCylinderParams {
        sides: 6,
        ..Default::default()
    };
    scenery.sky.draw(view);

    // Translucent pass. One mark per target, in the colour of the ability a plain click uses.
    let hand = encounter.active_hand();
    let mut marked = HashSet::new();
    let marks: Vec<(Target, Color)> = uses
        .iter()
        .filter(|u| marked.insert(u.target))
        .map(|u| (u.target, hint_color(hand[u.ability].ability.effect)))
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
    let mut placed = placements(encounter);
    placed.retain(|p| !hidden.contains(&p.id));
    let active = encounter.active_unit();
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
        let kind = encounter.unit(p.id).unwrap().kind;
        draw_card(p, kind, art, eye, &CardLook::default());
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

/// How a card differs from one just standing there.
struct CardLook {
    /// Multiplies the card's colours; its alpha makes the whole card see-through.
    tint: Color,
    /// How far its top edge is pushed over.
    lean: Vec3,
    /// How far it has come apart, from 0 whole to 1 gone.
    broken: f32,
    /// Which way its pieces fly.
    blown: Vec3,
}

impl Default for CardLook {
    fn default() -> CardLook {
        CardLook {
            tint: WHITE,
            lean: Vec3::ZERO,
            broken: 0.0,
            blown: Vec3::ZERO,
        }
    }
}

fn draw_card(p: &Placement, kind: Kind, art: &Art, eye: Vec3, look: &CardLook) {
    let figure = art.figures.get(stats(kind).label);
    let tinted = |c: Color| {
        let t = look.tint;
        Color::new(c.r * t.r, c.g * t.g, c.b * t.b, c.a * t.a)
    };
    let color = tinted(kind_color(kind));
    let base = p.base + vec3(0.0, HINT_Y + 0.01, 0.0);
    flat_ring(
        p.base,
        0.7 * p.radius,
        0.9 * p.radius,
        24,
        HINT_Y + 0.008,
        faded(color, 1.0 - look.broken),
    );
    let f = facing(base, eye);
    let height = card_height(p.radius);
    let half_width = match figure {
        Some(t) => 0.5 * height * t.width() / t.height(),
        None => p.radius,
    };
    let right = screen_right(f) * half_width;
    let up = vec3(0.0, height, 0.0) + look.lean;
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
    if look.broken > 0.0 {
        let paint = figure.map_or(color, |_| look.tint);
        draw_broken_card(corners, paint, figure, look);
        return;
    }
    match figure {
        Some(t) => quad(corners, uvs, look.tint, Some(t.clone())),
        None => {
            let dark = Color::new(color.r * 0.4, color.g * 0.4, color.b * 0.4, color.a);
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

/// A card coming apart: cut into small squares that crumble from the struck side across, each
/// flying off the way of the blow as it fades.
fn draw_broken_card(corners: [Vec3; 4], paint: Color, figure: Option<&Texture2D>, look: &CardLook) {
    const PIECES: u64 = 14;
    let [top_left, top_right, _, bottom_left] = corners;
    let (across, down) = (top_right - top_left, bottom_left - top_left);
    let height = down.length();
    let from_right = across.dot(look.blown) < 0.0;
    let step = 1.0 / PIECES as f32;
    for n in 0..PIECES * PIECES {
        let (column, row) = (n % PIECES, n / PIECES);
        let (u, v) = (column as f32 * step, row as f32 * step);
        let random = |k: u64| (mixed(n * 7 + k + 1) % 1000) as f32 / 1000.0;
        let far_side = if from_right { 1.0 - u } else { u };
        let starts = 0.5 * far_side + 0.2 * random(0);
        let gone = ((look.broken - starts) / 0.3).clamp(0.0, 1.0);
        if gone >= 1.0 {
            continue;
        }
        let flown = look.blown * height * (0.15 + 0.45 * random(1)) * gone
            + vec3(0.0, height * (0.35 * random(2) - 0.05) * gone, 0.0);
        let shrunk = 1.0 - 0.6 * gone;
        let middle = top_left + across * (u + step / 2.0) + down * (v + step / 2.0) + flown;
        let turn = Vec2::from_angle(gone * (random(3) - 0.5) * 5.0) * shrunk * step / 2.0;
        let corner = |x: f32, y: f32| {
            let at = turn.rotate(vec2(x, y));
            middle + across * at.x + down * at.y
        };
        quad(
            [
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ],
            [
                vec2(u, v),
                vec2(u + step, v),
                vec2(u + step, v + step),
                vec2(u, v + step),
            ],
            faded(paint, 1.0 - gone),
            figure.cloned(),
        );
    }
}

const FELT_DARK: Color = Color::new(0.051, 0.059, 0.086, 1.0);
const FELT: Color = Color::new(0.082, 0.102, 0.149, 1.0);
const FELT_LIGHT: Color = Color::new(0.13, 0.155, 0.22, 1.0);
const EDGE: Color = Color::new(0.25, 0.28, 0.36, 1.0);
const PARCHMENT: Color = Color::new(0.914, 0.875, 0.776, 1.0);
const INK: Color = Color::new(0.165, 0.133, 0.094, 1.0);
const BRASS: Color = Color::new(0.55, 0.46, 0.31, 1.0);
const GOLD: Color = Color::new(0.949, 0.741, 0.298, 1.0);
const CRIMSON: Color = Color::new(0.690, 0.188, 0.165, 1.0);
/// Body text on felt: parchment, quieter.
const MUTED: Color = Color::new(0.66, 0.66, 0.68, 1.0);

const fn faded(c: Color, alpha: f32) -> Color {
    Color::new(c.r, c.g, c.b, c.a * alpha)
}

fn mix(a: Color, b: Color, t: f32) -> Color {
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

fn grown(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2.0 * by, r.h + 2.0 * by)
}

fn moved(r: Rect, dx: f32, dy: f32) -> Rect {
    Rect::new(r.x + dx, r.y + dy, r.w, r.h)
}

/// The outline of a rounded rectangle, clockwise from the left end of the top left corner.
fn rounded(r: Rect, radius: f32) -> Vec<Vec2> {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let corners = [
        (vec2(r.x + rad, r.y + rad), PI),
        (vec2(r.right() - rad, r.y + rad), 1.5 * PI),
        (vec2(r.right() - rad, r.bottom() - rad), 0.0),
        (vec2(r.x + rad, r.bottom() - rad), 0.5 * PI),
    ];
    corners
        .iter()
        .flat_map(|&(c, start)| {
            (0..=6).map(move |k| {
                let a = start + k as f32 / 6.0 * FRAC_PI_2;
                c + vec2(a.cos(), a.sin()) * rad
            })
        })
        .collect()
}

/// Fills a convex outline in one mesh, so a see-through colour has no darker overlaps.
fn fill_poly(points: &[Vec2], color: Color) {
    let centre = points.iter().copied().sum::<Vec2>() / points.len() as f32;
    let vertex = |p: Vec2| Vertex::new(p.x, p.y, 0.0, 0.0, 0.0, color);
    let vertices = std::iter::once(vertex(centre))
        .chain(points.iter().map(|&p| vertex(p)))
        .collect();
    let n = points.len() as u16;
    let indices = (0..n).flat_map(|i| [0, 1 + i, 1 + (i + 1) % n]).collect();
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

fn stroke_poly(points: &[Vec2], thick: f32, color: Color) {
    for (i, a) in points.iter().enumerate() {
        let b = points[(i + 1) % points.len()];
        draw_line(a.x, a.y, b.x, b.y, thick, color);
    }
}

fn fill_round(r: Rect, radius: f32, color: Color) {
    fill_poly(&rounded(r, radius), color);
}

fn stroke_round(r: Rect, radius: f32, thick: f32, color: Color) {
    let inset = grown(r, -thick / 2.0);
    stroke_poly(&rounded(inset, radius - thick / 2.0), thick, color);
}

/// A soft halo around `r`: a few widening see-through layers.
fn glow(r: Rect, radius: f32, color: Color, spread: f32) {
    for k in (1..=4).rev() {
        let by = spread * k as f32 / 4.0;
        fill_round(grown(r, by), radius + by, faded(color, 0.13));
    }
}

/// A drop shadow under a raised piece.
fn shadow(r: Rect, radius: f32, s: f32) {
    fill_round(
        moved(r, 0.0, 4.0 * s),
        radius,
        Color::new(0.0, 0.0, 0.0, 0.45),
    );
}

fn text_centered(font: &Font, text: &str, cx: f32, y: f32, size: f32, color: Color) {
    let w = text_width_in(font, text, size);
    draw_text_in(font, text, cx - w / 2.0, y, size, color);
}

fn text_right(font: &Font, text: &str, right: f32, y: f32, size: f32, color: Color) {
    let w = text_width_in(font, text, size);
    draw_text_in(font, text, right - w, y, size, color);
}

/// Text over the board, with a dark offset copy under it so it reads on any floor.
fn text_shadowed(font: &Font, text: &str, x: f32, y: f32, size: f32, color: Color) {
    let s = (size / 16.0).max(1.0);
    let dark = Color::new(0.0, 0.0, 0.0, 0.8 * color.a);
    draw_text_in(font, text, x + s, y + s, size, dark);
    draw_text_in(font, text, x, y, size, color);
}

/// `size`, or smaller so `text` fits in `max_width`.
fn fitted(font: &Font, text: &str, max_width: f32, size: f32) -> f32 {
    let w = text_width_in(font, text, size);
    if w <= max_width {
        size
    } else {
        size * max_width / w
    }
}

/// `text` wrapped to `width` in at most `max_rows` rows, shrinking the size until it fits.
/// Returns the rows and the size used.
fn fit_rows(font: &Font, text: &str, width: f32, size: f32, max_rows: usize) -> (Vec<String>, f32) {
    let mut size = size;
    loop {
        let rows: Vec<String> = wrap(text, width, |t| text_width_in(font, t, size))
            .into_iter()
            .map(|r| r.trim().to_string())
            .collect();
        let fits =
            rows.len() <= max_rows && rows.iter().all(|r| text_width_in(font, r, size) <= width);
        if fits || size <= 8.0 {
            return (rows, size);
        }
        size -= 0.5;
    }
}

/// The first words of `text` that fit in `width`, with "..." when some are left out.
fn clipped(font: &Font, text: &str, width: f32, size: f32) -> String {
    if text_width_in(font, text, size) <= width {
        return text.to_string();
    }
    let mut kept = String::new();
    for word in text.split_whitespace() {
        let longer = if kept.is_empty() {
            word.to_string()
        } else {
            format!("{kept} {word}")
        };
        if text_width_in(font, &format!("{longer}..."), size) > width {
            break;
        }
        kept = longer;
    }
    format!("{kept}...")
}

/// A key cap: the key's name on a small dark tile. Returns its width.
fn key_cap(key: &str, x: f32, baseline: f32, fonts: &Fonts, s: f32) -> f32 {
    let size = 12.0 * s;
    let w = text_width_in(&fonts.body_bold, key, size) + 10.0 * s;
    let cap = Rect::new(x, baseline - 13.0 * s, w.max(18.0 * s), 18.0 * s);
    fill_round(
        moved(cap, 0.0, 1.5 * s),
        3.0 * s,
        Color::new(0.0, 0.0, 0.0, 0.6),
    );
    fill_round(cap, 3.0 * s, FELT_LIGHT);
    stroke_round(cap, 3.0 * s, 1.0 * s, EDGE);
    text_centered(
        &fonts.body_bold,
        key,
        cap.center().x,
        baseline,
        size,
        PARCHMENT,
    );
    cap.w
}

/// A portrait cut to a disc: a fan mesh whose texture coordinates follow the circle.
fn portrait_disc(centre: Vec2, r: f32, texture: &Texture2D) {
    const SIDES: u16 = 48;
    let vertex = |a: Option<f32>| {
        let (dir, uv) = match a {
            Some(a) => (
                vec2(a.cos(), a.sin()),
                vec2(0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin()),
            ),
            None => (Vec2::ZERO, vec2(0.5, 0.5)),
        };
        let p = centre + dir * r;
        Vertex::new(p.x, p.y, 0.0, uv.x, uv.y, WHITE)
    };
    let vertices = std::iter::once(vertex(None))
        .chain((0..SIDES).map(|k| vertex(Some(k as f32 * TAU / SIDES as f32))))
        .collect();
    let indices = (0..SIDES)
        .flat_map(|i| [0, 1 + i, 1 + (i + 1) % SIDES])
        .collect();
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: Some(texture.clone()),
    });
}

fn draw_portrait(rect: Rect, kind: Kind, art: &Art, alpha: f32) {
    match art.portraits.get(stats(kind).label) {
        Some(t) => draw_texture_ex(
            t,
            rect.x,
            rect.y,
            Color::new(1.0, 1.0, 1.0, alpha),
            DrawTextureParams {
                dest_size: Some(rect.size()),
                ..Default::default()
            },
        ),
        None => draw_rectangle(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            faded(kind_color(kind), alpha),
        ),
    }
}

/// Pass 2, after `set_default_camera()`: nameplates pinned above each card by projection,
/// far to near so closer units paint over farther ones. The unit `hidden` is left out, for
/// `draw_close_up` to draw.
pub fn draw_nameplates(
    play: &Play,
    view: &View,
    hud: &HudLayout,
    hidden: Option<UnitId>,
    fonts: &Fonts,
) {
    let encounter = &play.deal.encounter;
    let mut plates: Vec<_> = placements(encounter)
        .into_iter()
        .filter(|p| hidden != Some(p.id))
        .filter_map(|p| {
            let top = view.project(p.plate_anchor())?;
            Some((
                view.eye.distance(p.base),
                top,
                p.slot,
                encounter.unit(p.id)?,
            ))
        })
        .collect();
    plates.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, top, slot, u) in plates {
        draw_nameplate(play, u, top, (slot % 2) as f32, 1.0, hud, fonts);
    }
}

/// One unit's nameplate with its bottom just above `top`, or `raised` plates higher.
fn draw_nameplate(
    play: &Play,
    u: &Unit,
    top: Vec2,
    raised: f32,
    alpha: f32,
    hud: &HudLayout,
    fonts: &Fonts,
) {
    let s = hud.plate_scale;
    let font = &fonts.body_semibold;
    let shared = play.table.players().len() > 1;
    let label = match play.deal.seats.get(&u.id) {
        Some(owner) if shared => format!("{} ({owner})", short_label(u.kind, u.id)),
        _ => short_label(u.kind, u.id),
    };
    let size = 15.0 * s;
    let text_w = text_width_in(font, &label, size);
    let pips = u.pips();
    let pip_w = 7.0 * s;
    let w = text_w.max(pips.len() as f32 * pip_w) + 10.0 * s;
    let h = NAMEPLATE_H * s;
    let stagger = raised * (h + 2.0 * s);
    let plate = Rect::new(top.x - w / 2.0, top.y - h - 4.0 * s - stagger, w, h);
    fill_round(plate, 4.0 * s, faded(FELT_DARK, 0.82 * alpha));
    let edge = faded(kind_color(u.kind), 0.7 * alpha);
    stroke_round(plate, 4.0 * s, 1.0 * s, edge);
    let baseline = plate.y + 14.0 * s;
    draw_text_in(
        font,
        &label,
        top.x - text_w / 2.0,
        baseline,
        size,
        faded(PARCHMENT, alpha),
    );
    let start = top.x - pips.len() as f32 * pip_w / 2.0;
    for (i, &pip) in pips.iter().enumerate() {
        let x = start + i as f32 * pip_w;
        draw_rectangle(
            x,
            plate.bottom() - 8.0 * s,
            pip_w - 2.0 * s,
            4.0 * s,
            pip_color(pip, alpha),
        );
    }
}

/// The tallest a figure's body is taken to be, as a part of its card's height.
const MAX_BODY_HEIGHT: f32 = 0.68;

/// How dark the rest of the board gets behind a close-up.
const CLOSE_UP_DIM: f32 = 0.6;

/// Pass 3, while a strike's close-up plays: darkens the board and draws the attacker, the
/// victim and the effect of the blow over it, where nothing on the board hides them.
#[allow(clippy::too_many_arguments)]
pub fn draw_close_up(
    play: &Play,
    close_up: &CloseUp,
    look: &CloseLook,
    view: &View,
    scenery: &Scenery,
    hud: &HudLayout,
    art: &Art,
    fonts: &Fonts,
) {
    let push = close_up.push;
    let Vec2 { x: w, y: h } = hud.screen;
    let dim = Color::new(0.0, 0.0, 0.0, CLOSE_UP_DIM * push);
    draw_rectangle(0.0, 0.0, w, h, dim);

    let strike = close_up.strike;
    let CloseLook {
        victim, attacker, ..
    } = look;
    let along = (victim.base - attacker.base).normalize_or_zero();
    let tall = card_height(victim.radius);
    let moved_victim = |offset: f32| Placement {
        base: victim.base + along * offset * tall,
        ..*victim
    };
    // The top goes further than the feet, so a struck unit bends with the blow.
    let lean = |offset: f32| along * offset * 0.55 * tall;
    let draw_victim = || {
        let kind = strike.before.victim.kind;
        for image in &close_up.afterimages {
            let look = CardLook {
                tint: Color::new(0.6, 0.85, 1.0, image.opacity * push),
                lean: lean(image.offset),
                ..Default::default()
            };
            draw_card(&moved_victim(image.offset), kind, art, view.eye, &look);
        }
        let pale = 1.0 - 0.75 * close_up.victim_redness;
        let look = CardLook {
            tint: Color::new(1.0, pale, pale, push),
            lean: lean(close_up.victim_offset),
            broken: 1.0 - close_up.victim_opacity,
            blown: along,
        };
        let at = moved_victim(close_up.victim_offset);
        draw_card(&at, kind, art, view.eye, &look);
    };
    let draw_attacker = || {
        let reach = close_up.attacker_offset * card_height(attacker.radius);
        let at = Placement {
            base: attacker.base + along * reach,
            ..*attacker
        };
        let look = CardLook {
            tint: Color::new(1.0, 1.0, 1.0, push),
            lean: along * reach * 0.3,
            ..Default::default()
        };
        draw_card(&at, strike.attacker.kind, art, view.eye, &look);
    };
    set_camera(&view.over_everything());
    if attacker.base.distance(view.eye) > victim.base.distance(view.eye) {
        draw_attacker();
        draw_victim();
    } else {
        draw_victim();
        draw_attacker();
    }
    set_default_camera();

    let label = stats(strike.before.victim.kind).label;
    let figure = art.figure_heights.get(label).copied().unwrap_or(1.0);
    // A raised weapon stands above the body, which is what a blow hits.
    let body = figure.min(MAX_BODY_HEIGHT) * tall;
    let middle = victim.base + vec3(0.0, body / 2.0, 0.0);
    // The nameplate comes down from the card's edge to the figure as the camera comes in.
    let head = tall * (1.0 + (figure - 1.0) * push);
    let struck = middle + along * close_up.effect_offset * tall;
    let now = middle + along * close_up.victim_offset * tall;
    let (Some(feet), Some(top), Some(chest), Some(at), Some(beyond), Some(on_unit)) = (
        view.project(victim.base),
        view.project(victim.base + vec3(0.0, head, 0.0)),
        view.project(middle),
        view.project(struck),
        view.project(struck + along * 0.1),
        view.project(now),
    ) else {
        return;
    };
    if let Some(progress) = close_up.effect {
        let height = (2.0 * (feet.y - chest.y)).max(1.0);
        let muzzle = attacker.base
            + along * 1.4 * attacker.radius
            + vec3(0.0, 0.3 * card_height(attacker.radius), 0.0);
        let blow = Blow {
            at,
            on_unit,
            height,
            muzzle: view.project(muzzle),
            along: (beyond - at).normalize_or(Vec2::X),
            progress,
            glow: close_up.animation.glow,
            size: close_up.animation.size,
            seed: close_up.seed,
        };
        scenery.effects.draw(close_up.animation, &blow);
    }

    let unit = play.deal.encounter.unit(strike.before.victim.id);
    if let Some(unit) = unit {
        let raised = (victim.slot % 2) as f32 * (1.0 - push);
        let alpha = close_up.victim_opacity;
        draw_nameplate(play, unit, top, raised, alpha, hud, fonts);
    }
    if let Some(word) = close_up.word {
        let s = hud.scale;
        let size = (0.17 * look.area.h).clamp(30.0 * s, 64.0 * s);
        let y = (top.y - (NAMEPLATE_H + 14.0) * hud.plate_scale).max(look.area.y + 0.8 * size);
        let text = close_up.animation.word;
        let color = faded(close_up.animation.word_color, word.opacity);
        let half_width = text_width_in(&fonts.display, text, size) * word.scale / 2.0;
        let edge = (half_width + 10.0 * s).min(w / 2.0);
        let x = top.x.clamp(edge, w - edge);
        draw_slammed_word(text, vec2(x, y), size, word.scale, color, fonts);
    }
}

/// A nameplate's height at scale 1.
const NAMEPLATE_H: f32 = 26.0;

/// `text` centred on `at` with its baseline there, `scale` times its `size`, with a dark edge so
/// it reads over any light.
fn draw_slammed_word(text: &str, at: Vec2, size: f32, scale: f32, color: Color, fonts: &Fonts) {
    let font = &fonts.display;
    let w = text_width_in(font, text, size) * scale;
    // Grows from the middle of its letters, which stand about 0.7 of the size tall.
    let from = vec2(at.x - w / 2.0, at.y + 0.35 * size * (scale - 1.0));
    let draw = |offset: Vec2, color: Color| {
        draw_text_ex(
            text,
            from.x + offset.x,
            from.y + offset.y,
            TextParams {
                font: Some(font),
                font_size: size.round().max(1.0) as u16,
                font_scale: scale,
                color,
                ..Default::default()
            },
        );
    };
    let edge = (0.05 * size).max(1.5) * scale;
    let dark = Color::new(0.02, 0.01, 0.02, 0.75 * color.a);
    for k in 0..12 {
        draw(Vec2::from_angle(k as f32 / 12.0 * TAU) * edge, dark);
    }
    draw(vec2(0.0, 1.6 * edge), dark);
    // Drawn twice, a little apart, to make the thin letters bolder.
    let bolder = vec2(0.012 * size * scale, 0.0);
    draw(-bolder, color);
    draw(bolder, color);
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

/// What the HUD needs besides the encounter: the log's scroll and feed, the clock in seconds,
/// the roll banner's frame when a strike is playing, the round banner's when a round has just
/// started, and over a finished encounter, what this window shows and what the mouse is over.
pub struct HudState<'a> {
    pub log: &'a mut LogScroll,
    /// How far down the enemy card open on a phone is scrolled, in pixels. Drawing keeps it on
    /// the card.
    pub card_scroll: &'a mut f32,
    pub feed: &'a LogFeed,
    pub now: f64,
    pub roll: Option<&'a Frame<'a>>,
    pub round: Option<round_banner::Frame>,
    pub end: EndView,
    pub end_hover: Option<EndInput>,
    /// The card-first pick, for the chosen card and the pay banner.
    pub pick: CardPick,
    /// The ability card under the cursor on your turn, which shows whether it can be played.
    pub hovered_card: Option<usize>,
    /// What the next tap does, where the layout has a line for it.
    pub prompt: Option<String>,
    /// The offer to take over an away player's explorers, and whether the cursor is on its
    /// button. `None` when this window can't.
    pub take_over: Option<(TakeOverBanner, bool)>,
}

/// The last pass: the 2D HUD, every position taken from `hud` and every pixel size scaled by it.
/// `enemy` is the enemy card to read, with its initiative card. The desktop draws it on top of
/// all. A phone draws it first, so the top bar and the hand cover what scrolls past them.
pub fn draw_hud(
    play: &Play,
    hud: &HudLayout,
    aim: Aim,
    art: &Art,
    fonts: &Fonts,
    enemy: Option<(&'static Card, Rect)>,
    state: HudState,
) {
    let encounter = &play.deal.encounter;
    let sheet = enemy.map(|(card, anchor)| (card.sheet(encounter.threat), anchor));
    let filling = sheet.as_ref().filter(|_| hud.is_phone());
    if let Some((sheet, _)) = filling {
        draw_enemy_card_filling(sheet, hud, fonts, state.card_scroll);
    }
    draw_top_strip(play, hud, art, fonts);
    if filling.is_none() {
        match hud.log {
            Some(drawer) => draw_log_drawer(encounter, drawer, hud, fonts, state.log),
            None => draw_feed(encounter, hud, fonts, state.feed, state.now),
        }
        if let Some(help) = hud.help {
            draw_help(help, fonts, hud.scale);
        }
        draw_log_tab(hud, fonts);
        if let (Some(room), Some(line)) = (hud.prompt, &state.prompt) {
            draw_prompt(room, line, hud, fonts);
        }
    }
    draw_hand(play, hud, aim, state.pick, state.hovered_card, art, fonts);
    draw_gear(encounter, hud, aim, state.pick, fonts);
    draw_pay_banner(encounter, hud, aim, state.pick, fonts);
    if let (Some((banner, lit)), Control::Away { player, .. }) = (state.take_over, play.control) {
        draw_take_over_banner(banner, player, lit, fonts);
    }
    if let Some(frame) = state.roll {
        draw_roll_banner(frame, hud, fonts);
    }
    if let (Some(frame), None) = (state.round, encounter.outcome()) {
        draw_round_banner(frame, hud, fonts);
    }
    if let Phase::Over(finished) = &encounter.phase {
        match state.end {
            EndView::Banner if hud.covers_board() => {}
            EndView::Banner => draw_banner(play, hud, fonts, state.end_hover),
            EndView::Stats(page) => {
                let scroll = state.card_scroll;
                draw_stats(finished, page, hud, art, fonts, state.end_hover, scroll);
            }
        }
    }
    if let (Some((sheet, anchor)), None) = (&sheet, filling) {
        let [front, back] = hud.enemy_card_popup(*anchor);
        let mut pen = CardPen::new(front, hud.scale, fonts);
        write_enemy_front(&mut pen, sheet);
        let mut pen = CardPen::new(back, hud.scale, fonts);
        write_enemy_back(&mut pen, sheet);
    }
}

const DIM_INK: Color = faded(INK, 0.7);
const RULE_INK: Color = faded(INK, 0.35);

/// One row of a card table: a cell per column, each wrapped to its column's width.
struct CardRow<'a> {
    cells: Vec<Cow<'a, str>>,
    size: f32,
    color: Color,
    fill: Option<Color>,
}

/// Writes top to bottom down one face of an enemy card.
struct CardPen<'a> {
    x: f32,
    y: f32,
    width: f32,
    s: f32,
    min_text: f32,
    /// `false` only measures: `y` moves on, and nothing is drawn.
    draws: bool,
    fonts: &'a Fonts,
}

/// From a card face's edge to what is written on it, at scale 1.
const FACE_PAD: f32 = 12.0;

impl CardPen<'_> {
    /// Draws a blank face and starts at its top.
    fn new(face: Rect, s: f32, fonts: &Fonts) -> CardPen<'_> {
        let rad = 7.0 * s;
        shadow(face, rad, s);
        fill_round(face, rad, BRASS);
        fill_round(grown(face, -2.0 * s), rad - 2.0 * s, PARCHMENT);
        let pad = FACE_PAD * s;
        CardPen {
            x: face.x + pad,
            y: face.y + pad,
            width: face.w - 2.0 * pad,
            s,
            min_text: 0.0,
            draws: true,
            fonts,
        }
    }

    /// A font size, `n` at scale 1.
    fn size(&self, n: f32) -> f32 {
        (n * self.s).max(self.min_text)
    }

    fn text(&self, font: &Font, text: &str, at: Vec2, size: f32, color: Color) {
        if self.draws {
            draw_text_in(font, text, at.x, at.y, size, color);
        }
    }

    /// An ink bar across the face with a heading on it, like the printed card's section bars.
    fn bar(&mut self, heading: &str) {
        let s = self.s;
        let h = 24.0 * s;
        if self.draws {
            fill_round(Rect::new(self.x, self.y, self.width, h), 3.0 * s, INK);
        }
        let at = vec2(self.x + 8.0 * s, self.y + 17.0 * s);
        self.text(&self.fonts.display, heading, at, self.size(16.0), PARCHMENT);
        self.y += h + 6.0 * s;
    }

    /// Wrapped lines of text across the full width.
    fn paragraph(&mut self, line: &str, size: f32, color: Color) {
        let step = size * 1.15;
        let font = &self.fonts.body;
        for row in wrap(line, self.width, |t| text_width_in(font, t, size)) {
            self.text(font, &row, vec2(self.x, self.y + size * 0.8), size, color);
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
            if let Some(fill) = row.fill.filter(|_| self.draws) {
                draw_rectangle(self.x, self.y, self.width, h, fill);
            }
            let mut x = self.x;
            for (cell, &w) in wrapped.iter().zip(widths) {
                for (k, line) in cell.iter().enumerate() {
                    let baseline = self.y + pad + row.size * 0.8 + k as f32 * step;
                    self.text(font, line, vec2(x + pad, baseline), row.size, row.color);
                }
                x += w;
            }
            self.y += h;
            if self.draws {
                draw_line(self.x, self.y, self.x + self.width, self.y, 1.0, RULE_INK);
            }
        }
        if self.draws {
            draw_rectangle_lines(
                self.x,
                top,
                self.width,
                self.y - top,
                1.0 * self.s,
                RULE_INK,
            );
            let mut x = self.x;
            for &w in &widths[..widths.len() - 1] {
                x += w;
                draw_line(x, top, x, self.y, 1.0, RULE_INK);
            }
        }
        self.y += 8.0 * self.s;
    }
}

/// The narrowest an enemy card's face still reads. A stage with room for two puts them side by
/// side.
const MIN_FACE_W: f32 = 280.0;

/// The enemy card tapped open on a phone, over the whole stage. `scroll` moves it up.
fn draw_enemy_card_filling(sheet: &Sheet, hud: &HudLayout, fonts: &Fonts, scroll: &mut f32) {
    let stage = hud.stage;
    draw_rectangle(stage.x, stage.y, stage.w, stage.h, faded(FELT_DARK, 0.85));
    let m = 8.0 * hud.scale;
    let half = (stage.w - 3.0 * m) / 2.0;
    let side_by_side = half >= MIN_FACE_W;
    let w = match side_by_side {
        true => half,
        false => stage.w - 2.0 * m,
    };
    let s = w / FACE_W;
    let blank = |face: Rect| CardPen {
        min_text: hud.min_text,
        ..CardPen::new(face, s, fonts)
    };
    let height = |write: fn(&mut CardPen, &Sheet)| {
        let pad = FACE_PAD * s;
        let mut pen = CardPen {
            x: 0.0,
            y: pad,
            width: w - 2.0 * pad,
            s,
            min_text: hud.min_text,
            draws: false,
            fonts,
        };
        write(&mut pen, sheet);
        pen.y + pad
    };
    let (front_h, back_h) = (height(write_enemy_front), height(write_enemy_back));
    let (back_at, front_h, back_h) = match side_by_side {
        true => (vec2(w + m, 0.0), front_h.max(back_h), front_h.max(back_h)),
        false => (vec2(0.0, front_h + m), front_h, back_h),
    };
    let total = back_at.y + back_h + 2.0 * m;
    *scroll = scroll.clamp(0.0, (total - stage.h).max(0.0));
    let at = vec2(stage.x + m, stage.y + m - *scroll);
    let front = Rect::new(at.x, at.y, w, front_h);
    write_enemy_front(&mut blank(front), sheet);
    let back = Rect::new(at.x + back_at.x, at.y + back_at.y, w, back_h);
    write_enemy_back(&mut blank(back), sheet);
    draw_scroll_bar(
        Rect::new(stage.right() - 0.6 * m, stage.y + m, 3.0, stage.h - 2.0 * m),
        *scroll / total,
        stage.h / total,
    );
}

/// A gold thumb on a track, `shown` of it long and starting `from` of the way down. Nothing
/// when all of it shows.
fn draw_scroll_bar(track: Rect, from: f32, shown: f32) {
    if shown < 1.0 {
        draw_rectangle(track.x, track.y, track.w, track.h, faded(EDGE, 0.6));
        let (y, h) = (track.y + from * track.h, shown * track.h);
        draw_rectangle(track.x, y, track.w, h, GOLD);
    }
}

/// `first` for the leftmost column, and the rest of `width` shared by the other `n - 1`.
fn column_widths(width: f32, first: f32, n: usize) -> Vec<f32> {
    let rest = (width - first) / (n - 1) as f32;
    std::iter::once(first)
        .chain(std::iter::repeat_n(rest, n - 1))
        .collect()
}

/// The front of an enemy's card: its stats, weapon and special rules.
fn write_enemy_front(pen: &mut CardPen, sheet: &Sheet) {
    let s = pen.s;
    let text = pen.size(15.0);
    let at = vec2(pen.x, pen.y + 22.0 * s);
    pen.text(&pen.fonts.display, sheet.name, at, pen.size(26.0), INK);
    pen.y += 34.0 * s;
    let stat_row = CardRow {
        cells: sheet
            .stats
            .iter()
            .map(|(_, v)| Cow::from(v.as_str()))
            .collect(),
        size: pen.size(22.0),
        color: INK,
        fill: None,
    };
    let stat_heads = CardRow {
        cells: sheet.stats.iter().map(|&(h, _)| Cow::from(h)).collect(),
        size: pen.size(13.0),
        color: PARCHMENT,
        fill: Some(INK),
    };
    let thirds = vec![pen.width / 3.0; 3];
    pen.table(&thirds, &[stat_heads, stat_row]);

    pen.bar("Weapon");
    let head = CardRow {
        cells: std::iter::once(Cow::from("Range (hexes)"))
            .chain(sheet.ranges.iter().map(|r| Cow::from(r.as_str())))
            .collect(),
        size: pen.size(13.0),
        color: PARCHMENT,
        fill: Some(INK),
    };
    let rows = sheet.weapon_rows.iter().map(|r| CardRow {
        cells: std::iter::once(Cow::from(r.label.as_str()))
            .chain(r.cells.iter().map(|c| Cow::from(c.as_str())))
            .collect(),
        size: text,
        color: INK,
        fill: r.current.then_some(faded(GOLD, 0.45)),
    });
    let weapon: Vec<CardRow> = std::iter::once(head).chain(rows).collect();
    pen.table(
        &column_widths(pen.width, 150.0 * s, sheet.ranges.len() + 1),
        &weapon,
    );
    for line in &sheet.weapon_lines {
        pen.paragraph(line, text, DIM_INK);
    }
    pen.y += 4.0 * s;
    pen.bar("Special rules");
    if sheet.special_rules.is_empty() {
        pen.paragraph("None.", text, DIM_INK);
    }
    for line in &sheet.special_rules {
        pen.paragraph(line, text, INK);
    }
}

/// The back of an enemy's card: what it does on each roll.
fn write_enemy_back(pen: &mut CardPen, sheet: &Sheet) {
    let text = pen.size(14.0);
    pen.bar("Behaviour");
    pen.paragraph(
        "Roll a d20 and read the first column, from the left, whose situation holds.",
        text,
        DIM_INK,
    );
    let names = CardRow {
        cells: std::iter::once("d20")
            .chain(sheet.columns.iter().map(|&(n, _)| n))
            .map(Cow::from)
            .collect(),
        size: text,
        color: PARCHMENT,
        fill: Some(INK),
    };
    let situations = CardRow {
        cells: std::iter::once("")
            .chain(sheet.columns.iter().map(|&(_, w)| w))
            .map(Cow::from)
            .collect(),
        size: pen.size(12.0),
        color: DIM_INK,
        fill: None,
    };
    let rows = sheet.behaviour_rows.iter().map(|r| CardRow {
        cells: std::iter::once(r.rolls.as_str())
            .chain(r.actions.iter().copied())
            .map(Cow::from)
            .collect(),
        size: text,
        color: INK,
        fill: None,
    });
    let behaviour: Vec<CardRow> = [names, situations].into_iter().chain(rows).collect();
    pen.table(
        &column_widths(pen.width, 44.0 * pen.s, sheet.columns.len() + 1),
        &behaviour,
    );
    pen.bar("Actions");
    for line in &sheet.action_lines {
        pen.paragraph(line, text, INK);
    }
}

fn outcome_word(outcome: Ending) -> &'static str {
    match outcome {
        Ending::Victory => "Victory",
        Ending::Defeat => "Defeat",
    }
}

/// How many encounters the party cleared, as in "Expedition over: 1 encounter cleared".
fn expedition_over(cleared: u32) -> String {
    format!("Expedition over: {} cleared", count(cleared, "encounter"))
}

/// The end banner's lines: how far the expedition got, the archeotech found, and what comes
/// next, as this window sees it.
fn end_lines(play: &Play, outcome: Ending) -> [String; 3] {
    let Deal {
        encounter,
        expedition,
        ..
    } = play.deal;
    let summary = match outcome {
        Ending::Victory => format!("Encounter {} cleared", expedition.encounter_number()),
        Ending::Defeat => {
            let cleared = count(expedition.cleared, "encounter");
            format!("Campaign lost: {cleared} cleared this expedition")
        }
    };
    let finds: Vec<String> = (encounter.finds.iter())
        .filter_map(|f| Some((encounter.unit(f.unit)?.kind, f.worth)))
        .map(|(kind, worth)| format!("{} +{worth}", first_name(kind)))
        .collect();
    let finds = match finds.is_empty() {
        true => String::new(),
        false => format!("Archeotech: {}", finds.join(", ")),
    };
    let next = match (play.control, outcome) {
        (Control::You, Ending::Victory) => "Press on, or take the party home?".to_string(),
        (Control::You, Ending::Defeat) => "Every explorer has fallen".to_string(),
        _ => format!("Waiting for {}", play.table.host()),
    };
    [summary, finds, next]
}

/// An explorer's first name, for lines that name the whole party.
fn first_name(kind: Kind) -> &'static str {
    let name = stats(kind).name;
    name.split(' ').next().unwrap_or(name)
}

/// What a step's button says, and the key that does the same.
fn step_label(step: Step) -> (&'static str, &'static str) {
    match step {
        Step::Begin => ("Enter", "Begin expedition"),
        Step::PressOn => ("R", "Press on"),
        Step::Return => ("P", "Go to Precipice"),
        Step::NewCampaign => ("N", "New campaign"),
    }
}

/// Whose turn it is, for the right end of the top strip.
fn turn_line(play: &Play) -> String {
    let encounter = &play.deal.encounter;
    match &encounter.phase {
        Phase::ExplorerActivation { unit, .. } => {
            let name = encounter.unit(*unit).map_or("", |u| stats(u.kind).name);
            match play.control {
                Control::Waiting(player) => format!("{player} is playing {name}"),
                Control::Away { player, .. } => format!("{player} is away"),
                _ => match play.table.owner_during(&encounter.phase) {
                    Some(owner) if owner.presence == Presence::Covered => {
                        format!("Playing {name} for {}", owner.name)
                    }
                    _ => format!("{name}'s turn"),
                },
            }
        }
        Phase::EnemyActivation { unit, .. } => {
            let Some(u) = encounter.unit(*unit) else {
                return String::new();
            };
            match u.group {
                Some(_) => {
                    let members = encounter.members(u.turn());
                    let k = members.iter().position(|m| m.id == u.id).unwrap_or(0) + 1;
                    format!("{} acts ({k}/{})", u.label(), members.len())
                }
                None => format!("{} acts", u.label()),
            }
        }
        Phase::Over(finished) => outcome_word(finished.outcome).to_string(),
    }
}

fn draw_top_strip(play: &Play, hud: &HudLayout, art: &Art, fonts: &Fonts) {
    let encounter = &play.deal.encounter;
    let s = hud.scale;
    let bar = hud.top_bar;
    // Opaque because the board renders full-window and the strip swallows clicks.
    draw_rectangle(bar.x, bar.y, bar.w, bar.h, FELT_DARK);
    draw_line(
        bar.x,
        bar.bottom(),
        bar.right(),
        bar.bottom(),
        1.0 * s,
        faded(GOLD, 0.35),
    );
    let text = &hud.top_text;
    let round = format!("Round {}", encounter.round.number);
    let (at, size) = (text.round.at, text.round.size);
    draw_text_in(&fonts.display, &round, at.x, at.y, size, PARCHMENT);
    if let Some(y) = text.rule_y {
        let w = text_width_in(&fonts.display, &round, size);
        draw_line(at.x, y, at.x + w, y, 1.5 * s, GOLD);
    }
    let number = format!("Encounter {}", play.deal.expedition.encounter_number());
    let mut threat = format!("Threat {}", encounter.threat.level());
    match text.encounter {
        Some(TextSpot { at, size }) => {
            draw_text_in(&fonts.numbers, &number, at.x, at.y, hud.text(size), MUTED);
        }
        None => threat = format!("{number} · {threat}"),
    }
    let (at, size) = (text.threat.at, hud.text(text.threat.size));
    draw_text_in(&fonts.numbers, &threat, at.x, at.y, size, MUTED);
    let threat_right = at.x + text_width_in(&fonts.numbers, &threat, size) + 10.0 * s;

    let active = encounter.active_unit();
    for (i, turn, rect) in hud.initiative_cards(encounter) {
        let s = rect.w / INITIATIVE_CARD_W;
        let members = encounter.members(turn);
        let first = members[0];
        let done = i < encounter.round.index;
        let is_active = members.iter().any(|u| Some(u.id) == active);
        let rect = if is_active {
            moved(rect, 0.0, -4.0 * s)
        } else {
            rect
        };
        if is_active {
            glow(rect, 3.0 * s, GOLD, 6.0 * s);
            draw_rectangle(rect.x, rect.bottom() + 2.0 * s, rect.w, 3.0 * s, GOLD);
        }
        let fade = if done { 0.35 } else { 1.0 };
        match turn {
            Turn::Unit(id) => {
                let label = short_label(first.kind, id);
                draw_initiative_card_face(rect, first.kind, &label, fade, art, fonts, hud);
                let pips = first.pips();
                for (&pip, r) in pips.iter().zip(initiative_card_pips(rect, pips.len(), s)) {
                    draw_rectangle(r.x, r.y, r.w, r.h, pip_color(pip, fade));
                }
            }
            Turn::Group(_) => {
                let label = format!("{} x{}", stats(first.kind).label, members.len());
                draw_initiative_card_face(rect, first.kind, &label, fade, art, fonts, hud);
                // A strip in the kind colour, so the black markers of waiting members show.
                let b = INITIATIVE_CARD_BORDER * s;
                draw_rectangle(
                    rect.x + b,
                    rect.bottom() - b - 8.0 * s,
                    rect.w - 2.0 * b,
                    8.0 * s,
                    faded(kind_color(first.kind), fade),
                );
                for (u, pip) in members
                    .iter()
                    .zip(initiative_card_pips(rect, members.len(), s))
                {
                    let acted =
                        done || (i == encounter.round.index && active.is_some_and(|a| u.id < a));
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
    if let Some(TextSpot { at: right, size }) = text.turn {
        let line = turn_line(play);
        let size = match hud.help {
            Some(_) => size,
            None => fitted(&fonts.display, &line, right.x - threat_right, size),
        };
        text_right(&fonts.display, &line, right.x, right.y, size, PARCHMENT);
        if hud.help.is_some() {
            let (hint, y) = ("Hover a card to read it", right.y + 22.0 * s);
            text_right(&fonts.body, hint, right.x, y, 13.0 * s, MUTED);
        }
    }
}

/// An initiative card's width at scale 1. Its parts are sized from its width.
const INITIATIVE_CARD_W: f32 = 50.0;
const INITIATIVE_CARD_BORDER: f32 = 2.0;

/// Draws an initiative card's portrait, frame, and caption, leaving the bottom row to the caller.
fn draw_initiative_card_face(
    rect: Rect,
    kind: Kind,
    caption: &str,
    fade: f32,
    art: &Art,
    fonts: &Fonts,
    hud: &HudLayout,
) {
    let s = rect.w / INITIATIVE_CARD_W;
    let frame = faded(kind_color(kind), fade);
    draw_rectangle(rect.x, rect.y, rect.w, rect.h, FELT);
    let b = INITIATIVE_CARD_BORDER * s;
    let pic = Rect::new(rect.x + b, rect.y + b, rect.w - 2.0 * b, rect.w - 2.0 * b);
    draw_portrait(pic, kind, art, fade);
    draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, b * 2.0, frame);
    let size = hud.text(12.0 * s);
    let size = fitted(&fonts.body_semibold, caption, rect.w - 4.0 * s, size);
    let color = faded(PARCHMENT, fade);
    text_centered(
        &fonts.body_semibold,
        caption,
        rect.center().x,
        pic.bottom() + 11.0 * s,
        size,
        color,
    );
}

/// `n` equal slots along an initiative card's bottom edge, one per wound or group member.
fn initiative_card_pips(rect: Rect, n: usize, s: f32) -> impl Iterator<Item = Rect> {
    let b = INITIATIVE_CARD_BORDER * s;
    let w = (rect.w - 2.0 * b - 4.0 * s) / n as f32;
    let (x, y) = (rect.x + b + 2.0 * s, rect.bottom() - b - 6.0 * s);
    (0..n).map(move |k| Rect::new(x + k as f32 * w, y, w - 1.5 * s, 4.0 * s))
}

/// The newest log lines over the board's bottom left, each fading out a few seconds after it
/// arrives.
fn draw_feed(encounter: &Encounter, hud: &HudLayout, fonts: &Fonts, feed: &LogFeed, now: f64) {
    let s = hud.log_scale;
    let f = hud.feed;
    let shown = feed.shown(now);
    let shown = &shown[shown.len().saturating_sub(hud.feed_lines)..];
    let step = f.h / hud.feed_lines as f32;
    for (k, &(index, alpha)) in shown.iter().enumerate() {
        let Some(line) = encounter.log.get(index) else {
            continue;
        };
        let baseline = f.bottom() - (shown.len() - 1 - k) as f32 * step - 5.0 * s;
        let (font, size, color) = log_style(line.kind, fonts, hud);
        let text = clipped(font, &line.text, f.w - 16.0 * s, size);
        let w = text_width_in(font, &text, size);
        let back = Rect::new(f.x, baseline - 15.0 * s, w + 16.0 * s, 20.0 * s);
        fill_round(back, 4.0 * s, Color::new(0.0, 0.0, 0.0, 0.5 * alpha));
        if line.kind == LineKind::Activation {
            draw_rectangle(back.x, back.y, 2.5 * s, back.h, faded(GOLD, alpha));
        }
        text_shadowed(
            font,
            &text,
            f.x + 8.0 * s,
            baseline,
            size,
            faded(color, alpha),
        );
    }
}

/// How one kind of log line is written: round starts in gold Cinzel, activations bright.
fn log_style<'a>(kind: LineKind, fonts: &'a Fonts, hud: &HudLayout) -> (&'a Font, f32, Color) {
    let (font, size, color) = match kind {
        LineKind::Round => (&fonts.display, 15.0, GOLD),
        LineKind::Activation => (&fonts.body_semibold, 16.0, PARCHMENT),
        LineKind::Event => (&fonts.body, 16.0, Color::new(0.82, 0.81, 0.80, 1.0)),
    };
    (font, hud.text(size * hud.log_scale), color)
}

/// The open log: round headers, the activation lines picked out, and the wheel's scroll.
fn draw_log_drawer(
    encounter: &Encounter,
    drawer: Rect,
    hud: &HudLayout,
    fonts: &Fonts,
    scroll: &mut LogScroll,
) {
    let s = hud.log_scale;
    fill_round(drawer, 8.0 * s, faded(FELT_DARK, 0.9));
    stroke_round(drawer, 8.0 * s, 1.0 * s, EDGE);
    let pad = 16.0 * s;
    let header = hud.log_header();
    draw_text_in(
        &fonts.display,
        "Log",
        drawer.x + pad,
        drawer.y + 29.0 * s,
        20.0 * s,
        PARCHMENT,
    );
    if hud.help.is_some() {
        text_right(
            &fonts.body,
            "L or Esc closes",
            drawer.right() - pad,
            drawer.y + 27.0 * s,
            13.0 * s,
            MUTED,
        );
    }
    let rule_y = drawer.y + header - 8.0 * s;
    draw_line(
        drawer.x + pad,
        rule_y,
        drawer.right() - pad,
        rule_y,
        1.0 * s,
        faded(GOLD, 0.5),
    );

    let width = drawer.w - 2.0 * pad - 10.0 * s;
    let rows: Vec<(LineKind, String)> = encounter
        .log
        .iter()
        .flat_map(|line| {
            let (font, size, _) = log_style(line.kind, fonts, hud);
            wrap(&line.text, width, |t| text_width_in(font, t, size))
                .into_iter()
                .map(move |row| (line.kind, row))
        })
        .collect();
    let window = hud.log_rows();
    scroll.update(rows.len(), window);
    let shown = visible_log_rows(rows.len(), window, scroll.rows_up());
    let step = hud.log_step();
    let top = drawer.y + header;
    for (i, (kind, row)) in rows[shown.clone()].iter().enumerate() {
        let baseline = top + (i as f32 + 0.75) * step;
        let (font, size, color) = log_style(*kind, fonts, hud);
        let x = drawer.x + pad;
        match kind {
            LineKind::Round => {
                draw_text_in(font, row, x, baseline, size, color);
                let end = x + text_width_in(font, row, size) + 8.0 * s;
                let y = baseline - 5.0 * s;
                draw_line(end, y, drawer.right() - pad, y, 1.0 * s, faded(GOLD, 0.4));
            }
            LineKind::Activation => {
                let band = Rect::new(x - 6.0 * s, baseline - 15.0 * s, width + 12.0 * s, step);
                draw_rectangle(band.x, band.y, band.w, band.h, faded(GOLD, 0.1));
                draw_rectangle(band.x, band.y, 2.5 * s, band.h, GOLD);
                draw_text_in(font, row, x, baseline, size, color);
            }
            LineKind::Event => draw_text_in(font, row, x, baseline, size, color),
        }
    }
    if rows.len() > window && window > 0 {
        let track = Rect::new(drawer.right() - 8.0 * s, top, 3.0 * s, window as f32 * step);
        draw_rectangle(track.x, track.y, track.w, track.h, faded(EDGE, 0.6));
        let thumb_h = (track.h * window as f32 / rows.len() as f32).max(12.0 * s);
        let at = shown.start as f32 / (rows.len() - window) as f32;
        let y = track.y + (track.h - thumb_h) * at;
        draw_rectangle(track.x, y, track.w, thumb_h, GOLD);
    }
    if scroll.rows_up() > 0 {
        let rows = count(scroll.rows_up() as u64, "newer row");
        let cue = match hud.help {
            Some(_) => format!("{rows} below, scroll down"),
            None => format!("{rows} below"),
        };
        let size = hud.text(13.0 * s);
        let w = text_width_in(&fonts.body_semibold, &cue, size) + 20.0 * s;
        let pill = Rect::new(
            drawer.center().x - w / 2.0,
            drawer.bottom() - 30.0 * s,
            w,
            22.0 * s,
        );
        fill_round(pill, 11.0 * s, GOLD);
        text_centered(
            &fonts.body_semibold,
            &cue,
            pill.center().x,
            pill.y + 15.5 * s,
            size,
            INK,
        );
    }
}

/// The key caps over the board's bottom right.
fn draw_help(help: Rect, fonts: &Fonts, s: f32) {
    let items = [
        ("1-4", "dice"),
        ("Space", "end turn"),
        ("Z-N", "hold for another ability"),
        ("RMB", "orbit"),
    ];
    let size = 13.0 * s;
    let baseline = help.y + 18.0 * s;
    let cap_w =
        |key: &str| (text_width_in(&fonts.body_bold, key, 12.0 * s) + 10.0 * s).max(18.0 * s);
    let total: f32 = items
        .iter()
        .map(|(key, what)| cap_w(key) + 5.0 * s + text_width_in(&fonts.body, what, size) + 14.0 * s)
        .sum();
    let mut x = help.right() - total + 14.0 * s;
    for (key, what) in items {
        x += key_cap(key, x, baseline, fonts, s) + 5.0 * s;
        text_shadowed(&fonts.body, what, x, baseline, size, faded(PARCHMENT, 0.8));
        x += text_width_in(&fonts.body, what, size) + 14.0 * s;
    }
}

/// The tab that opens and closes the log.
fn draw_log_tab(hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let tab = hud.log_tab;
    let open = hud.log.is_some();
    fill_round(tab, 5.0 * s, faded(FELT_DARK, 0.92));
    stroke_round(tab, 5.0 * s, 1.0 * s, if open { GOLD } else { EDGE });
    if hud.help.is_none() {
        let c = tab.center();
        let size = 15.0 * s;
        text_centered(
            &fonts.display,
            "Log",
            c.x,
            c.y + 0.36 * size,
            size,
            PARCHMENT,
        );
        return;
    }
    let baseline = tab.y + 18.0 * s;
    let cap = key_cap("L", tab.x + 6.0 * s, baseline, fonts, s);
    let label_x = tab.x + 12.0 * s + cap;
    draw_text_in(
        &fonts.display,
        "Log",
        label_x,
        baseline - 1.0 * s,
        14.0 * s,
        PARCHMENT,
    );
}

/// The player's hand: the explorer's medallion, the action dice, a card per ability, the
/// Destiny tray and the End button.
fn draw_hand(
    play: &Play,
    hud: &HudLayout,
    aim: Aim,
    pick: CardPick,
    hovered_card: Option<usize>,
    art: &Art,
    fonts: &Fonts,
) {
    let encounter = &play.deal.encounter;
    let s = hud.scale;
    let h = hud.hand;
    let rail = h.x > 0.0;
    for k in 0..8 {
        let color = Color::new(0.0, 0.0, 0.0, 0.3 * (1.0 - k as f32 / 8.0));
        let out = (k + 1) as f32 * 2.0 * s;
        match rail {
            true => draw_rectangle(h.x - out, h.y, 2.0 * s, h.h, color),
            false => draw_rectangle(h.x, h.y - out, h.w, 2.0 * s, color),
        }
    }
    draw_rectangle(h.x, h.y, h.w, h.h, FELT);
    let edge = match rail {
        true => vec2(h.x, h.bottom()),
        false => vec2(h.right(), h.y),
    };
    draw_line(h.x, h.y, edge.x, edge.y, 1.5 * s, faded(GOLD, 0.45));
    let Some(explorer) = encounter.shown_explorer() else {
        return;
    };
    let yours = play.control == Control::You;
    let acting = encounter.active_unit() == Some(explorer.id);
    draw_medallion(explorer, hud, art, fonts, acting);
    draw_dice(encounter, hud, fonts);
    let hand = encounter.hand_of(explorer);
    let facts: Vec<Facts> = (hand.iter().enumerate())
        .map(|(slot, card)| card.facts(slot))
        .collect();
    let states = ability_states(encounter, &encounter.uses(), pick, hovered_card);
    let cards = hud.ability_cards();
    for (i, (f, rect)) in facts.iter().zip(cards).enumerate() {
        let state = states
            .get(i)
            .copied()
            .unwrap_or(AbilityState::NoDieSelected);
        match hud.cards {
            HandCards::Fan(_) => draw_ability_card(rect, f, state, fonts, s),
            HandCards::Plaques { .. } => draw_ability_plaque(rect, f, state, fonts, hud),
        }
    }
    draw_destiny(encounter, hud, fonts);
    if let HandCards::Plaques { grid, facts: room } = hud.cards {
        for &slot in &grid.places(facts.len()).0[facts.len()..] {
            fill_round(slot, 7.0 * s, FELT_DARK);
            stroke_round(slot, 7.0 * s, 1.0 * s, EDGE);
        }
        if let Some((slot, f)) = hud.opened_card().and_then(|i| Some((i, facts.get(i)?))) {
            let lit = states.get(slot) == Some(&AbilityState::Chosen);
            draw_ability_rules(room, f, lit, fonts, hud);
        }
        if let Some(gear) = hud.opened_gear() {
            draw_gear_facts(room, gear, fonts, hud);
        }
    }
    let b = hud.end_button;
    match (&encounter.phase, play.control) {
        (Phase::ExplorerActivation { .. }, Control::Waiting(player)) => {
            draw_plaque(b, "Waiting for", player, PARCHMENT, fonts, hud)
        }
        (Phase::ExplorerActivation { .. }, Control::Away { player, .. }) => {
            draw_plaque(b, "Away", player, CRIMSON_TEXT, fonts, hud)
        }
        (Phase::ExplorerActivation { .. }, _) if yours => {
            draw_end_button(b, aim == Aim::Hud(HudHit::EndButton), fonts, hud)
        }
        (Phase::EnemyActivation { .. }, _) => {
            draw_plaque(b, "Now acting", "Enemies", CRIMSON_TEXT, fonts, hud)
        }
        _ => draw_plaque(b, "Encounter over", &turn_line(play), GOLD, fonts, hud),
    }
}

const CRIMSON_TEXT: Color = Color::new(0.88, 0.36, 0.32, 1.0);

fn draw_medallion(unit: &Unit, hud: &HudLayout, art: &Art, fonts: &Fonts, acting: bool) {
    let s = hud.scale;
    let m = hud.medallion;
    let c = m.center();
    let r = m.w / 2.0;
    if acting {
        for k in (1..=4).rev() {
            let by = 3.0 * s * k as f32;
            draw_circle(c.x, c.y, r + 4.0 * s + by, faded(GOLD, 0.1));
        }
    }
    draw_circle(
        c.x,
        c.y + 4.0 * s,
        r + 4.0 * s,
        Color::new(0.0, 0.0, 0.0, 0.5),
    );
    draw_circle(c.x, c.y, r + 4.0 * s, if acting { GOLD } else { BRASS });
    draw_circle(c.x, c.y, r + 1.0 * s, INK);
    match art.portraits.get(stats(unit.kind).label) {
        Some(t) => portrait_disc(c, r, t),
        None => draw_circle(c.x, c.y, r, kind_color(unit.kind)),
    }
    let name = stats(unit.kind).name;
    let pips = unit.pips();
    let step = 13.0 * s;
    let (x0, py) = match hud.name {
        Some(beside) => {
            let max_rows = (beside.h / (14.0 * s)) as usize;
            let (rows, size) = fit_rows(&fonts.display, name, beside.w, 14.0 * s, max_rows);
            let mut y = beside.y + 12.0 * s;
            for row in &rows {
                draw_text_in(&fonts.display, row, beside.x, y, size, PARCHMENT);
                y += 14.0 * s;
            }
            (beside.x + 5.0 * s, y - 2.0 * s)
        }
        None => {
            let column = m.w + 28.0 * s;
            let (rows, size) = fit_rows(&fonts.display, name, column, 14.0 * s, 2);
            let mut y = m.bottom() + 18.0 * s;
            for row in &rows {
                text_centered(&fonts.display, row, c.x, y, size, PARCHMENT);
                y += 14.0 * s;
            }
            let x0 = c.x - (pips.len() as f32 - 1.0) * step / 2.0;
            (x0, y - 6.0 * s)
        }
    };
    for (i, pip) in pips.iter().enumerate() {
        let x = x0 + i as f32 * step;
        let (fill, ring) = match pip {
            Pip::Full => (PARCHMENT, BRASS),
            Pip::Wound => (CRIMSON, INK),
            Pip::GrievousWound => (Color::new(0.95, 0.15, 0.12, 1.0), PARCHMENT),
            Pip::EnemyWound => (INK, INK),
        };
        draw_circle(x, py, 5.0 * s, ring);
        draw_circle(x, py, 3.8 * s, fill);
    }
}

/// The active explorer's dice, lost ones as wound tiles; empty sockets on any other turn.
fn draw_dice(encounter: &Encounter, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    if hud.help.is_some() {
        let first = hud.dice[0];
        let last = hud.dice[MAX_ACTION_DICE - 1];
        let caption_y = first.y - 14.0 * s;
        draw_text_in(
            &fonts.body_semibold,
            "ACTION DICE",
            first.x,
            caption_y,
            12.0 * s,
            MUTED,
        );
        text_right(
            &fonts.body_semibold,
            "keys 1-4",
            last.right(),
            caption_y,
            12.0 * s,
            faded(MUTED, 0.7),
        );
    }
    let Phase::ExplorerActivation {
        unit,
        dice,
        selected_die,
        ..
    } = &encounter.phase
    else {
        for r in hud.dice {
            draw_socket(r, s);
        }
        return;
    };
    let raised = selected_die.filter(|_| !hud.pays_in_hand());
    for (i, d) in dice.iter().enumerate() {
        let selected = raised == Some(DieRef::Own(i));
        let look = match (d.spent, selected) {
            (true, _) => DieLook::Spent,
            (false, true) => DieLook::Selected(PARCHMENT),
            (false, false) => DieLook::Ready(PARCHMENT),
        };
        draw_die(hud.dice[i], d.value, look, s);
    }
    let pips = encounter.unit(*unit).map(|u| u.pips()).unwrap_or_default();
    for (&pip, &rect) in pips.iter().zip(&hud.dice).skip(dice.len()) {
        draw_lost_die(rect, pip, s);
    }
}

/// An empty place for a die.
fn draw_socket(r: Rect, s: f32) {
    fill_round(r, 0.16 * r.w, FELT_DARK);
    stroke_round(r, 0.16 * r.w, 1.0 * s, EDGE);
}

#[derive(Clone, Copy, PartialEq)]
enum DieLook {
    /// Can be picked, on this face colour.
    Ready(Color),
    /// Picked: lifted and rimmed in gold.
    Selected(Color),
    /// Destiny the explorer may not take any more of.
    Barred,
    Spent,
}

fn draw_die(rect: Rect, value: u8, look: DieLook, s: f32) {
    let rad = 0.16 * rect.w;
    let (face, pip) = match look {
        DieLook::Ready(face) | DieLook::Selected(face) => (face, INK),
        DieLook::Barred => (mix(GOLD, FELT, 0.6), faded(INK, 0.7)),
        DieLook::Spent => (FELT_LIGHT, EDGE),
    };
    let rect = match look {
        DieLook::Selected(_) => moved(rect, 0.0, -8.0 * s),
        _ => rect,
    };
    if look != DieLook::Spent {
        shadow(rect, rad, s);
    }
    if let DieLook::Selected(_) = look {
        glow(rect, rad, GOLD, 10.0 * s);
        fill_round(grown(rect, 3.0 * s), rad + 3.0 * s, GOLD);
    }
    fill_round(rect, rad, face);
    if look != DieLook::Spent {
        let shade = Rect::new(rect.x, rect.bottom() - 0.18 * rect.h, rect.w, 0.18 * rect.h);
        fill_round(shade, rad, Color::new(0.0, 0.0, 0.0, 0.08));
    }
    let c = rect.center();
    let o = rect.w * 0.26;
    for (dx, dy) in pip_offsets(value) {
        draw_circle(c.x + dx * o, c.y + dy * o, rect.w * 0.085, pip);
    }
}

/// Where the pips of a d6 face sit, as steps of -1, 0 or 1 from the centre.
fn pip_offsets(value: u8) -> &'static [(f32, f32)] {
    match value {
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
    }
}

/// A crit's stamp and glow: brighter than the crimson text, so it outshines a hit.
const CRIT_RED: Color = Color::new(1.0, 0.36, 0.26, 1.0);

/// Seconds a landed die takes to shrink from its pop back to its size.
const LAND_POP: f32 = 0.22;

/// The word stamped under a landed throw, its colour, and how far its glow spreads at scale 1.
fn throw_result(throw: Throw) -> (&'static str, Color, f32) {
    match throw {
        Throw::Attack {
            outcome: Outcome::Miss,
            ..
        } => ("MISS", MUTED, 5.0),
        Throw::Attack {
            outcome: Outcome::Hit,
            ..
        } => ("HIT", GOLD, 12.0),
        Throw::Attack {
            outcome: Outcome::Crit,
            ..
        } => ("CRIT", CRIT_RED, 18.0),
        Throw::Defence {
            left: Outcome::Miss,
            ..
        } => ("BLOCKED", HEAL_HINT, 12.0),
        Throw::Defence {
            attack: Outcome::Crit,
            left: Outcome::Hit,
            ..
        } => ("SOFTENED", GOLD, 12.0),
        Throw::Defence { .. } => ("FAILED", CRIMSON_TEXT, 12.0),
        Throw::Save { negated: true, .. } => ("NEGATED", HEAL_HINT, 12.0),
        Throw::Save { negated: false, .. } => ("WOUNDED", CRIMSON_TEXT, 12.0),
    }
}

/// The small caption over a throw's dice.
fn throw_caption(throw: Throw) -> String {
    match throw {
        Throw::Attack { reroll: true, .. } => "RE-ROLL".to_string(),
        Throw::Attack {
            set_aside: Some(_), ..
        } => "BEST OF 2".to_string(),
        Throw::Attack { .. } => "ROLL".to_string(),
        Throw::Defence {
            set_aside: Some(_), ..
        } => "DEFENCE, BEST OF 2".to_string(),
        Throw::Defence { .. } => "DEFENCE".to_string(),
        Throw::Save {
            min_total, bonus, ..
        } if bonus > 0 => format!("SAVE {min_total}+, +{bonus} NEARBY"),
        Throw::Save { min_total, .. } => format!("SAVE {min_total}+"),
    }
}

/// The card behind a banner that fades in and out over the board. It slides down into `rest` as it
/// fades in. Returns where it is now, for what is written on it.
fn draw_fading_card(rest: Rect, s: f32, opacity: f32) -> Rect {
    let card = moved(rest, 0.0, -(1.0 - opacity) * 12.0 * s);
    fill_round(
        moved(card, 0.0, 4.0 * s),
        10.0 * s,
        Color::new(0.0, 0.0, 0.0, 0.45 * opacity),
    );
    fill_round(card, 10.0 * s, faded(FELT_DARK, opacity));
    stroke_round(card, 10.0 * s, 2.0 * s, faded(GOLD, opacity));
    stroke_round(
        grown(card, -7.0 * s),
        6.0 * s,
        1.0 * s,
        faded(GOLD, 0.4 * opacity),
    );
    card
}

/// The strike playing now, over the top of the board: who attacks whom, then each throw's
/// dice tumbling and landing in turn, with the result stamped under each.
fn draw_roll_banner(frame: &Frame, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.roll_banner_scale();
    // A phone's dice are closer set, so that three throws fit side by side.
    let (col_gap, min_col) = match hud.is_phone() {
        true => (14.0, 84.0 * s),
        false => (36.0 * s, 112.0 * s),
    };
    let a = frame.opacity;
    let strike = frame.strike;
    let die = 60.0 * s;
    let aside = 0.78 * die;
    let pair_gap = 12.0 * s;
    let dice_w = |throw: Throw| match throw {
        Throw::Attack {
            set_aside: Some(_), ..
        }
        | Throw::Defence {
            set_aside: Some(_), ..
        } => die + pair_gap + aside,
        _ => die,
    };
    let col_w = |throw: Throw| dice_w(throw).max(min_col);
    let shown = &strike.throws[..frame.throws.len()];
    let caption_font = &fonts.body_semibold;
    let captions: Vec<(Vec<String>, f32)> = (shown.iter())
        .map(|&throw| {
            let (text, size) = (throw_caption(throw), hud.text(12.0 * s));
            match hud.roll_caption_rows() {
                1 => {
                    let size = fitted(caption_font, &text, col_w(throw), size);
                    (vec![text], size)
                }
                n => fit_rows(caption_font, &text, col_w(throw), size, n),
            }
        })
        .collect();
    let caption_step = hud.roll_caption_step();
    let caption_rows = captions.iter().map(|(rows, _)| rows.len()).max();
    let caption_rows = caption_rows.unwrap_or(1);
    let extra = caption_rows.saturating_sub(1) as f32 * caption_step;
    let row_w = shown.iter().map(|&t| col_w(t)).sum::<f32>()
        + col_gap * shown.len().saturating_sub(1) as f32;
    let stage = hud.canvas().stage;
    let title = format!("{} attacks {}", strike.attacker.label(), strike.victim);
    let title_room = stage.w - if hud.is_phone() { 72.0 } else { 96.0 } * s;
    let title_size = fitted(&fonts.display, &title, title_room, 24.0 * s);
    let title_w = text_width_in(&fonts.display, &title, title_size);
    let card = draw_fading_card(hud.roll_banner(row_w.max(title_w), caption_rows), s, a);
    let cx = card.center().x;
    text_centered(
        &fonts.display,
        &title,
        cx,
        card.y + 40.0 * s,
        title_size,
        faded(PARCHMENT, a),
    );
    let rule_y = card.y + 54.0 * s;
    draw_line(
        cx - 90.0 * s,
        rule_y,
        cx + 90.0 * s,
        rule_y,
        1.0 * s,
        faded(GOLD, 0.5 * a),
    );

    let caption_y = card.y + 76.0 * s + extra;
    let die_y = card.y + 90.0 * s + extra;
    let stamp_y = die_y + die + 40.0 * s;
    let mut x = cx - row_w / 2.0;
    for ((&throw, &showing), (caption, caption_size)) in
        shown.iter().zip(&frame.throws).zip(&captions)
    {
        let col_cx = x + col_w(throw) / 2.0;
        x += col_w(throw) + col_gap;
        let sides = faces(strike, throw);
        let left = col_cx - dice_w(throw) / 2.0;
        let kept = Rect::new(left, die_y, die, die);
        let other = Rect::new(
            left + die + pair_gap,
            die_y + (die - aside) / 2.0,
            aside,
            aside,
        );
        let caption_alpha = if showing == Showing::Hidden { 0.5 } else { 1.0 };
        for (k, row) in caption.iter().rev().enumerate() {
            text_centered(
                caption_font,
                row,
                col_cx,
                caption_y - k as f32 * caption_step,
                *caption_size,
                faded(MUTED, caption_alpha * a),
            );
        }
        match showing {
            Showing::Hidden => {
                for r in [
                    Some(kept),
                    matches!(
                        throw,
                        Throw::Attack {
                            set_aside: Some(_),
                            ..
                        } | Throw::Defence {
                            set_aside: Some(_),
                            ..
                        }
                    )
                    .then_some(other),
                ]
                .into_iter()
                .flatten()
                {
                    fill_round(r, 0.16 * r.w, faded(FELT, 0.8 * a));
                    stroke_round(r, 0.16 * r.w, 1.0 * s, faded(EDGE, a));
                }
            }
            Showing::Tumbling {
                face,
                set_aside,
                progress,
            } => {
                let settle = (1.0 - progress).powi(2);
                let bounce = (progress * PI * 3.0).sin().abs() * settle * 14.0 * s;
                let tilt = |f: u8| settle * if f.is_multiple_of(2) { 0.5 } else { -0.45 };
                let die_rect = moved(kept, 0.0, -bounce);
                draw_roll_die(
                    die_rect,
                    sides,
                    face,
                    tilt(face),
                    faded(PARCHMENT, a),
                    fonts,
                    s,
                );
                if let Some(f) = set_aside {
                    draw_roll_die(
                        moved(other, 0.0, -bounce),
                        sides,
                        f,
                        tilt(f + 1),
                        faded(PARCHMENT, a),
                        fonts,
                        s,
                    );
                }
            }
            Showing::Landed {
                face,
                set_aside,
                age,
            } => {
                let pop = 1.0 + 0.25 * (1.0 - age / LAND_POP).max(0.0);
                let (word, color, spread) = throw_result(throw);
                let kept = grown(kept, (pop - 1.0) * die / 2.0);
                let round = if sides == 6 { 0.2 } else { 0.5 };
                glow(kept, round * kept.w, faded(color, a), spread * s * pop);
                draw_roll_die(kept, sides, face, 0.0, faded(PARCHMENT, a), fonts, s);
                if let Some(f) = set_aside {
                    draw_roll_die(other, sides, f, 0.0, faded(SET_ASIDE_FACE, a), fonts, s);
                }
                let room = col_w(throw) + 0.6 * col_gap;
                let size = pop * fitted(&fonts.display, word, room, 24.0 * s);
                let word_w = text_width_in(&fonts.display, word, size);
                let at = col_cx - word_w / 2.0;
                text_shadowed(&fonts.display, word, at, stamp_y, size, faded(color, a));
            }
        }
    }
}

/// The round that is starting, over the top of the board: the round just completed, if there was
/// one, the new round's number, and what changes with it.
fn draw_round_banner(frame: round_banner::Frame, hud: &HudLayout, fonts: &Fonts) {
    /// How tall a capital letter is, as a part of its font size.
    const CAPITAL_H: f32 = 0.7;
    let s = hud.roll_banner_scale();
    let a = frame.opacity;
    let card = draw_fading_card(hud.round_banner(), s, a);
    let cx = card.center().x;
    let room = card.w - 48.0 * s;
    let gap = 13.0 * s;
    let small = hud.text(14.0 * s);

    let title = format!("Round {}", frame.round);
    let title_size = fitted(&fonts.display, &title, room, 42.0 * s);
    let changes = "Turn order shuffled, Destiny dice rolled";
    let changes_size = fitted(&fonts.body, changes, room, small);
    let complete = (frame.round > 1).then(|| format!("Round {} complete", frame.round - 1));

    let title_to_end_h = CAPITAL_H * (title_size + changes_size) + 2.0 * gap;
    let complete_h = CAPITAL_H * small + gap;
    let content_h = title_to_end_h + if complete.is_some() { complete_h } else { 0.0 };
    let mut y = card.center().y - content_h / 2.0;
    if let Some(complete) = complete {
        let font = &fonts.body_semibold;
        let size = fitted(font, &complete, room, small);
        let baseline = y + CAPITAL_H * small;
        text_centered(font, &complete, cx, baseline, size, faded(GOLD, a));
        y += complete_h;
    }
    y += CAPITAL_H * title_size;
    let ink = faded(PARCHMENT, a);
    text_centered(&fonts.display, &title, cx, y, title_size, ink);
    y += gap;
    draw_rule(vec2(cx, y), 90.0 * s, s, faded(GOLD, 0.5 * a));
    y += gap + CAPITAL_H * changes_size;
    text_centered(&fonts.body, changes, cx, y, changes_size, faded(MUTED, a));
}

/// The face of the die best of two did not keep: dull but solid, so its number stays readable.
const SET_ASIDE_FACE: Color = Color::new(0.55, 0.53, 0.48, 1.0);

/// One die in the roll banner on a `face_color` face, as see-through as that colour, turned
/// `tilt` radians: a d6 with pips, any other die a numbered face in its own outline (a d8 a
/// diamond, a d12 a pentagon, a d20 a hexagon with a triangle facet).
fn draw_roll_die(
    rect: Rect,
    sides: u8,
    face: u8,
    tilt: f32,
    face_color: Color,
    fonts: &Fonts,
    s: f32,
) {
    let alpha = face_color.a;
    let c = rect.center();
    let turned = |p: Vec2| c + Vec2::from_angle(tilt).rotate(p - c);
    let drop = vec2(0.0, 4.0 * s);
    let shadow_color = Color::new(0.0, 0.0, 0.0, 0.45 * alpha);
    let ink = faded(INK, alpha);
    if sides == 6 {
        let outline: Vec<Vec2> = rounded(rect, 0.16 * rect.w)
            .into_iter()
            .map(turned)
            .collect();
        fill_poly(
            &outline.iter().map(|&p| p + drop).collect::<Vec<_>>(),
            shadow_color,
        );
        fill_poly(&outline, face_color);
        let o = rect.w * 0.26;
        for &(dx, dy) in pip_offsets(face) {
            let p = turned(c + vec2(dx, dy) * o);
            draw_circle(p.x, p.y, rect.w * 0.085, ink);
        }
        return;
    }
    let corners = match sides {
        8 => 4,
        12 => 5,
        _ => 6,
    };
    let r = 0.56 * rect.w;
    let at = |k: usize, n: usize, r: f32| {
        c + Vec2::from_angle(tilt - FRAC_PI_2 + k as f32 * TAU / n as f32) * r
    };
    let outline: Vec<Vec2> = (0..corners).map(|k| at(k, corners, r)).collect();
    fill_poly(
        &outline.iter().map(|&p| p + drop).collect::<Vec<_>>(),
        shadow_color,
    );
    fill_poly(&outline, face_color);
    let edge = faded(BRASS, alpha);
    stroke_poly(&outline, 1.5 * s, edge);
    let facet = faded(BRASS, 0.45 * alpha);
    match sides {
        8 => draw_line(
            outline[1].x,
            outline[1].y,
            outline[3].x,
            outline[3].y,
            1.0 * s,
            facet,
        ),
        20 => stroke_poly(&[0, 1, 2].map(|k| at(k, 3, 0.62 * r)), 1.0 * s, facet),
        _ => {}
    }
    let size = if sides == 20 { 0.36 } else { 0.46 } * rect.w;
    let text = face.to_string();
    let dims = measure_in(&fonts.numbers_bold, &text, size);
    draw_text_in(
        &fonts.numbers_bold,
        &text,
        c.x - dims.width / 2.0,
        c.y - dims.height / 2.0 + dims.offset_y,
        size,
        ink,
    );
}

/// The round's Destiny pool in gold, and how many the active explorer has used. Once they have
/// used their limit the unspent ones dim, since they cannot pick more.
fn draw_destiny(encounter: &Encounter, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let at = hud.destiny_label;
    let size = hud.text(12.0 * s);
    draw_text_in(&fonts.body_semibold, "DESTINY", at.x, at.y, size, GOLD);
    let (selected, at_limit) = match &encounter.phase {
        Phase::ExplorerActivation {
            selected_die,
            destiny_spent,
            ..
        } => {
            let keys = if hud.help.is_some() { ", keys 5-9" } else { "" };
            let used = format!("{destiny_spent}/{MAX_DESTINY_PER_TURN} used{keys}");
            let (right, size) = (hud.destiny_count_right, hud.text(13.0 * s));
            text_right(&fonts.numbers, &used, right, at.y, size, MUTED);
            let raised = selected_die.filter(|_| !hud.pays_in_hand());
            (raised, *destiny_spent >= MAX_DESTINY_PER_TURN)
        }
        _ => (None, false),
    };
    for (i, &rect) in hud.destiny.iter().enumerate() {
        let Some(d) = encounter.round.destiny.get(i) else {
            draw_socket(rect, s);
            continue;
        };
        let look = if d.spent {
            DieLook::Spent
        } else if selected == Some(DieRef::Destiny(i)) {
            DieLook::Selected(GOLD)
        } else if at_limit {
            DieLook::Barred
        } else {
            DieLook::Ready(GOLD)
        };
        draw_die(rect, d.value, look, s);
    }
}

/// The banner asking which die pays for the card-first pick, one button per die that can.
/// Without a line of its own it is a frame around the hand's dice, and the dice that cannot
/// pay are greyed.
fn draw_pay_banner(
    encounter: &Encounter,
    hud: &HudLayout,
    aim: Aim,
    pick: CardPick,
    fonts: &Fonts,
) {
    let (Some(b), Some(line)) = (hud.pay_banner(), pick.banner_line(encounter)) else {
        return;
    };
    let s = hud.scale;
    match b.line_y {
        Some(line_y) => {
            fill_round(moved(b.card, 0.0, 4.0 * s), 10.0 * s, SHADOW);
            fill_round(b.card, 10.0 * s, FELT_DARK);
            stroke_round(b.card, 10.0 * s, 2.0 * s, GOLD);
            let size = fitted(&fonts.display, &line, b.card.w - 24.0 * s, 17.0 * s);
            let cx = b.card.center().x;
            text_centered(&fonts.display, &line, cx, line_y, size, PARCHMENT);
        }
        None => {
            fill_round(b.card, 10.0 * s, faded(FELT, 0.75));
            stroke_round(b.card, 10.0 * s, 2.0 * s, GOLD);
            for &r in &b.dice {
                glow(r, 0.16 * r.w, GOLD, 5.0 * s);
                fill_round(grown(r, 2.0 * s), 0.16 * r.w + 2.0 * s, GOLD);
            }
        }
    }
    let Phase::ExplorerActivation { dice, .. } = &encounter.phase else {
        return;
    };
    for (i, (die, &rect)) in pick.paying(encounter).iter().zip(&b.dice).enumerate() {
        let (face, colour) = match *die {
            DieRef::Own(k) => (dice[k].value, PARCHMENT),
            DieRef::Destiny(k) => (encounter.round.destiny[k].value, GOLD),
        };
        let look = match aim == Aim::Hud(HudHit::PayDie(i)) {
            true => DieLook::Selected(colour),
            false => DieLook::Ready(colour),
        };
        draw_die(rect, face, look, s);
    }
}

fn draw_take_over_banner(b: TakeOverBanner, player: &str, lit: bool, fonts: &Fonts) {
    let s = b.scale;
    fill_round(moved(b.card, 0.0, 4.0 * s), 10.0 * s, SHADOW);
    fill_round(b.card, 10.0 * s, FELT_DARK);
    stroke_round(b.card, 10.0 * s, 2.0 * s, GOLD);
    let line = format!("{player} is away");
    let size = fitted(&fonts.display, &line, b.card.w - 24.0 * s, 17.0 * s);
    let cx = b.card.center().x;
    text_centered(&fonts.display, &line, cx, b.line_y, size, PARCHMENT);
    draw_button(b.button, "Take Over", lit, ButtonKind::Gold, fonts, s);
}

/// The shown explorer's one-use gear down the board's left edge, what the hovered piece does,
/// and over it the free action a piece has given them.
fn draw_gear(encounter: &Encounter, hud: &HudLayout, aim: Aim, pick: CardPick, fonts: &Fonts) {
    let s = hud.scale;
    if let (Some(r), Some(action)) = (hud.free_tile(), encounter.free_action()) {
        let lit = aim == Aim::Hud(HudHit::SkipFree);
        shadow(r, 6.0 * s, s);
        glow(r, 6.0 * s, GOLD, 10.0 * s);
        fill_round(r, 6.0 * s, if lit { PARCHMENT } else { GOLD });
        let line = match (hud.is_phone(), action) {
            (true, _) => action.name(),
            (false, FreeAction::Move) => "Free move: click a hex",
            (false, FreeAction::Attack) => "Free attack: click an enemy",
        };
        let skip = match hud.is_phone() {
            true => "tap here to skip it",
            false => "or click here to skip it",
        };
        draw_tile_lines(r, line, skip, INK, fonts, hud);
    }
    let Some(explorer) = encounter.shown_explorer() else {
        return;
    };
    let gear = encounter.one_use_gear(explorer.id);
    for (i, (&(gear, count), r)) in gear.iter().zip(hud.gear_tiles()).enumerate() {
        let state = gear_state(encounter, gear);
        let chosen = matches!(pick, CardPick::Gear { gear: g, .. } if g == gear);
        let hovered = [HudHit::Gear(i), HudHit::OpenGear(i)]
            .map(Aim::Hud)
            .contains(&aim);
        let (fill, edge, ink) = match state {
            _ if chosen => (FELT_LIGHT, GOLD, PARCHMENT),
            GearState::Readied => (GOLD, GOLD, INK),
            GearState::Ready { .. } | GearState::NeedsDie if hovered => {
                (FELT_LIGHT, GOLD, PARCHMENT)
            }
            GearState::Ready { .. } | GearState::NeedsDie => (FELT, BRASS, PARCHMENT),
            GearState::Waiting | GearState::TooLow => (FELT_DARK, EDGE, MUTED),
        };
        shadow(r, 6.0 * s, s);
        fill_round(r, 6.0 * s, faded(fill, 0.95));
        stroke_round(r, 6.0 * s, 1.5 * s, edge);
        let name = match count {
            1 => gear.name().to_string(),
            _ => format!("{} x{count}", gear.name()),
        };
        let under = match state {
            GearState::Readied if hud.is_phone() => "ready for next attack".to_string(),
            GearState::Readied => "readied for your next attack".to_string(),
            _ => format!("one use, {}", gear_cost(gear)),
        };
        draw_tile_lines(r, &name, &under, ink, fonts, hud);
        if hovered && !hud.is_phone() {
            draw_gear_rules(r, gear, fonts, s);
        }
    }
}

/// A tile's name over a smaller line.
fn draw_tile_lines(r: Rect, name: &str, under: &str, ink: Color, fonts: &Fonts, hud: &HudLayout) {
    let s = hud.scale;
    let x = r.x + 10.0 * s;
    let room = r.w - 20.0 * s;
    let size = fitted(&fonts.body_semibold, name, room, 15.0 * s);
    draw_text_in(&fonts.body_semibold, name, x, r.y + 17.0 * s, size, ink);
    let size = fitted(&fonts.body, under, room, hud.text(12.0 * s));
    draw_text_in(
        &fonts.body,
        under,
        x,
        r.y + 31.0 * s,
        size,
        faded(ink, 0.75),
    );
}

/// What `gear` does, on a card to the right of its tile.
fn draw_gear_rules(tile: Rect, gear: Gear, fonts: &Fonts, s: f32) {
    let w = 260.0 * s;
    let (rows, size) = fit_rows(&fonts.body, gear.rules(), w - 24.0 * s, 14.0 * s, 4);
    let h = rows.len() as f32 * 17.0 * s + 18.0 * s;
    let card = Rect::new(tile.right() + 8.0 * s, tile.y, w, h);
    shadow(card, 6.0 * s, s);
    fill_round(card, 6.0 * s, FELT_DARK);
    stroke_round(card, 6.0 * s, 1.0 * s, EDGE);
    for (k, row) in rows.iter().enumerate() {
        let y = card.y + (21.0 + 17.0 * k as f32) * s;
        draw_text_in(&fonts.body, row, card.x + 12.0 * s, y, size, PARCHMENT);
    }
}

/// What the `gear` tapped open on a phone does, over the hand where an ability card's rules go.
fn draw_gear_facts(room: Rect, gear: Gear, fonts: &Fonts, hud: &HudLayout) {
    let s = hud.scale;
    let face = draw_card_face(room, AbilityState::NoDieSelected, 9.0 * s, s);
    let inner = grown(face, -7.0 * s);
    let size = fitted(&fonts.display, gear.name(), inner.w, hud.text(13.0 * s));
    let mut y = inner.y + 0.8 * size;
    draw_text_in(&fonts.display, gear.name(), inner.x, y, size, INK);
    let step = 1.15 * hud.text(12.0 * s);
    let max_rows = ((inner.bottom() - y) / step) as usize;
    let text = hud.text(12.0 * s);
    let (rows, size) = fit_rows(&fonts.body, gear.rules(), inner.w, text, max_rows);
    for row in &rows {
        y += step;
        draw_text_in(&fonts.body, row, inner.x, y, size, INK);
    }
}

/// The outline of a banner with pointed ends.
fn banner_shape(r: Rect, point: f32) -> Vec<Vec2> {
    let cy = r.center().y;
    vec![
        vec2(r.x, cy),
        vec2(r.x + point, r.y),
        vec2(r.right() - point, r.y),
        vec2(r.right(), cy),
        vec2(r.right() - point, r.bottom()),
        vec2(r.x + point, r.bottom()),
    ]
}

fn draw_end_button(r: Rect, lit: bool, fonts: &Fonts, hud: &HudLayout) {
    let s = hud.scale;
    let point = 16.0 * s;
    fill_poly(
        &banner_shape(moved(r, 0.0, 4.0 * s), point),
        Color::new(0.0, 0.0, 0.0, 0.45),
    );
    if lit {
        for k in (1..=4).rev() {
            let by = 2.5 * s * k as f32;
            fill_poly(&banner_shape(grown(r, by), point + by), faded(GOLD, 0.1));
        }
    }
    fill_poly(&banner_shape(r, point), GOLD);
    let inner = grown(r, -2.5 * s);
    let fill = if lit {
        Color::new(0.62, 0.17, 0.14, 1.0)
    } else {
        Color::new(0.45, 0.12, 0.11, 1.0)
    };
    fill_poly(&banner_shape(inner, point - 1.5 * s), fill);
    stroke_poly(
        &banner_shape(grown(r, -6.0 * s), point - 4.0 * s),
        1.0 * s,
        faded(GOLD, 0.5),
    );
    let c = r.center();
    let label = "End Turn";
    let size = fitted(&fonts.display, label, r.w - 2.4 * point, 20.0 * s);
    let keys = hud.help.is_some();
    let baseline = if keys { 2.0 * s } else { 0.36 * size };
    text_centered(&fonts.display, label, c.x, c.y + baseline, size, PARCHMENT);
    if keys {
        text_centered(
            &fonts.body_semibold,
            "SPACE",
            c.x,
            c.y + 15.0 * s,
            10.0 * s,
            faded(GOLD, 0.85),
        );
    }
}

/// A plain sign in the End button's place: a small caption over a name.
fn draw_plaque(r: Rect, caption: &str, name: &str, color: Color, fonts: &Fonts, hud: &HudLayout) {
    let s = r.h / 50.0;
    fill_round(r, 6.0 * s, FELT_DARK);
    stroke_round(r, 6.0 * s, 1.0 * s, EDGE);
    let cx = r.center().x;
    text_centered(
        &fonts.body_semibold,
        caption,
        cx,
        r.y + 18.0 * s,
        hud.text(12.0 * s),
        MUTED,
    );
    let size = fitted(&fonts.display, name, r.w - 16.0 * s, 18.0 * s);
    text_centered(&fonts.display, name, cx, r.y + 39.0 * s, size, color);
}

/// What pays for an ability, written on its cost die.
fn cost_face(cost: Cost) -> Option<String> {
    match cost {
        Cost::AnyDie => Some("ANY".to_string()),
        Cost::AtLeast(min_die) => Some(format!("{min_die}+")),
        Cost::Six => None,
    }
}

/// The die in an ability card's corner showing what pays for it: "ANY", "4+", or a six.
fn draw_cost_die(at: Rect, cost: Cost, state: AbilityState, fonts: &Fonts, s: f32) {
    let (face, ink) = match state {
        AbilityState::TooLow => (CRIMSON, PARCHMENT),
        AbilityState::Ready | AbilityState::Chosen => (GOLD, INK),
        AbilityState::NoDieSelected | AbilityState::NoTarget | AbilityState::UsedUp => {
            (PARCHMENT, INK)
        }
    };
    let rad = 0.2 * at.w;
    shadow(at, rad, 0.5 * s);
    fill_round(grown(at, 1.5 * s), rad, INK);
    fill_round(at, rad, face);
    match cost_face(cost) {
        Some(text) => {
            let size = if text.len() > 2 { 11.0 * s } else { 15.0 * s };
            let size = fitted(&fonts.numbers_bold, &text, at.w - 4.0 * s, size);
            let baseline = at.center().y + 0.36 * size;
            text_centered(
                &fonts.numbers_bold,
                &text,
                at.center().x,
                baseline,
                size,
                ink,
            );
        }
        None => {
            let c = at.center();
            let o = at.w * 0.24;
            for (dx, dy) in [
                (-1.0, -1.0),
                (1.0, -1.0),
                (-1.0, 0.0),
                (1.0, 0.0),
                (-1.0, 1.0),
                (1.0, 1.0),
            ] {
                draw_circle(c.x + dx * o, c.y + dy * o, at.w * 0.08, ink);
            }
        }
    }
}

/// A parchment card with nothing on it, rimmed in gold when it can be played and brighter when
/// it is chosen. Returns the parchment inside the rim.
fn draw_card_face(r: Rect, state: AbilityState, spread: f32, s: f32) -> Rect {
    let chosen = state == AbilityState::Chosen;
    let lit = chosen || state == AbilityState::Ready;
    let rad = 7.0 * s;
    shadow(r, rad, s);
    if lit {
        glow(r, rad, GOLD, spread);
    }
    fill_round(r, rad, if lit { GOLD } else { BRASS });
    let rim = if chosen { 4.0 } else { 2.0 };
    let face = grown(r, -rim * s);
    fill_round(face, rad - 2.0 * s, PARCHMENT);
    face
}

/// Dims a card the die cannot pay for and greys one that is used up or has nothing in reach.
/// Returns the tag
/// that says so, with its fill and ink.
fn draw_card_shade(r: Rect, state: AbilityState, s: f32) -> Option<(&'static str, Color, Color)> {
    let rad = 7.0 * s;
    match state {
        AbilityState::TooLow => {
            fill_round(r, rad, faded(FELT_DARK, 0.38));
            None
        }
        AbilityState::NoTarget | AbilityState::UsedUp => {
            fill_round(r, rad, Color::new(0.35, 0.36, 0.40, 0.3));
            let tag = match state {
                AbilityState::UsedUp => "USED THIS ROUND",
                _ => "NO TARGET",
            };
            Some((tag, INK, PARCHMENT))
        }
        AbilityState::Chosen => Some(("CHOSEN", GOLD, INK)),
        AbilityState::NoDieSelected | AbilityState::Ready => None,
    }
}

/// One ability in the hand on a phone: the die that pays for it and its name, lit, dimmed and
/// tagged as its card would be.
fn draw_ability_plaque(r: Rect, f: &Facts, state: AbilityState, fonts: &Fonts, hud: &HudLayout) {
    let s = hud.scale;
    let face = draw_card_face(r, state, 9.0 * s, s);
    let die = 25.0 * s;
    let name = Rect::new(r.x + die + 11.0 * s, r.y, r.w - die - 16.0 * s, r.h);
    let size = 12.5 * s;
    // The space lets a long name such as Servo-stubber break after its hyphen.
    let breakable = f.name.replace('-', "- ");
    let (rows, fit) = fit_rows(&fonts.display, &breakable, name.w, size, 2);
    let step = fit * 1.1;
    let first = name.center().y - (rows.len() as f32 - 1.0) * step / 2.0 + 0.36 * fit;
    for (k, row) in rows.iter().enumerate() {
        let y = first + k as f32 * step;
        let row = row.replace("- ", "-");
        text_centered(&fonts.display, &row, name.center().x, y, fit, INK);
    }
    let tag = draw_card_shade(r, state, s);
    let at = Rect::new(r.x + 6.0 * s, face.center().y - die / 2.0, die, die);
    draw_cost_die(at, f.cost, state, fonts, s);
    if let Some((tag, fill, ink)) = tag {
        let size = hud.text(10.0 * s);
        let w = text_width_in(&fonts.body_bold, tag, size) + 12.0 * s;
        let pill = Rect::new(r.right() - 4.0 * s - w, r.y - 5.0 * s, w, 13.0 * s);
        fill_round(pill, 7.0 * s, fill);
        let baseline = pill.center().y + 0.36 * size;
        text_centered(&fonts.body_bold, tag, pill.center().x, baseline, size, ink);
    }
}

/// The rules of the ability card tapped open on a phone: what its card says under the name. A
/// wide `room` puts the notes beside the numbers, a tall one under them.
fn draw_ability_rules(room: Rect, f: &Facts, lit: bool, fonts: &Fonts, hud: &HudLayout) {
    let s = hud.scale;
    let state = match lit {
        true => AbilityState::Ready,
        false => AbilityState::NoDieSelected,
    };
    let face = draw_card_face(room, state, 9.0 * s, s);
    let inner = grown(face, -5.0 * s);
    let wide = inner.w > 1.8 * inner.h;
    let (numbers, mut notes) = match wide {
        true => {
            let w = 0.62 * inner.w;
            let x = inner.x + w + 6.0 * s;
            (
                Rect::new(inner.x, inner.y, w, inner.h),
                Rect::new(x, inner.y, inner.right() - x, inner.h),
            )
        }
        false => {
            let h = 66.0 * s;
            (
                Rect::new(inner.x, inner.y, inner.w, h),
                Rect::new(inner.x, inner.y + h, inner.w, inner.h - h),
            )
        }
    };
    let lines: Vec<(String, Color)> = match &f.effect {
        EffectFacts::Move { max_distance } => {
            let noun = if *max_distance == 1 { "hex" } else { "hexes" };
            let distance = max_distance.to_string();
            let spare = (inner.h - 70.0 * s).max(0.0) / 2.0;
            let words = ["up to", &distance, noun];
            draw_big_number(moved(inner, 0.0, spare), words, 1.0, fonts, s);
            Vec::new()
        }
        EffectFacts::Heal { wounds, reach } => {
            let noun = if *wounds == 1 { "wound" } else { "wounds" };
            let amount = format!("+{wounds}");
            draw_big_number(numbers, ["heal", &amount, noun], 0.9, fonts, s);
            vec![(heal_reach(*reach), INK)]
        }
        EffectFacts::Attack(a) => {
            draw_attack_bands(numbers, a, fonts, s, hud.min_text);
            let mut lines = Vec::new();
            if !a.volleys.is_empty() {
                // A row never breaks between a die and what it buys.
                lines.push((volley_line(&a.volleys).replace(": ", ":~"), INK));
            }
            if a.torrent {
                lines.push(("hits the whole hex".to_string(), CRIMSON));
            }
            if f.once_a_round {
                lines.push(("once a round".to_string(), INK));
            }
            let damage = format!("dmg {} / {} crit", a.hit_damage, a.crit_damage);
            lines.push((damage, INK));
            lines
        }
    };
    let font = &fonts.body_semibold;
    let size = hud.text(11.5 * s);
    let rows: Vec<(String, Color)> = (lines.into_iter())
        .flat_map(|(line, color)| {
            wrap(&line, notes.w, |t| text_width_in(font, t, size))
                .into_iter()
                .map(move |row| (row.trim().replace('~', " "), color))
        })
        .collect();
    let step = (size * 1.15).min(notes.h / rows.len().max(1) as f32);
    notes.y += (notes.h - rows.len() as f32 * step) / 2.0;
    for (k, (row, color)) in rows.iter().enumerate() {
        let baseline = notes.y + (k as f32 + 0.8) * step;
        text_centered(font, row, notes.center().x, baseline, size, *color);
    }
}

/// Whom a heal reaches, in words.
fn heal_reach(reach: HealReach) -> String {
    match reach {
        HealReach::SelfOnly => "on yourself".to_string(),
        HealReach::Friends { max_distance } => {
            format!("on you and explorers up to {} away", hexes(max_distance))
        }
    }
}

/// The line over the board's bottom edge saying what the next tap does.
fn draw_prompt(room: Rect, line: &str, hud: &HudLayout, fonts: &Fonts) {
    let s = hud.scale;
    let font = &fonts.body_semibold;
    let pad = 9.0 * s;
    let size = fitted(font, line, room.w - 2.0 * pad, hud.text(14.0 * s));
    let w = text_width_in(font, line, size) + 2.0 * pad;
    let r = Rect::new(room.x, room.y, w, room.h);
    fill_round(r, 5.0 * s, faded(FELT_DARK, 0.94));
    stroke_round(r, 5.0 * s, 1.0 * s, faded(GOLD, 0.7));
    let baseline = r.center().y + 0.36 * size;
    draw_text_in(font, line, r.x + pad, baseline, size, PARCHMENT);
}

/// One ability as a parchment card: its name, the die that pays for it, what it does, and
/// the key that picks it. Shared by the hand and the select screen. `state` lights a ready
/// card, lights a chosen one brighter and tags it, dims one the selected die cannot pay for,
/// and greys one with nothing in reach.
pub fn draw_ability_card(r: Rect, f: &Facts, state: AbilityState, fonts: &Fonts, s: f32) {
    let spread = match state {
        AbilityState::Chosen => 22.0,
        _ => 12.0,
    };
    let face = draw_card_face(r, state, spread * s, s);
    let pad = 7.0 * s;
    let inner_w = face.w - 2.0 * pad;
    let (rows, size) = fit_rows(&fonts.display, f.name, inner_w - 22.0 * s, 13.0 * s, 2);
    let cx = face.center().x + 9.0 * s;
    let first = if rows.len() > 1 {
        face.y + 18.0 * s
    } else {
        face.y + 24.0 * s
    };
    for (k, row) in rows.iter().enumerate() {
        text_centered(
            &fonts.display,
            row,
            cx,
            first + k as f32 * 14.0 * s,
            size,
            INK,
        );
    }
    let rule_y = face.y + 40.0 * s;
    draw_line(
        face.x + pad,
        rule_y,
        face.right() - pad,
        rule_y,
        1.0 * s,
        faded(INK, 0.35),
    );
    let body = Rect::new(
        face.x + pad,
        rule_y + 5.0 * s,
        inner_w,
        face.bottom() - rule_y - 30.0 * s,
    );
    match &f.effect {
        EffectFacts::Attack(a) => draw_attack_facts(body, a, fonts, s),
        EffectFacts::Move { max_distance } => {
            let noun = if *max_distance == 1 { "hex" } else { "hexes" };
            let distance = max_distance.to_string();
            draw_big_number(body, ["up to", &distance, noun], 1.0, fonts, s);
        }
        EffectFacts::Heal { wounds, reach } => {
            let noun = if *wounds == 1 { "wound" } else { "wounds" };
            let who = heal_reach(*reach);
            let amount = format!("+{wounds}");
            draw_big_number(body, ["heal", &amount, noun], 0.82, fonts, s);
            let (lines, size) = fit_rows(&fonts.body, &who, body.w, 12.0 * s, 2);
            for (k, line) in lines.iter().enumerate() {
                let y = body.bottom() - 2.0 * s - (lines.len() - 1 - k) as f32 * 13.0 * s;
                text_centered(&fonts.body, line, body.center().x, y, size, faded(INK, 0.8));
            }
        }
    }
    let foot = face.bottom() - 8.0 * s;
    if f.once_a_round {
        let (x, y) = (body.center().x, foot - 20.0 * s);
        text_centered(&fonts.body_semibold, "once a round", x, y, 11.0 * s, INK);
    }
    let cap = Rect::new(face.x + pad, foot - 13.0 * s, 17.0 * s, 17.0 * s);
    fill_round(cap, 3.0 * s, INK);
    text_centered(
        &fonts.body_bold,
        f.key,
        cap.center().x,
        foot,
        12.0 * s,
        PARCHMENT,
    );
    if let EffectFacts::Attack(a) = &f.effect {
        let damage = format!("dmg {} / {} crit", a.hit_damage, a.crit_damage);
        let size = fitted(
            &fonts.numbers_bold,
            &damage,
            inner_w - cap.w - 6.0 * s,
            13.0 * s,
        );
        text_right(
            &fonts.numbers_bold,
            &damage,
            face.right() - pad,
            foot,
            size,
            faded(INK, 0.85),
        );
    }
    if let Some((tag, fill, ink)) = draw_card_shade(r, state, s) {
        let size = 10.0 * s;
        let w = text_width_in(&fonts.body_bold, tag, size) + 12.0 * s;
        let pill = Rect::new(r.center().x - w / 2.0, r.y - 8.0 * s, w, 16.0 * s);
        fill_round(pill, 8.0 * s, fill);
        text_centered(
            &fonts.body_bold,
            tag,
            pill.center().x,
            pill.y + 11.5 * s,
            size,
            ink,
        );
    }
    let die = 24.0 * s;
    draw_cost_die(
        Rect::new(r.x - 6.0 * s, r.y - 6.0 * s, die, die),
        f.cost,
        state,
        fonts,
        s,
    );
}

/// A big number with a small word over it and one under it, as in "up to / 3 / hexes".
/// `scale` shrinks it to leave room under it.
fn draw_big_number(body: Rect, words: [&str; 3], scale: f32, fonts: &Fonts, s: f32) {
    let [over, number, under] = words;
    let cx = body.center().x;
    let muted = faded(INK, 0.7);
    let k = s * scale;
    text_centered(
        &fonts.body_semibold,
        over,
        cx,
        body.y + 14.0 * k,
        12.0 * s,
        muted,
    );
    text_centered(
        &fonts.numbers_bold,
        number,
        cx,
        body.y + 52.0 * k,
        44.0 * k,
        INK,
    );
    text_centered(
        &fonts.body_semibold,
        under,
        cx,
        body.y + 66.0 * k,
        13.0 * s,
        muted,
    );
}

/// An attack's range bands as a small table, each with its dice and its hit and crit chances,
/// then any extra attacks a high die buys and whether it attacks the whole hex.
fn draw_attack_facts(body: Rect, a: &AttackFacts, fonts: &Fonts, s: f32) {
    draw_attack_bands(body, a, fonts, s, 0.0);
    let mut y = body.y + 80.0 * s;
    if !a.volleys.is_empty() {
        let line = volley_line(&a.volleys);
        let (rows, size) = fit_rows(&fonts.body_semibold, &line, body.w, 11.0 * s, 2);
        for row in rows {
            text_centered(&fonts.body_semibold, &row, body.center().x, y, size, INK);
            y += 12.0 * s;
        }
    }
    if a.torrent {
        let tag = "attacks the whole hex";
        let size = fitted(&fonts.body_bold, tag, body.w - 22.0 * s, 10.5 * s);
        let w = text_width_in(&fonts.body_bold, tag, size) + 22.0 * s;
        let pill = Rect::new(body.center().x - w / 2.0, y - 10.0 * s, w, 14.0 * s);
        fill_round(pill, 7.0 * s, CRIMSON);
        let fx = pill.x + 8.0 * s;
        let fy = pill.center().y;
        draw_triangle(
            vec2(fx - 3.5 * s, fy + 4.0 * s),
            vec2(fx + 3.5 * s, fy + 4.0 * s),
            vec2(fx, fy - 5.0 * s),
            GOLD,
        );
        draw_text_in(
            &fonts.body_bold,
            tag,
            pill.x + 15.0 * s,
            pill.y + 10.5 * s,
            size,
            PARCHMENT,
        );
    }
}

/// The range bands of `draw_attack_facts`: 66 tall at scale 1, with no text under `min_text`.
fn draw_attack_bands(body: Rect, a: &AttackFacts, fonts: &Fonts, s: f32, min_text: f32) {
    let n = a.bands.len().max(1);
    let col = body.w / n as f32;
    let head = Rect::new(body.x, body.y, body.w, 15.0 * s);
    fill_round(head, 3.0 * s, INK);
    for (k, band) in a.bands.iter().enumerate() {
        let cx = body.x + (k as f32 + 0.5) * col;
        if k > 0 {
            let x = body.x + k as f32 * col;
            draw_line(
                x,
                head.bottom() + 2.0 * s,
                x,
                body.y + 70.0 * s,
                1.0 * s,
                faded(INK, 0.2),
            );
        }
        let distance = band.distance.split(' ').next().unwrap_or(&band.distance);
        text_centered(
            &fonts.body_bold,
            distance,
            cx,
            head.y + 11.5 * s,
            (11.0 * s).max(min_text),
            PARCHMENT,
        );
        let small = (11.0 * s).max(min_text);
        let Some(roll) = &band.roll else {
            text_centered(
                &fonts.body,
                "no attack",
                cx,
                body.y + 44.0 * s,
                small,
                faded(INK, 0.6),
            );
            continue;
        };
        let dice = dice_label(roll.dice, &fonts.body_semibold, col - 4.0 * s, small);
        text_centered(
            &fonts.body_semibold,
            &dice,
            cx,
            body.y + 28.0 * s,
            small,
            faded(INK, 0.7),
        );
        let hit = format!("{}%", roll.hit.percent());
        let size = fitted(&fonts.numbers_bold, &hit, col - 4.0 * s, 23.0 * s);
        text_centered(&fonts.numbers_bold, &hit, cx, body.y + 50.0 * s, size, INK);
        let crit = format!("{}% crit", roll.crit.percent());
        let small = (12.0 * s).max(min_text);
        let crit = if text_width_in(&fonts.numbers_bold, &crit, small) <= col - 2.0 * s {
            crit
        } else {
            format!("{}%", roll.crit.percent())
        };
        text_centered(
            &fonts.numbers_bold,
            &crit,
            cx,
            body.y + 64.0 * s,
            small,
            CRIMSON,
        );
    }
}

/// A band's dice, shortened when the column is narrow: "best of 2 d8", then "best 2 d8".
fn dice_label(dice: Dice, font: &Font, width: f32, size: f32) -> String {
    let faces = dice.die().faces();
    match dice {
        Dice::One(_) => format!("d{faces}"),
        Dice::BestOfTwo(_) => {
            let long = format!("best of 2 d{faces}");
            if text_width_in(font, &long, size) <= width {
                long
            } else {
                format!("best 2 d{faces}")
            }
        }
    }
}

/// The attacks each die buys, as in "4-5: 2 attacks, 6: 3".
fn volley_line(volleys: &[VolleyFacts]) -> String {
    let parts: Vec<String> = volleys
        .iter()
        .enumerate()
        .map(|(k, v)| {
            let dice = if v.min_die == v.max_die {
                v.min_die.to_string()
            } else {
                format!("{}-{}", v.min_die, v.max_die)
            };
            let attacks = if k == 0 {
                count(v.attacks, "attack")
            } else {
                v.attacks.to_string()
            };
            let reroll = if v.reroll_misses {
                " + re-roll a miss"
            } else {
                ""
            };
            format!("{dice}: {attacks}{reroll}")
        })
        .collect();
    parts.join(", ")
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

/// A small tag beside the cursor naming what a click there will do: the first row with the
/// odds, then the other abilities a held key would use instead.
pub fn draw_cursor_label(rows: &[String], cursor: Vec2, hud: &HudLayout, fonts: &Fonts) {
    let Some((first, others)) = rows.split_first() else {
        return;
    };
    let s = hud.scale;
    let (big, small) = (16.0 * s, 13.0 * s);
    let pad = 8.0 * s;
    let w = others
        .iter()
        .map(|r| text_width_in(&fonts.body, r, small))
        .fold(text_width_in(&fonts.body_semibold, first, big), f32::max)
        + 2.0 * pad;
    let h = 2.0 * pad + 14.0 * s + others.len() as f32 * 16.0 * s;
    let x = (cursor.x + 18.0 * s).min(hud.screen.x - w - 4.0 * s);
    let y = (cursor.y + 18.0 * s).min(hud.screen.y - h - 4.0 * s);
    let r = Rect::new(x, y, w, h);
    fill_round(r, 5.0 * s, faded(FELT_DARK, 0.94));
    stroke_round(r, 5.0 * s, 1.0 * s, faded(GOLD, 0.7));
    draw_text_in(
        &fonts.body_semibold,
        first,
        x + pad,
        y + pad + 12.0 * s,
        big,
        PARCHMENT,
    );
    for (k, row) in others.iter().enumerate() {
        let baseline = y + pad + 12.0 * s + (k + 1) as f32 * 16.0 * s;
        draw_text_in(&fonts.body, row, x + pad, baseline, small, MUTED);
    }
}

/// The outcome on a card over the board's centre, with what comes next, the button that opens the
/// stats and, for the host, a button for each step they can take.
fn draw_banner(play: &Play, hud: &HudLayout, fonts: &Fonts, hover: Option<EndInput>) {
    let encounter = &play.deal.encounter;
    let Some(outcome) = encounter.outcome() else {
        return;
    };
    let title = outcome_word(outcome);
    let color = match outcome {
        Ending::Victory => GOLD,
        Ending::Defeat => CRIMSON_TEXT,
    };
    let Banner {
        card,
        scale: s,
        steps,
        stats_button,
    } = hud.banner(play.steps());
    let centre = card.center();
    shadow(card, 10.0 * s, 2.0 * s);
    fill_round(card, 10.0 * s, faded(FELT_DARK, 0.95));
    stroke_round(card, 10.0 * s, 2.0 * s, GOLD);
    stroke_round(grown(card, -7.0 * s), 6.0 * s, 1.0 * s, faded(GOLD, 0.4));
    text_centered(
        &fonts.display,
        title,
        centre.x,
        card.y + 82.0 * s,
        58.0 * s,
        color,
    );
    draw_rule(vec2(centre.x, card.y + 104.0 * s), 120.0 * s, s, GOLD);
    let [summary, finds, next] = end_lines(play, outcome);
    text_centered(
        &fonts.body_semibold,
        &summary,
        centre.x,
        card.y + 138.0 * s,
        20.0 * s,
        PARCHMENT,
    );
    let size = fitted(&fonts.body_semibold, &finds, card.w - 32.0 * s, 16.0 * s);
    text_centered(
        &fonts.body_semibold,
        &finds,
        centre.x,
        card.y + 164.0 * s,
        size,
        GOLD,
    );
    text_centered(
        &fonts.body,
        &next,
        centre.x,
        card.y + 190.0 * s,
        16.0 * s,
        MUTED,
    );
    let button = |rect: Rect, key: &str, label: &str, lit: bool| match hud.help {
        Some(_) => draw_key_button(rect, key, label, lit, fonts, s),
        None => draw_button(rect, label, lit, ButtonKind::Plain, fonts, s),
    };
    let lit = hover == Some(EndInput::Toggle);
    button(stats_button, "Tab", "Encounter stats", lit);
    for (step, rect) in steps {
        let (key, label) = step_label(step);
        let lit = hover == Some(EndInput::Step(step));
        button(rect, key, label, lit);
    }
}

/// A plain button whose label follows the cap of the key that does the same.
fn draw_key_button(rect: Rect, key: &str, label: &str, lit: bool, fonts: &Fonts, s: f32) {
    draw_button(rect, "", lit, ButtonKind::Plain, fonts, s);
    let r = if lit {
        moved(rect, 0.0, -2.0 * s)
    } else {
        rect
    };
    let size = 18.0 * s;
    let cap_w = (text_width_in(&fonts.body_bold, key, 12.0 * s) + 10.0 * s).max(18.0 * s);
    let gap = 8.0 * s;
    let w = cap_w + gap + text_width_in(&fonts.display, label, size);
    let x = r.center().x - w / 2.0;
    let baseline = r.center().y + 0.36 * size;
    key_cap(key, x, baseline, fonts, s);
    draw_text_in(
        &fonts.display,
        label,
        x + cap_w + gap,
        baseline,
        size,
        PARCHMENT,
    );
}

/// One column of the stats tables: its heading and the count it shows for a kind of unit.
/// `explorers_only` columns are blank on enemy rows.
struct StatsColumn {
    heading: &'static str,
    count: fn(&KindTally) -> u32,
    explorers_only: bool,
}

const fn column(heading: &'static str, count: fn(&KindTally) -> u32) -> StatsColumn {
    StatsColumn {
        heading,
        count,
        explorers_only: false,
    }
}

const STATS_COLUMNS: [StatsColumn; STATS_COUNTS] = [
    column("Turns", |k| k.activations),
    column("Hits", |k| k.attacks.hits),
    column("Crits", |k| k.attacks.crits),
    column("Misses", |k| k.attacks.misses),
    column("Wounds dealt", |k| k.wounds_dealt + k.grievous_wounds_dealt),
    column("Wounds taken", |k| k.wounds_taken + k.grievous_wounds_taken),
    column("Kills", |k| k.kills),
    column("Times destroyed", |k| k.times_destroyed),
    column("Wounds healed", |k| k.wounds_healed_given),
    StatsColumn {
        heading: "Destiny dice used",
        count: |k| k.destiny_dice_spent,
        explorers_only: true,
    },
];

/// The finished encounter's stats on a parchment card: a tab per page, the page's Destiny dice
/// and threat, then a row per explorer and a row per enemy card. `scroll` moves all but the
/// title and the pages up, and drawing keeps it on the card.
fn draw_stats(
    finished: &Finished,
    page: StatsPage,
    hud: &HudLayout,
    art: &Art,
    fonts: &Fonts,
    hover: Option<EndInput>,
    scroll: &mut f32,
) {
    let mut layout = hud.stats_view(finished);
    *scroll = scroll.clamp(0.0, layout.max_scroll);
    let (card, u) = (layout.card, layout.scale);
    if hud.is_phone() {
        let (bar, screen) = (hud.top_bar, hud.screen);
        draw_rectangle(0.0, bar.bottom(), screen.x, screen.y, FELT_DARK);
        draw_rectangle(bar.right(), 0.0, screen.x, bar.bottom(), FELT_DARK);
    }
    CardPen::new(card, u, fonts);
    draw_stats_head(finished, page, &layout, hud, fonts, hover);
    let body = layout.facts.y;
    let tables = [&mut layout.explorers, &mut layout.enemies];
    let parts = tables
        .into_iter()
        .flat_map(|t| t.rows.iter_mut().chain([&mut t.head]));
    for r in parts.chain([&mut layout.facts]) {
        r.y -= *scroll;
    }
    let tally = page.tally(&finished.summary);
    if layout.facts.bottom() > body {
        draw_stats_facts(finished, page, tally, &layout, hud, fonts);
    }
    let explorers: Vec<&str> = finished.party.iter().map(String::as_str).collect();
    let enemies = finished.enemy_kinds();
    if layout.upright {
        draw_upright_stats(&layout, &explorers, &enemies, tally, art, fonts, hud);
    } else {
        draw_stats_table(true, &explorers, tally, body, &layout, fonts, hud);
        draw_stats_table(false, &enemies, tally, body, &layout, fonts, hud);
    }
    if layout.max_scroll > 0.0 {
        // Covers what scrolled up past the title, then writes the title again.
        let (x, y) = (card.x + 2.0 * u, card.y + 10.0 * u);
        draw_rectangle(x, y, card.w - 4.0 * u, body - y, PARCHMENT);
        let bottom = hud.screen.y;
        let track = Rect::new(card.right() - 6.0 * u, body, 3.0, bottom - body - 6.0 * u);
        let total = bottom - body + layout.max_scroll;
        draw_scroll_bar(track, *scroll / total, (bottom - body) / total);
        draw_stats_head(finished, page, &layout, hud, fonts, hover);
    }
}

/// The top of the stats card: the outcome, the close button and the pages to choose from.
fn draw_stats_head(
    finished: &Finished,
    page: StatsPage,
    layout: &StatsLayout,
    hud: &HudLayout,
    fonts: &Fonts,
    hover: Option<EndInput>,
) {
    let u = layout.scale;
    let (title, color) = match finished.outcome {
        Ending::Victory => ("Victory", INK),
        Ending::Defeat => ("Defeat", CRIMSON),
    };
    let (x, baseline) = (layout.facts.x, layout.close.center().y + 10.0 * u);
    if let Some(arrows) = layout.arrows {
        draw_page_steps(arrows, page, finished.summary.rounds.len(), fonts, hud);
    }
    draw_text_in(&fonts.display, title, x, baseline, 30.0 * u, color);
    let after = x + text_width_in(&fonts.display, title, 30.0 * u) + 14.0 * u;
    draw_text_in(
        &fonts.body_semibold,
        "Encounter stats",
        after,
        baseline,
        19.0 * u,
        DIM_INK,
    );

    let lit = hover == Some(EndInput::Close);
    let close = if lit {
        moved(layout.close, 0.0, -2.0 * u)
    } else {
        layout.close
    };
    fill_round(close, 6.0 * u, if lit { INK } else { faded(INK, 0.85) });
    let size = if hud.is_phone() { 20.0 } else { 16.0 } * u;
    let baseline = close.center().y + 0.36 * size;
    if hud.help.is_some() {
        let cap_w = (text_width_in(&fonts.body_bold, "Esc", 12.0 * u) + 10.0 * u).max(18.0 * u);
        let w = cap_w + 8.0 * u + text_width_in(&fonts.display, "Close", size);
        let cap_x = close.center().x - w / 2.0;
        key_cap("Esc", cap_x, close.center().y + 5.0 * u, fonts, u);
        let x = cap_x + cap_w + 8.0 * u;
        draw_text_in(&fonts.display, "Close", x, baseline, size, PARCHMENT);
    } else {
        let (font, x) = (&fonts.display, close.center().x);
        text_centered(font, "Close", x, baseline, size, PARCHMENT);
    }

    for &(tab, r) in &layout.tabs {
        draw_stats_tab(
            tab,
            r,
            tab == page,
            hover == Some(EndInput::Show(tab)),
            fonts,
            u,
        );
    }
}

/// The page shown, between arrows to the page before and after. The arrow that would leave the
/// last page is faint.
fn draw_page_steps(
    [before, after]: [Rect; 2],
    page: StatsPage,
    rounds: usize,
    fonts: &Fonts,
    hud: &HudLayout,
) {
    let s = hud.scale;
    let view = EndView::Stats(page);
    for (r, input, way) in [
        (before, EndInput::Previous, -1.0),
        (after, EndInput::Next, 1.0),
    ] {
        let ink = match view.after(input, rounds) == view {
            true => faded(INK, 0.2),
            false => INK,
        };
        fill_round(r, 5.0 * s, faded(INK, 0.07));
        stroke_round(r, 5.0 * s, 1.0 * s, faded(ink, 0.6 * ink.a));
        let (c, d) = (r.center(), 7.0 * s);
        let tip = c + vec2(way * 0.6 * d, 0.0);
        for dy in [-d, d] {
            let tail = c + vec2(-way * 0.5 * d, dy);
            draw_line(tip.x, tip.y, tail.x, tail.y, 2.5 * s, ink);
        }
    }
    let label = stats_page_name(page);
    let size = 15.0 * s;
    let x = (before.right() + after.x) / 2.0;
    let y = before.center().y + 0.36 * size;
    text_centered(&fonts.body_semibold, &label, x, y, size, INK);
}

/// The page's Destiny dice and threat: along one line, or two to a line over an upright table.
fn draw_stats_facts(
    finished: &Finished,
    page: StatsPage,
    tally: &Tally,
    layout: &StatsLayout,
    hud: &HudLayout,
    fonts: &Fonts,
) {
    let u = layout.scale;
    let rounds = finished.summary.rounds.len();
    let mut facts = vec![
        (tally.destiny_dice_rolled, "Destiny dice rolled"),
        (tally.destiny_dice_spent, "Destiny dice spent"),
        (u32::from(tally.threat_at_end), "Threat at the end"),
    ];
    if page == StatsPage::Total {
        facts.insert(0, (rounds as u32, "Rounds"));
    }
    let room = layout.facts;
    let small = hud.text(16.0 * u);
    let mut x = room.x;
    let mut baseline = room.y + 26.0 * u;
    for (i, (n, what)) in facts.into_iter().enumerate() {
        if layout.upright {
            x = room.x + (i % 2) as f32 * 0.5 * room.w;
            baseline = room.y + (26.0 + (i / 2) as f32 * 31.0) * u;
        }
        let n = n.to_string();
        let big = 28.0 * u;
        draw_text_in(&fonts.numbers_bold, &n, x, baseline, big, INK);
        x += text_width_in(&fonts.numbers_bold, &n, big) + 6.0 * u;
        draw_text_in(&fonts.body, what, x, baseline, small, DIM_INK);
        x += text_width_in(&fonts.body, what, small) + 28.0 * u;
    }
}

/// The roster's explorer or enemy called `name`.
fn kind_named(name: &str) -> Option<Kind> {
    let explorers = ROSTER.characters().iter().map(Kind::Character);
    let enemies = (ENEMIES.iter()).filter_map(|e| CARDS.by_label(e.label).map(Kind::Enemy));
    explorers.chain(enemies).find(|&k| stats(k).name == name)
}

/// A count as the stats tables write it. Zero is faint so the rest stand out.
fn stats_count(column: &StatsColumn, explorer: bool, kind: &KindTally) -> (String, Color) {
    match (column.explorers_only && !explorer, (column.count)(kind)) {
        (true, _) => ("-".to_string(), RULE_INK),
        (false, 0) => ("0".to_string(), RULE_INK),
        (false, n) => (n.to_string(), INK),
    }
}

/// One table with a column per kind of unit, explorers then enemies, headed by its portrait,
/// and a row per count.
fn draw_upright_stats(
    layout: &StatsLayout,
    explorers: &[&str],
    enemies: &[&str],
    tally: &Tally,
    art: &Art,
    fonts: &Fonts,
    hud: &HudLayout,
) {
    let s = hud.scale;
    let names = layout.explorers.head;
    let right = layout.facts.right();
    let faces_h = STATS_FACES * s;
    let row_h = (names.h - faces_h) / STATS_COLUMNS.len() as f32;
    let middle = |i: usize| names.y + faces_h + (i as f32 + 0.5) * row_h;
    let font = &fonts.body_semibold;
    for (i, column) in STATS_COLUMNS.iter().enumerate() {
        let y = middle(i);
        if i % 2 == 0 {
            let top = y - row_h / 2.0;
            draw_rectangle(names.x, top, right - names.x, row_h, faded(INK, 0.06));
        }
        let size = fitted(font, column.heading, names.w, hud.text(13.0 * s));
        draw_text_in(
            font,
            column.heading,
            names.x + 4.0 * s,
            y + 0.36 * size,
            size,
            INK,
        );
    }
    let units = (layout
        .explorers
        .rows
        .iter()
        .zip(explorers)
        .map(|u| (u, true)))
    .chain(layout.enemies.rows.iter().zip(enemies).map(|u| (u, false)));
    for ((r, &name), explorer) in units {
        let x = r.center().x;
        if let Some(kind) = kind_named(name) {
            let w = (r.w - 4.0 * s).min(36.0 * s);
            let face = Rect::new(x - w / 2.0, r.y, w, w);
            draw_rectangle(face.x, face.y, face.w, face.h, FELT);
            draw_portrait(face, kind, art, 1.0);
            draw_rectangle_lines(face.x, face.y, face.w, face.h, 3.0 * s, kind_color(kind));
            let size = hud.text(12.0 * s);
            let y = face.bottom() + 13.0 * s;
            text_centered(font, stats(kind).label, x, y, size, INK);
        }
        let counts = tally.units.get(name).cloned().unwrap_or_default();
        for (i, column) in STATS_COLUMNS.iter().enumerate() {
            let (text, color) = stats_count(column, explorer, &counts);
            let size = 16.0 * s;
            let y = middle(i) + 0.36 * size;
            text_centered(&fonts.numbers_bold, &text, x, y, size, color);
        }
    }
    let x = layout.enemies.head.x - 3.0 * s;
    draw_line(x, names.y, x, names.bottom(), 1.0, RULE_INK);
}

fn stats_page_name(page: StatsPage) -> String {
    match page {
        StatsPage::Total => "Whole encounter".to_string(),
        StatsPage::Round(i) => format!("Round {}", i + 1),
    }
}

/// A page tab: ink when it is the page shown, else faint and darker under the mouse.
/// A round tab too narrow for "Round n" shows only n.
fn draw_stats_tab(page: StatsPage, r: Rect, on: bool, lit: bool, fonts: &Fonts, u: f32) {
    let fill = match (on, lit) {
        (true, _) => INK,
        (false, true) => faded(INK, 0.18),
        (false, false) => faded(INK, 0.07),
    };
    fill_round(r, 4.0 * u, fill);
    stroke_round(r, 4.0 * u, 1.0 * u, if on { INK } else { RULE_INK });
    let (font, size) = (&fonts.body_semibold, 15.0 * u);
    let long = stats_page_name(page);
    let label = match page {
        StatsPage::Round(i) if text_width_in(font, &long, size) + 10.0 * u > r.w => {
            (i + 1).to_string()
        }
        _ => long,
    };
    let size = fitted(font, &label, r.w - 6.0 * u, size);
    let text = if on { PARCHMENT } else { INK };
    let baseline = r.center().y + 0.36 * size;
    text_centered(font, &label, r.center().x, baseline, size, text);
}

/// The table of `explorers`, or of enemies: an ink heading row, then a row per kind of unit
/// with a count per column. Nothing wholly above `top` is drawn.
fn draw_stats_table(
    explorers: bool,
    names: &[&str],
    tally: &Tally,
    top: f32,
    layout: &StatsLayout,
    fonts: &Fonts,
    hud: &HudLayout,
) {
    let u = layout.scale;
    let (table, first) = match explorers {
        true => (&layout.explorers, "Explorers"),
        false => (&layout.enemies, "Enemies"),
    };
    let head = table.head;
    let widths = column_widths(head.w, layout.name_w, STATS_COLUMNS.len() + 1);
    let (font, head_size, pad) = (&fonts.body_semibold, hud.text(14.0 * u), 6.0 * u);
    let shown = head.bottom() > top;
    if shown {
        fill_round(head, 3.0 * u, INK);
    }
    let heads = std::iter::once(first)
        .chain(STATS_COLUMNS.iter().map(|c| c.heading))
        .filter(|_| shown);
    let mut x = head.x;
    for (k, (heading, &w)) in heads.zip(&widths).enumerate() {
        let lines = wrap(heading, w - 2.0 * pad, |t| {
            text_width_in(font, t, head_size)
        });
        let step = head_size * 1.1;
        let first_line = head.center().y - (lines.len() as f32 - 1.0) * step / 2.0;
        for (j, line) in lines.iter().enumerate() {
            let baseline = first_line + j as f32 * step + 0.36 * head_size;
            match k {
                0 => draw_text_in(font, line.trim(), x + pad, baseline, head_size, PARCHMENT),
                _ => text_centered(
                    font,
                    line.trim(),
                    x + w / 2.0,
                    baseline,
                    head_size,
                    PARCHMENT,
                ),
            }
        }
        x += w;
    }
    for (i, (row, name)) in table.rows.iter().zip(names).enumerate() {
        if row.bottom() <= top {
            continue;
        }
        if i % 2 == 1 {
            draw_rectangle(row.x, row.y, row.w, row.h, faded(INK, 0.06));
        }
        let size = fitted(font, name, widths[0] - 2.0 * pad, 18.0 * u);
        let baseline = row.center().y + 0.36 * size;
        draw_text_in(font, name, row.x + pad, baseline, size, INK);
        let kind = tally.units.get(*name).cloned().unwrap_or_default();
        let mut x = row.x + widths[0];
        for (column, &w) in STATS_COLUMNS.iter().zip(&widths[1..]) {
            let (text, color) = stats_count(column, explorers, &kind);
            let size = 20.0 * u;
            let baseline = row.center().y + 0.36 * size;
            text_centered(
                &fonts.numbers_bold,
                &text,
                x + w / 2.0,
                baseline,
                size,
                color,
            );
            x += w;
        }
        draw_line(
            row.x,
            row.bottom(),
            row.right(),
            row.bottom(),
            1.0,
            RULE_INK,
        );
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

/// The void and the fortress behind every menu screen, turning slowly.
pub fn draw_backdrop(scenery: &Scenery, screen: Vec2, time: f64) {
    let canvas = Canvas {
        size: screen,
        stage: Rect::new(0.0, 0.0, screen.x, screen.y),
    };
    let framing = Framing {
        centre: Vec3::ZERO,
        radius: 10.0,
        half_extents: Vec2::splat(5.0),
    };
    let yaw = 0.18 * (time * 0.025).sin() as f32;
    let view = OrbitCamera::posed(yaw, 0.32, 1.0).view(&framing, canvas);
    scenery.sky.draw(&view);
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonKind {
    Plain,
    /// The screen's main action, in gold.
    Gold,
    /// Shown but not usable yet.
    Off,
}

fn draw_button(rect: Rect, label: &str, hovered: bool, kind: ButtonKind, fonts: &Fonts, s: f32) {
    let lift = hovered && kind != ButtonKind::Off;
    let r = if lift {
        moved(rect, 0.0, -2.0 * s)
    } else {
        rect
    };
    let rad = 6.0 * s;
    shadow(r, rad, if lift { 1.5 * s } else { s });
    let (fill, edge, text) = match (kind, lift) {
        (ButtonKind::Gold, _) => (GOLD, GOLD, INK),
        (ButtonKind::Plain, true) => (FELT_LIGHT, GOLD, PARCHMENT),
        (ButtonKind::Plain, false) => (faded(FELT, 0.95), EDGE, PARCHMENT),
        (ButtonKind::Off, _) => (faded(FELT, 0.8), faded(EDGE, 0.6), faded(MUTED, 0.6)),
    };
    if kind == ButtonKind::Gold {
        glow(r, rad, GOLD, if lift { 12.0 * s } else { 7.0 * s });
    }
    fill_round(r, rad, fill);
    if kind == ButtonKind::Gold {
        let sheen = Rect::new(r.x, r.y, r.w, r.h * 0.45);
        fill_round(
            sheen,
            rad,
            Color::new(1.0, 1.0, 1.0, if lift { 0.22 } else { 0.12 }),
        );
    }
    stroke_round(r, rad, 1.5 * s, edge);
    let size = fitted(&fonts.display, label, r.w - 16.0 * s, 20.0 * s);
    text_centered(
        &fonts.display,
        label,
        r.center().x,
        r.center().y + 0.36 * size,
        size,
        text,
    );
}

/// A box to type in; `placeholder` shows dimmed while it is empty.
fn draw_text_box(rect: Rect, text: &str, placeholder: &str, focused: bool, fonts: &Fonts, s: f32) {
    let rad = 5.0 * s;
    fill_round(rect, rad, faded(FELT_DARK, 0.92));
    stroke_round(rect, rad, 1.5 * s, if focused { GOLD } else { EDGE });
    let size = 19.0 * s;
    let x = rect.x + 12.0 * s;
    let baseline = rect.center().y + 0.36 * size;
    draw_text_in(&fonts.body, text, x, baseline, size, PARCHMENT);
    if text.is_empty() {
        let hint = x + 6.0 * s;
        draw_text_in(
            &fonts.body,
            placeholder,
            hint,
            baseline,
            size,
            faded(MUTED, 0.6),
        );
    }
    if focused {
        let end = x + text_width_in(&fonts.body, text, size) + 2.0 * s;
        draw_rectangle(
            end,
            rect.center().y - 0.42 * size,
            2.0 * s,
            0.84 * size,
            GOLD,
        );
    }
}

/// A message in a crimson pill, centred on `at`.
fn draw_notice(text: &str, at: Vec2, fonts: &Fonts, s: f32) {
    let size = 16.0 * s;
    let w = text_width_in(&fonts.body_semibold, text, size) + 28.0 * s;
    let pill = Rect::new(at.x - w / 2.0, at.y - 16.0 * s, w, 30.0 * s);
    fill_round(pill, 15.0 * s, CRIMSON);
    stroke_round(pill, 15.0 * s, 1.0 * s, faded(PARCHMENT, 0.35));
    text_centered(
        &fonts.body_semibold,
        text,
        at.x,
        at.y + 5.0 * s,
        size,
        PARCHMENT,
    );
}

/// A rule with a diamond at each end, centred on `at`.
fn draw_rule(at: Vec2, half: f32, s: f32, color: Color) {
    draw_line(at.x - half, at.y, at.x + half, at.y, 1.5 * s, color);
    for dx in [-half - 6.0 * s, half + 6.0 * s] {
        let p = vec2(at.x + dx, at.y);
        let d = 4.0 * s;
        fill_poly(
            &[
                p + vec2(-d, 0.0),
                p + vec2(0.0, -d),
                p + vec2(d, 0.0),
                p + vec2(0.0, d),
            ],
            color,
        );
    }
}

pub fn draw_menu(menu: &Menu, layout: &MenuLayout, hover: Option<MenuHit>, fonts: &Fonts) {
    let s = layout.scale;
    let t = layout.title;
    text_centered(&fonts.display, "HEX CRAWLER", t.x, t.y, 76.0 * s, PARCHMENT);
    draw_rule(vec2(t.x, t.y + 22.0 * s), 170.0 * s, s, GOLD);
    let sub = layout.subtitle;
    let line = "Into the Blackstone Fortress";
    text_centered(
        &fonts.body_semibold,
        line,
        sub.x,
        sub.y,
        19.0 * s,
        faded(GOLD, 0.9),
    );
    let lit = |hit: MenuHit| hover == Some(hit);
    let focus = menu.focus();
    draw_button(
        layout.alone,
        "Play Solo",
        lit(MenuHit::Alone),
        ButtonKind::Plain,
        fonts,
        s,
    );
    draw_button(
        layout.host,
        "Host a Table",
        lit(MenuHit::Host),
        ButtonKind::Plain,
        fonts,
        s,
    );
    match layout.join {
        JoinRow::Button(r) => draw_button(
            r,
            "Join a Table",
            lit(MenuHit::Join),
            ButtonKind::Plain,
            fonts,
            s,
        ),
        JoinRow::Code { code_box, connect } => {
            let hint = "room code";
            let focused = focus == Field::Code;
            draw_text_box(code_box, menu.code(), hint, focused, fonts, s);
            draw_button(
                connect,
                "Connect",
                lit(MenuHit::Connect),
                ButtonKind::Gold,
                fonts,
                s,
            );
        }
    }
    let caption_y = layout.random_party.y - 12.0 * s;
    let caption = "PARTY";
    text_centered(
        &fonts.body_semibold,
        caption,
        t.x,
        caption_y,
        12.0 * s,
        MUTED,
    );
    for (rect, mode, name, what) in [
        (
            layout.random_party,
            PartyMode::Random,
            "Random party",
            "Dealt to you",
        ),
        (
            layout.choose_party,
            PartyMode::Choose,
            "Choose party",
            "Pick four explorers",
        ),
    ] {
        let on = menu.party_mode() == mode;
        let hovered = lit(MenuHit::Party(mode));
        let r = if hovered && !on {
            moved(rect, 0.0, -2.0 * s)
        } else {
            rect
        };
        shadow(r, 6.0 * s, s);
        if on {
            glow(r, 6.0 * s, GOLD, 6.0 * s);
        }
        fill_round(r, 6.0 * s, if on { FELT_LIGHT } else { faded(FELT, 0.92) });
        let edge = if on {
            GOLD
        } else if hovered {
            faded(GOLD, 0.6)
        } else {
            EDGE
        };
        stroke_round(r, 6.0 * s, if on { 2.0 * s } else { 1.0 * s }, edge);
        let color = if on { PARCHMENT } else { MUTED };
        text_centered(
            &fonts.display,
            name,
            r.center().x,
            r.y + 27.0 * s,
            16.0 * s,
            color,
        );
        text_centered(
            &fonts.body,
            what,
            r.center().x,
            r.y + 47.0 * s,
            13.0 * s,
            faded(color, 0.8),
        );
    }
    if let Some(notice) = menu.notice() {
        draw_notice(notice, layout.notice, fonts, s);
    }
    let at = layout.name_label;
    let label_y = layout.name_box.center().y + 6.0 * s;
    draw_text_in(
        &fonts.body_semibold,
        "Playing as",
        at.x,
        label_y,
        16.0 * s,
        MUTED,
    );
    draw_text_box(
        layout.name_box,
        menu.name(),
        "your name",
        focus == Field::Name,
        fonts,
        s,
    );
    let help = "Tab switches boxes, Ctrl+V pastes, Esc closes Join.";
    text_centered(
        &fonts.body,
        help,
        layout.help.x,
        layout.help.y,
        13.0 * s,
        faded(MUTED, 0.8),
    );
}

/// How far a Move ability takes the explorer, for the select card's stats line.
fn move_distance(c: &Character) -> Option<u32> {
    c.loadout.facts().into_iter().find_map(|f| match f.effect {
        EffectFacts::Move { max_distance } => Some(max_distance),
        _ => None,
    })
}

/// The character select screen: a tall card per explorer, gold framed and numbered once
/// picked, the party's seats, the shown explorer's ability cards, and the buttons. `hover` is
/// what the mouse is over.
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
    let t = layout.title;
    draw_text_in(
        &fonts.display,
        "Choose your party",
        t.x,
        t.y,
        34.0 * s,
        PARCHMENT,
    );
    let sub = format!("Pick {PARTY_SIZE} explorers. Click a picked one to drop it.");
    draw_text_in(
        &fonts.body,
        &sub,
        layout.subtitle.x,
        layout.subtitle.y,
        16.0 * s,
        MUTED,
    );
    let picked = pick.picked();
    for (i, (c, &tile)) in roster.iter().zip(&layout.tiles).enumerate() {
        let seat = picked.iter().position(|p| *p == c);
        let hovered = hover == Some(SelectHit::Explorer(i));
        let r = if hovered {
            moved(tile, 0.0, -8.0 * s)
        } else {
            tile
        };
        let rad = 7.0 * s;
        shadow(r, rad, if hovered { 2.0 * s } else { s });
        if seat.is_some() {
            glow(r, rad, GOLD, 8.0 * s);
        }
        fill_round(
            r,
            rad,
            if seat.is_some() {
                GOLD
            } else if hovered {
                faded(GOLD, 0.6)
            } else {
                BRASS
            },
        );
        let face = grown(r, -3.0 * s);
        fill_round(face, rad - 2.0 * s, FELT);
        let pic = Rect::new(
            face.x + 4.0 * s,
            face.y + 4.0 * s,
            face.w - 8.0 * s,
            face.w - 8.0 * s,
        );
        match art.portraits.get(c.label) {
            Some(tex) => draw_texture_ex(
                tex,
                pic.x,
                pic.y,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(pic.size()),
                    ..Default::default()
                },
            ),
            None => draw_rectangle(pic.x, pic.y, pic.w, pic.h, kind_color(Kind::Character(c))),
        }
        let (rows, size) = fit_rows(&fonts.display, c.name, face.w - 8.0 * s, 14.0 * s, 2);
        let mut y = pic.bottom() + 20.0 * s;
        for row in &rows {
            text_centered(&fonts.display, row, face.center().x, y, size, PARCHMENT);
            y += 16.0 * s;
        }
        let dice = format!("{} dice", c.action_dice);
        let moves = move_distance(c).map(|d| format!("move {d}"));
        let stats_line = std::iter::once(dice)
            .chain(moves)
            .collect::<Vec<_>>()
            .join("  |  ");
        let stats_y = face.bottom() - 10.0 * s;
        text_centered(
            &fonts.numbers_bold,
            &stats_line,
            face.center().x,
            stats_y,
            15.0 * s,
            GOLD,
        );
        if let Some(seat) = seat {
            let c = vec2(r.x + 6.0 * s, r.y + 6.0 * s);
            draw_circle(c.x, c.y + 2.0 * s, 15.0 * s, Color::new(0.0, 0.0, 0.0, 0.5));
            draw_circle(c.x, c.y, 15.0 * s, INK);
            draw_circle(c.x, c.y, 13.0 * s, GOLD);
            let n = (seat + 1).to_string();
            text_centered(&fonts.numbers_bold, &n, c.x, c.y + 7.0 * s, 20.0 * s, INK);
        }
    }
    for (i, seat) in layout.seats.iter().enumerate() {
        let filled = picked.get(i);
        fill_round(
            *seat,
            6.0 * s,
            faded(FELT_DARK, if filled.is_some() { 0.92 } else { 0.6 }),
        );
        stroke_round(
            *seat,
            6.0 * s,
            1.0 * s,
            if filled.is_some() {
                faded(GOLD, 0.8)
            } else {
                EDGE
            },
        );
        let n = (i + 1).to_string();
        let number_x = seat.x + 18.0 * s;
        let mid = seat.center().y;
        text_centered(
            &fonts.numbers_bold,
            &n,
            number_x,
            mid + 8.0 * s,
            24.0 * s,
            faded(GOLD, if filled.is_some() { 1.0 } else { 0.4 }),
        );
        let pic = Rect::new(
            seat.x + 34.0 * s,
            seat.y + 6.0 * s,
            seat.h - 12.0 * s,
            seat.h - 12.0 * s,
        );
        match filled {
            Some(c) => {
                match art.portraits.get(c.label) {
                    Some(tex) => portrait_disc(pic.center(), pic.w / 2.0, tex),
                    None => draw_circle(
                        pic.center().x,
                        pic.center().y,
                        pic.w / 2.0,
                        kind_color(Kind::Character(c)),
                    ),
                }
                let x = pic.right() + 10.0 * s;
                let size = fitted(&fonts.display, c.name, seat.right() - x - 8.0 * s, 16.0 * s);
                draw_text_in(&fonts.display, c.name, x, mid + 6.0 * s, size, PARCHMENT);
            }
            None => {
                draw_circle_lines(pic.center().x, pic.center().y, pic.w / 2.0, 1.0 * s, EDGE);
                let x = pic.right() + 10.0 * s;
                draw_text_in(
                    &fonts.body,
                    "Empty seat",
                    x,
                    mid + 6.0 * s,
                    16.0 * s,
                    faded(MUTED, 0.7),
                );
            }
        }
    }

    let hovered = match hover {
        Some(SelectHit::Explorer(i)) => roster.get(i),
        _ => None,
    };
    let shown = pick.detail(hovered);
    let d = layout.detail;
    fill_round(d, 8.0 * s, faded(FELT_DARK, 0.85));
    stroke_round(d, 8.0 * s, 1.0 * s, EDGE);
    let pad = 20.0 * s;
    let name_w = layout.detail_cards.x - d.x - 2.0 * pad;
    let (rows, size) = fit_rows(&fonts.display, shown.name, name_w, 26.0 * s, 2);
    let mut y = d.y + 44.0 * s;
    for row in &rows {
        draw_text_in(&fonts.display, row, d.x + pad, y, size, PARCHMENT);
        y += 30.0 * s;
    }
    draw_line(
        d.x + pad,
        y - 18.0 * s,
        d.x + pad + name_w,
        y - 18.0 * s,
        1.0 * s,
        faded(GOLD, 0.6),
    );
    let dice = format!("{} action dice", shown.action_dice);
    draw_text_in(
        &fonts.numbers_bold,
        &dice,
        d.x + pad,
        y + 6.0 * s,
        18.0 * s,
        GOLD,
    );
    let note = "These are the cards in their hand. A die that pays the corner cost uses one.";
    let (lines, size) = fit_rows(&fonts.body, note, name_w, 14.0 * s, 4);
    for (k, line) in lines.iter().enumerate() {
        let ly = y + 32.0 * s + k as f32 * 17.0 * s;
        draw_text_in(&fonts.body, line, d.x + pad, ly, size, MUTED);
    }
    let facts = shown.loadout.facts();
    let area = layout.detail_cards;
    let area = Rect::new(area.x, area.y + 14.0 * s, area.w, area.h - 14.0 * s);
    for (f, rect) in facts.iter().zip(deal_cards(area, facts.len(), s)) {
        draw_ability_card(rect, f, AbilityState::NoDieSelected, fonts, s);
    }

    let lit = |hit: SelectHit| hover == Some(hit);
    draw_button(
        layout.back,
        "Back",
        lit(SelectHit::Back),
        ButtonKind::Plain,
        fonts,
        s,
    );
    draw_button(
        layout.clear,
        "Clear",
        lit(SelectHit::Clear),
        ButtonKind::Plain,
        fonts,
        s,
    );
    let fill = ButtonKind::Plain;
    draw_button(
        layout.random_fill,
        "Random fill",
        lit(SelectHit::RandomFill),
        fill,
        fonts,
        s,
    );
    let begin = if pick.party().is_some() {
        ButtonKind::Gold
    } else {
        ButtonKind::Off
    };
    draw_button(
        layout.begin,
        "Begin",
        lit(SelectHit::Begin),
        begin,
        fonts,
        s,
    );
    if let Some(notice) = notice {
        draw_notice(notice, layout.notice, fonts, s);
    }
}

pub fn draw_lobby(lobby: &Lobby, layout: &LobbyLayout, start_lit: bool, fonts: &Fonts) {
    let s = layout.scale;
    let Some(host) = lobby.players.first() else {
        return;
    };
    let title = format!("{}'s table", host.name);
    let t = layout.title;
    draw_text_in(&fonts.display, &title, t.x, t.y, 38.0 * s, PARCHMENT);
    let w = text_width_in(&fonts.display, &title, 38.0 * s);
    draw_line(t.x, t.y + 12.0 * s, t.x + w, t.y + 12.0 * s, 1.5 * s, GOLD);
    let a = layout.code_label;
    let b = layout.code_box;
    let label = if host.name == lobby.me {
        "Friends join with this room code".to_string()
    } else {
        format!("You joined {}'s table", host.name)
    };
    draw_text_in(&fonts.body, &label, a.x, a.y, 14.0 * s, MUTED);
    fill_round(b, 5.0 * s, faded(FELT_DARK, 0.92));
    stroke_round(b, 5.0 * s, 1.5 * s, faded(GOLD, 0.8));
    let (text, color) = match lobby.code {
        Some(code) => (format!("Room {code}"), PARCHMENT),
        None => ("Opening the room...".to_string(), MUTED),
    };
    let baseline = b.center().y + 8.0 * s;
    draw_text_in(
        &fonts.numbers_bold,
        &text,
        b.x + 14.0 * s,
        baseline,
        24.0 * s,
        color,
    );
    for (i, plate) in layout.plates.iter().enumerate() {
        let Some(player) = lobby.players.get(i) else {
            fill_round(*plate, 6.0 * s, faded(FELT_DARK, 0.7));
            stroke_round(*plate, 6.0 * s, 1.0 * s, faded(EDGE, 0.6));
            let n = (i + 1).to_string();
            text_centered(
                &fonts.numbers_bold,
                &n,
                plate.x + 22.0 * s,
                plate.center().y + 8.0 * s,
                22.0 * s,
                faded(EDGE, 0.9),
            );
            continue;
        };
        let me = player.name == lobby.me;
        shadow(*plate, 6.0 * s, s);
        fill_round(
            *plate,
            6.0 * s,
            if me { FELT_LIGHT } else { faded(FELT, 0.95) },
        );
        stroke_round(*plate, 6.0 * s, 1.5 * s, if me { GOLD } else { BRASS });
        let n = (i + 1).to_string();
        let mid = plate.center().y;
        let here = player.presence == Presence::Here;
        let alpha = if here { 1.0 } else { 0.45 };
        text_centered(
            &fonts.numbers_bold,
            &n,
            plate.x + 22.0 * s,
            mid + 8.0 * s,
            22.0 * s,
            faded(GOLD, alpha),
        );
        let x = plate.x + 44.0 * s;
        let size = fitted(&fonts.display, &player.name, plate.w - 140.0 * s, 18.0 * s);
        draw_text_in(
            &fonts.display,
            &player.name,
            x,
            mid + 6.0 * s,
            size,
            faded(PARCHMENT, alpha),
        );
        let tags: Vec<&str> = [(i == 0, "HOST"), (me, "YOU"), (!here, "AWAY")]
            .into_iter()
            .filter_map(|(on, tag)| on.then_some(tag))
            .collect();
        let mut right = plate.right() - 10.0 * s;
        for tag in tags.iter().rev() {
            let w = text_width_in(&fonts.body_bold, tag, 11.0 * s) + 12.0 * s;
            let pill = Rect::new(right - w, mid - 9.0 * s, w, 18.0 * s);
            let fill = if *tag == "AWAY" {
                CRIMSON
            } else {
                faded(GOLD, 0.85)
            };
            fill_round(pill, 9.0 * s, fill);
            let ink = if *tag == "AWAY" { PARCHMENT } else { INK };
            text_centered(
                &fonts.body_bold,
                tag,
                pill.center().x,
                mid + 4.0 * s,
                11.0 * s,
                ink,
            );
            right -= w + 6.0 * s;
        }
    }
    let hint = "Explorers are dealt to players in this order. Esc leaves the table.";
    draw_text_in(
        &fonts.body,
        hint,
        layout.hint.x,
        layout.hint.y,
        15.0 * s,
        MUTED,
    );
    match lobby.control {
        Control::You => draw_button(layout.start, "Start", start_lit, ButtonKind::Gold, fonts, s),
        _ => {
            let r = layout.start;
            fill_round(r, 6.0 * s, faded(FELT_DARK, 0.85));
            stroke_round(r, 6.0 * s, 1.0 * s, EDGE);
            let line = format!("Waiting for {}", host.name);
            let size = fitted(&fonts.body_semibold, &line, r.w - 16.0 * s, 17.0 * s);
            text_centered(
                &fonts.body_semibold,
                &line,
                r.center().x,
                r.center().y + 6.0 * s,
                size,
                MUTED,
            );
        }
    }
}

/// What the recovery roll did, for the visitor's card.
fn recovery_line(roll: &RecoveryRoll, visitor: &Visitor) -> String {
    let RecoveryRoll {
        explorer,
        roll: face,
        grievous,
    } = roll;
    let rolled = format!("rolled {face} against {grievous} grievous");
    let first = explorer.split(' ').next().unwrap_or(explorer);
    match roll.died() {
        true if stats(visitor.member.kind).name == explorer => {
            format!("{first} {rolled} and died. Nobody is left to replace them.")
        }
        true => format!("{first} {rolled} and died."),
        false => format!("{first} {rolled} and lived."),
    }
}

/// An explorer's wounds in words, as in "Wounds: 1 normal, 2 grievous".
fn wounds_line(wounds: Wounds) -> String {
    match (wounds.normal, wounds.grievous) {
        (0, 0) => "No wounds".to_string(),
        (n, 0) => format!("Wounds: {n} normal"),
        (0, g) => format!("Wounds: {g} grievous"),
        (n, g) => format!("Wounds: {n} normal, {g} grievous"),
    }
}

/// The Precipice screen. `buyer` is the explorer, from 0, whose archeotech a buy spends.
pub fn draw_precipice(
    at: &AtPrecipice,
    layout: &PrecipiceLayout,
    buyer: Option<usize>,
    hover: Option<PrecipiceHit>,
    art: &Art,
    fonts: &Fonts,
) {
    let (s, sizes) = (layout.scale, layout.sizes);
    let t = layout.title;
    let (title, color) = match at.precipice.is_lost() {
        true => ("Campaign lost", CRIMSON_TEXT),
        false => ("Precipice", PARCHMENT),
    };
    draw_text_in(&fonts.display, title, t.x, t.y, sizes.title, color);
    let sub = expedition_over(at.precipice.cleared);
    let (x, y) = (layout.subtitle.x, layout.subtitle.y);
    draw_text_in(&fonts.body, &sub, x, y, sizes.text, MUTED);
    let shared = at.table.players().len() > 1;
    let visitors = at.precipice.visitors.iter();
    for (i, ((visitor, player), &card)) in (visitors
        .zip(at.precipice.seats.values())
        .zip(&layout.visitors))
    .enumerate()
    {
        let player = match shared {
            true if player == at.me => Some("you"),
            true => Some(player.as_str()),
            false => None,
        };
        let rim = match (buyer == Some(i), hover == Some(PrecipiceHit::Visitor(i))) {
            (true, _) => (GOLD, 3.0),
            (false, true) if at.may_act_for(i) => (GOLD, 1.5),
            _ => (BRASS, 1.5),
        };
        let can_replace = at.next_replacement(i).is_some();
        draw_visitor(visitor, player, can_replace, card, layout, rim, art, fonts);
    }
    let lost = at.precipice.is_lost();
    if !lost {
        draw_market(at, layout, buyer, hover, fonts);
    }
    if !layout.is_phone {
        let at = layout.hint;
        let hint = match lost {
            true => "Esc leaves the table.",
            false => "Unspent archeotech stays with its explorer. Esc leaves the table.",
        };
        draw_text_in(&fonts.body, hint, at.x, at.y, sizes.text, MUTED);
    }
    match at.control {
        Control::You => {
            let (_, label) = step_label(at.table.steps()[0]);
            let lit = hover == Some(PrecipiceHit::Begin);
            draw_button(layout.begin, label, lit, ButtonKind::Gold, fonts, s);
        }
        _ => {
            let line = format!("Waiting for {}", at.table.host());
            draw_button(layout.begin, &line, false, ButtonKind::Off, fonts, s);
        }
    }
}

/// The wares, each with what it does and a button that buys it for `buyer`.
fn draw_market(
    at: &AtPrecipice,
    layout: &PrecipiceLayout,
    buyer: Option<usize>,
    hover: Option<PrecipiceHit>,
    fonts: &Fonts,
) {
    let (s, sizes) = (layout.scale, layout.sizes);
    let m = layout.market;
    draw_text_in(&fonts.display, "Market", m.x, m.y, sizes.market, PARCHMENT);
    let buying = buyer.map(|b| (b as UnitId + 1, &at.precipice.visitors[b].member));
    let hint = match (buying, layout.is_phone) {
        (Some((_, member)), true) => {
            format!("For {}. Tap another to switch.", stats(member.kind).name)
        }
        (Some((_, member)), false) => format!(
            "Buying for {}. Click another of your explorers to buy for them.",
            stats(member.kind).name
        ),
        (None, _) => "You have no explorer to buy for yet.".to_string(),
    };
    let (x, y) = (layout.market_hint.x, layout.market_hint.y);
    let right = layout.wares.last().map_or(x, |w| w.tile.right());
    let size = fitted(&fonts.body, &hint, right - x, sizes.text);
    draw_text_in(&fonts.body, &hint, x, y, size, MUTED);
    for (i, (ware, WareTile { tile, words, buy })) in
        WARES.into_iter().zip(&layout.wares).enumerate()
    {
        let rad = 7.0 * s;
        shadow(*tile, rad, s);
        fill_round(*tile, rad, faded(FELT, 0.95));
        stroke_round(*tile, rad, 1.0 * s, EDGE);
        let size = fitted(&fonts.display, ware.name(), words.w, sizes.name);
        let mut y = words.y + sizes.name;
        draw_text_in(&fonts.display, ware.name(), words.x, y, size, PARCHMENT);
        let step = 1.05 * sizes.text;
        let max_rows = ((words.bottom() - y) / step) as usize;
        let (rows, size) = fit_rows(&fonts.body, ware.rules(), words.w, sizes.text, max_rows);
        for row in &rows {
            y += step;
            draw_text_in(&fonts.body, row, words.x, y, size, MUTED);
        }
        let owned = ware.is_lasting() && buying.is_some_and(|(_, m)| m.pack.has(ware));
        let affordable = buying.is_some_and(|(id, _)| at.precipice.can_buy(id, ware));
        let (label, kind) = match (owned, affordable) {
            (true, _) => ("Owned".to_string(), ButtonKind::Off),
            (false, true) => (format!("Buy for {}", ware.price()), ButtonKind::Plain),
            (false, false) => (format!("Costs {}", ware.price()), ButtonKind::Off),
        };
        let lit = hover == Some(PrecipiceHit::Buy(i));
        draw_button(*buy, &label, lit, kind, fonts, sizes.buy);
    }
}

/// One explorer at Precipice: who they are, who plays them, their archeotech, their wounds, the
/// rolls they made and the gear they own. `can_replace` when a click brings in someone else.
/// `rim` is the card's edge colour and width.
#[allow(clippy::too_many_arguments)]
fn draw_visitor(
    visitor: &Visitor,
    player: Option<&str>,
    can_replace: bool,
    card: Rect,
    layout: &PrecipiceLayout,
    (rim, rim_width): (Color, f32),
    art: &Art,
    fonts: &Fonts,
) {
    let (s, sizes) = (layout.scale, layout.sizes);
    let kind = visitor.member.kind;
    let rad = 7.0 * s;
    shadow(card, rad, s);
    fill_round(card, rad, faded(FELT, 0.95));
    stroke_round(card, rad, rim_width * s, rim);
    let Sizes { inset, text, .. } = sizes;
    let pic = Rect::new(
        card.x + inset,
        card.y + inset,
        sizes.portrait,
        sizes.portrait,
    );
    draw_portrait(pic, kind, art, 1.0);
    let x = pic.right() + inset;
    let room = card.right() - inset - x;
    let name = stats(kind).name;
    let (rows, size) = fit_rows(&fonts.display, name, room, sizes.name, 2);
    let mut y = pic.y + 0.9 * sizes.name;
    for row in &rows {
        draw_text_in(&fonts.display, row, x, y, size, PARCHMENT);
        y += 1.1 * sizes.name;
    }
    let worth = visitor.member.pack.archeotech.to_string();
    let size = sizes.archeotech;
    draw_text_in(&fonts.numbers_bold, &worth, x, pic.bottom(), size, GOLD);
    let after = x + text_width_in(&fonts.numbers_bold, &worth, size) + 5.0 * s;
    draw_text_in(&fonts.body, "archeotech", after, pic.bottom(), text, MUTED);
    let mut notes: Vec<(String, Color)> = Vec::new();
    if let Some(player) = player {
        notes.push((format!("Played by {player}"), MUTED));
    }
    if can_replace {
        let click = if layout.is_phone { "Tap" } else { "Click" };
        notes.push((format!("{click} for someone else."), GOLD));
    }
    if let Some(roll) = &visitor.recovery {
        let color = if roll.died() { CRIMSON_TEXT } else { PARCHMENT };
        notes.push((recovery_line(roll, visitor), color));
    }
    if let Some(roll) = &visitor.vitality {
        let faces: Vec<String> = roll.dice.iter().map(u8::to_string).collect();
        let healed = match roll.healed {
            0 => String::new(),
            n => format!(", healed {n}"),
        };
        let wounds = wounds_line(visitor.member.wounds);
        let line = format!("Vitality {}{healed}. {wounds}.", faces.join(" "));
        notes.push((line, PARCHMENT));
    }
    let mut gear: Vec<String> = Vec::new();
    for ware in WARES {
        let owned = visitor.member.pack.gear.iter().filter(|&&g| g == ware);
        match owned.count() {
            0 => {}
            1 => gear.push(ware.name().to_string()),
            n => gear.push(format!("{} x{n}", ware.name())),
        }
    }
    if !gear.is_empty() {
        notes.push((gear.join(", "), GOLD));
    }
    let top = pic.bottom() + 0.3 * text;
    let room = vec2(card.w - 2.0 * inset, card.bottom() - 0.5 * inset - top);
    let (rows, size) = fit_notes(&fonts.body, &notes, room, text);
    for (k, (row, color)) in rows.iter().enumerate() {
        let y = top + (k + 1) as f32 * 1.2 * size;
        draw_text_in(&fonts.body, row, card.x + inset, y, size, *color);
    }
}

/// `notes` wrapped into rows, at `size` or as much smaller as they need to fit `room`. Rows that
/// do not fit at the smallest size are left out.
fn fit_notes(
    font: &Font,
    notes: &[(String, Color)],
    room: Vec2,
    size: f32,
) -> (Vec<(String, Color)>, f32) {
    let mut size = size;
    loop {
        let mut rows: Vec<(String, Color)> = (notes.iter())
            .flat_map(|(note, color)| {
                let rows = wrap(note, room.x, |t| text_width_in(font, t, size));
                rows.into_iter().map(|r| (r.trim().to_string(), *color))
            })
            .collect();
        let max_rows = (room.y / (1.2 * size)) as usize;
        if rows.len() <= max_rows || size <= 8.0 {
            rows.truncate(max_rows);
            return (rows, size);
        }
        size -= 0.5;
    }
}

/// One line while the board loads, or while a joiner dials or waits for the host's first table.
pub fn draw_waiting(line: &str, screen: Vec2, fonts: &Fonts) {
    let s = (screen.x / 1280.0).min(screen.y / 800.0).clamp(0.6, 1.6);
    let at = screen / 2.0;
    text_centered(&fonts.display, line, at.x, at.y, 30.0 * s, PARCHMENT);
    draw_rule(vec2(at.x, at.y + 20.0 * s), 120.0 * s, s, GOLD);
    text_centered(
        &fonts.body,
        "Esc goes back",
        at.x,
        at.y + 50.0 * s,
        15.0 * s,
        MUTED,
    );
}
