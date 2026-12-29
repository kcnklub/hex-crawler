//! The animations a strike plays over the unit it hits or misses, drawn as glowing shapes.
//! To add one: write a function that draws a `Blow` at its `progress` with the shapes below, add
//! an `Animation` that names it and says how the victim and the picture move, and pick it in
//! `animation`. A new `StrikeResult` or `WeaponKind` does not compile until it has one there.

use std::f32::consts::{PI, TAU};

use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, Equation};
use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::attack::WeaponKind;
use crate::encounter::StrikeResult;
use crate::roll_banner::mixed;

/// How the struck unit moves, and how far, in heights of its card away from the attacker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VictimMove {
    /// Out of the blow's way and back.
    Sidestep(f32),
    /// Knocked away by the blow and back.
    Recoil(f32),
    /// Knocked away for good.
    KnockedDown(f32),
}

/// Everything that sets one result's animation apart.
pub struct Animation {
    pub word: &'static str,
    pub word_color: Color,
    pub draw: fn(&Blow),
    /// The colour of the effect's glow.
    pub glow: Color,
    /// How large the effect is; 1 suits an ordinary hit.
    pub size: f32,
    pub victim_move: VictimMove,
    /// How red the victim flashes, 0 to 1.
    pub redness: f32,
    /// How hard the picture shakes, in heights of the free area.
    pub jolt: f32,
}

const RED: Color = Color::new(1.0, 0.27, 0.2, 1.0);
const AMBER: Color = Color::new(1.0, 0.5, 0.14, 1.0);
const TEAL: Color = Color::new(0.2, 0.85, 0.85, 1.0);
const ELECTRIC: Color = Color::new(0.32, 0.5, 1.0, 1.0);
const WIND: Color = Color::new(0.55, 0.8, 1.0, 1.0);
const PALE: Color = Color::new(0.85, 0.94, 1.0, 1.0);
const GOLD: Color = Color::new(1.0, 0.78, 0.3, 1.0);
const CRIMSON: Color = Color::new(1.0, 0.1, 0.12, 1.0);
const FIRE: Color = Color::new(1.0, 0.42, 0.08, 1.0);

const DODGE: Animation = Animation {
    word: "DODGED",
    word_color: PALE,
    draw: draw_wind,
    glow: WIND,
    size: 1.0,
    victim_move: VictimMove::Sidestep(0.5),
    redness: 0.0,
    jolt: 0.0,
};
const BLOCK: Animation = Animation {
    word: "BLOCKED",
    word_color: TEAL,
    draw: draw_shield,
    glow: TEAL,
    size: 1.0,
    victim_move: VictimMove::Recoil(0.05),
    redness: 0.0,
    jolt: 0.012,
};
const FIELD_SAVE: Animation = Animation {
    word: "SAVED",
    word_color: Color::new(0.55, 0.72, 1.0, 1.0),
    draw: draw_electric_field,
    glow: ELECTRIC,
    size: 1.0,
    victim_move: VictimMove::Recoil(0.05),
    redness: 0.0,
    jolt: 0.01,
};
const SLASH: Animation = Animation {
    word: "WOUNDED",
    word_color: RED,
    draw: draw_slash,
    glow: RED,
    size: 1.0,
    victim_move: VictimMove::Recoil(0.18),
    redness: 0.7,
    jolt: 0.022,
};
const SHOT: Animation = Animation {
    draw: draw_shot,
    glow: AMBER,
    ..SLASH
};
const CRIT_SLASH: Animation = Animation {
    word: "CRITICAL",
    word_color: GOLD,
    draw: draw_crit_slash,
    size: 1.25,
    victim_move: VictimMove::Recoil(0.3),
    redness: 1.0,
    jolt: 0.05,
    ..SLASH
};
const CRIT_SHOT: Animation = Animation {
    draw: draw_crit_shot,
    glow: AMBER,
    ..CRIT_SLASH
};
const KILLING_SLASH: Animation = Animation {
    word: "DESTROYED",
    word_color: RED,
    draw: draw_killing_slash,
    size: 1.45,
    victim_move: VictimMove::KnockedDown(0.35),
    jolt: 0.065,
    ..CRIT_SLASH
};
const KILLING_SHOT: Animation = Animation {
    draw: draw_killing_shot,
    glow: AMBER,
    ..KILLING_SLASH
};

const CLAW_DODGE: Animation = Animation {
    draw: draw_clawed_air,
    ..DODGE
};
const CLAW_BLOCK: Animation = Animation {
    draw: draw_clawed_shield,
    ..BLOCK
};
const CLAW: Animation = Animation {
    draw: draw_claw,
    glow: CRIMSON,
    ..SLASH
};
const CRIT_CLAW: Animation = Animation {
    draw: draw_crit_claw,
    glow: CRIMSON,
    size: 1.05,
    ..CRIT_SLASH
};
const KILLING_CLAW: Animation = Animation {
    draw: draw_killing_claw,
    glow: CRIMSON,
    size: 1.2,
    ..KILLING_SLASH
};

const FLAME_DODGE: Animation = Animation {
    draw: draw_flames_on_floor,
    ..DODGE
};
const FLAME_SAVE: Animation = Animation {
    draw: draw_flames_on_field,
    ..FIELD_SAVE
};
// Fire pushes less than a bullet does.
const FLAMES: Animation = Animation {
    draw: draw_flames,
    glow: FIRE,
    victim_move: VictimMove::Recoil(0.1),
    jolt: 0.012,
    ..SLASH
};
// No enemy has the wounds to live through a flamer's crit yet, so this has no drawing of its own.
const CRIT_FLAMES: Animation = Animation {
    draw: draw_flames,
    glow: FIRE,
    victim_move: VictimMove::Recoil(0.18),
    jolt: 0.035,
    ..CRIT_SLASH
};
const KILLING_FLAMES: Animation = Animation {
    draw: draw_killing_flames,
    glow: FIRE,
    victim_move: VictimMove::KnockedDown(0.2),
    jolt: 0.045,
    ..KILLING_SLASH
};

/// The animation a strike plays.
pub fn animation(result: StrikeResult, weapon: WeaponKind) -> &'static Animation {
    use StrikeResult::*;
    use WeaponKind::*;
    match (result, weapon) {
        (Missed, Blade | Gun) => &DODGE,
        (Missed, Claws) => &CLAW_DODGE,
        (Missed, Flamer) => &FLAME_DODGE,
        // Only explorers block, and no enemy has a flamer.
        (Blocked, Blade | Gun | Flamer) => &BLOCK,
        (Blocked, Claws) => &CLAW_BLOCK,
        // Only enemies have a wound save, and no explorer has claws.
        (Saved, Blade | Gun | Claws) => &FIELD_SAVE,
        (Saved, Flamer) => &FLAME_SAVE,
        (Wounded, Blade) => &SLASH,
        (Wounded, Gun) => &SHOT,
        (Wounded, Claws) => &CLAW,
        (Wounded, Flamer) => &FLAMES,
        (Crit, Blade) => &CRIT_SLASH,
        (Crit, Gun) => &CRIT_SHOT,
        (Crit, Claws) => &CRIT_CLAW,
        (Crit, Flamer) => &CRIT_FLAMES,
        (Destroyed, Blade) => &KILLING_SLASH,
        (Destroyed, Gun) => &KILLING_SHOT,
        (Destroyed, Claws) => &KILLING_CLAW,
        (Destroyed, Flamer) => &KILLING_FLAMES,
    }
}

/// A blow landing on a unit, as an animation draws it.
#[derive(Clone, Copy)]
pub struct Blow {
    /// The middle of the struck unit on screen, where the blow hits it.
    pub at: Vec2,
    /// Where that middle is now, as the blow knocks the unit about. What sticks to the unit goes
    /// here.
    pub on_unit: Vec2,
    /// The unit's height in pixels, without the empty top of its card. Every shape is sized by it.
    pub height: f32,
    /// The way the blow travels on screen, a unit vector.
    pub along: Vec2,
    /// The end of the attacker's weapon on screen, or `None` if it is behind the camera.
    pub muzzle: Option<Vec2>,
    /// 0 as the blow lands, 1 as the animation ends.
    pub progress: f32,
    pub glow: Color,
    pub size: f32,
    pub seed: u64,
}

impl Blow {
    /// The screen point `x` body heights along the blow and `y` up from the unit's middle.
    fn point(&self, x: f32, y: f32) -> Vec2 {
        self.at + self.way(x, y)
    }

    /// As `point`, but a distance and not a place.
    fn way(&self, x: f32, y: f32) -> Vec2 {
        let up = match self.along.x >= 0.0 {
            true => vec2(self.along.y, -self.along.x),
            false => vec2(-self.along.y, self.along.x),
        };
        (self.along * x + up * y) * self.height
    }

    /// Where a shot at `target` is drawn from: the muzzle, or if that is far off, a point on the
    /// way to it past the edge of the free area.
    fn shot_from(&self, target: Vec2) -> Vec2 {
        let farthest = 2.6;
        let back = match self.muzzle {
            Some(muzzle) => muzzle - target,
            None => self.way(-farthest, 0.1),
        };
        target + back.clamp_length_max(farthest * self.height)
    }

    /// How far through a part of the animation that runs `from..to` of it is, 0 to 1.
    fn part(&self, from: f32, to: f32) -> f32 {
        ((self.progress - from) / (to - from)).clamp(0.0, 1.0)
    }

    /// A number from 0 to 1, the same each frame, that looks random from one `n` to the next.
    fn random(&self, n: u64) -> f32 {
        (mixed(self.seed << 32 ^ (n + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)) % 10_000) as f32
            / 10_000.0
    }

    /// As `random`, from `low` to `high`.
    fn between(&self, n: u64, low: f32, high: f32) -> f32 {
        low + (high - low) * self.random(n)
    }
}

/// Fast at first, then slow.
fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x.clamp(0.0, 1.0)).powi(3)
}

/// The colour of one corner of a shape. `cover` is how much of what is behind it hides: at 0
/// it only adds light.
#[derive(Clone, Copy)]
struct Paint {
    rgb: Vec3,
    cover: f32,
}

const CLEAR: Paint = Paint {
    rgb: Vec3::ZERO,
    cover: 0.0,
};

fn light(color: Color, strength: f32) -> Paint {
    Paint {
        rgb: vec3(color.r, color.g, color.b) * strength,
        cover: 0.0,
    }
}

/// Near-white light tinted by `color`, for the hot middle of a shape.
fn hot(color: Color, strength: f32) -> Paint {
    let white = 0.8;
    Paint {
        rgb: (vec3(color.r, color.g, color.b) * (1.0 - white) + white) * strength,
        cover: 0.0,
    }
}

fn smoke(shade: f32, cover: f32) -> Paint {
    Paint {
        rgb: vec3(1.0, 0.95, 0.9) * shade * cover,
        cover,
    }
}

fn vertex(at: Vec2, paint: Paint) -> Vertex {
    let color = Color::new(paint.rgb.x, paint.rgb.y, paint.rgb.z, paint.cover);
    Vertex::new(at.x, at.y, 0.0, 0.0, 0.0, color)
}

#[expect(
    clippy::disallowed_methods,
    reason = "a few triangles that change every frame"
)]
fn draw_shape(vertices: Vec<Vertex>, indices: Vec<u16>) {
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

/// One cut across a ribbon: its middle, how far it reaches to each side, and its colours in the
/// middle and partway out. Its edges are clear.
struct Cut {
    at: Vec2,
    half: Vec2,
    middle: Paint,
    partway: Paint,
}

/// A band of light through `cuts`, brightest along its middle.
fn ribbon(cuts: &[Cut]) {
    const ACROSS: [f32; 5] = [-1.0, -0.36, 0.0, 0.36, 1.0];
    let vertices = cuts
        .iter()
        .flat_map(|cut| {
            let paints = [CLEAR, cut.partway, cut.middle, cut.partway, CLEAR];
            ACROSS
                .iter()
                .zip(paints)
                .map(|(&side, paint)| vertex(cut.at + cut.half * side, paint))
        })
        .collect();
    let row = ACROSS.len() as u16;
    let indices = (1..cuts.len() as u16)
        .flat_map(|cut| (0..row - 1).map(move |k| ((cut - 1) * row + k, cut * row + k)))
        .flat_map(|(a, b)| [a, a + 1, b + 1, a, b + 1, b])
        .collect();
    draw_shape(vertices, indices);
}

/// A ribbon along `path`, `half_width` pixels to each side at its widest and pointed at both
/// ends. `fattest` is where along it, 0 to 1, it is widest.
fn stroke(path: &[Vec2], half_width: f32, fattest: f32, color: Color, strength: f32) {
    let last = path.len() - 1;
    let cuts: Vec<Cut> = (0..=last)
        .map(|i| {
            let x = i as f32 / last as f32;
            let swell = match x < fattest {
                true => x / fattest,
                false => (1.0 - x) / (1.0 - fattest),
            };
            let swell = (swell * PI / 2.0).sin();
            let forward = path[(i + 1).min(last)] - path[i.saturating_sub(1)];
            Cut {
                at: path[i],
                half: forward.normalize_or_zero().perp() * half_width * swell,
                middle: hot(color, strength * swell.sqrt()),
                partway: light(color, 0.75 * strength * swell),
            }
        })
        .collect();
    ribbon(&cuts);
}

/// A straight streak, pointed at its tail.
fn streak(tail: Vec2, head: Vec2, half_width: f32, color: Color, strength: f32) {
    stroke(
        &[tail, tail.lerp(head, 0.75), head],
        half_width,
        0.75,
        color,
        strength,
    );
}

/// An oval of colour, `middle` in the centre and clear at its edge.
fn blob(at: Vec2, reach: Vec2, middle: Paint, partway: Paint) {
    const SIDES: u16 = 36;
    let mut vertices = vec![vertex(at, middle)];
    for (out, paint) in [(0.38, partway), (1.0, CLEAR)] {
        vertices.extend((0..SIDES).map(|k| {
            let way = Vec2::from_angle(k as f32 / SIDES as f32 * TAU);
            vertex(at + way * reach * out, paint)
        }));
    }
    let indices = (0..SIDES)
        .flat_map(|k| {
            let next = (k + 1) % SIDES;
            let (a, b) = (1 + k, 1 + next);
            [0, a, b, a, a + SIDES, b + SIDES, a, b + SIDES, b]
        })
        .collect();
    draw_shape(vertices, indices);
}

fn flash(at: Vec2, reach: f32, color: Color, strength: f32) {
    let partway = light(color, 0.45 * strength);
    blob(at, Vec2::splat(reach), hot(color, strength), partway);
}

/// An oval band of light, `half_width` pixels to each side of its line.
fn ring(at: Vec2, reach: Vec2, half_width: f32, color: Color, strength: f32) {
    let cuts: Vec<Cut> = (0..=56)
        .map(|k| {
            let way = Vec2::from_angle(k as f32 / 56.0 * TAU);
            Cut {
                at: at + way * reach,
                half: way * half_width,
                middle: hot(color, 0.8 * strength),
                partway: light(color, 0.6 * strength),
            }
        })
        .collect();
    ribbon(&cuts);
}

/// A ring that bursts outward from `at` and thins to nothing.
fn shock_ring(blow: &Blow, at: Vec2, reach: Vec2, over: f32) {
    let grown = blow.part(0.0, over);
    let fading = (1.0 - grown).powi(2);
    let half_width = blow.height * (0.02 + 0.1 * fading);
    ring(
        at,
        reach * (0.15 + 0.85 * ease_out(grown)),
        half_width,
        blow.glow,
        0.9 * fading,
    );
}

/// How sparks fly out of a blow.
struct Sparks {
    /// Tells this burst's random numbers from another's.
    first: u64,
    count: u64,
    /// Which way they go on average, in radians up from the blow's own direction, and how far to
    /// each side of that.
    angle: f32,
    spread: f32,
    /// How far the fastest gets, in body heights.
    reach: f32,
}

/// Hot sparks thrown out from `from`, slowed by the air and pulled down as they cool.
fn sparks(blow: &Blow, from: Vec2, burst: Sparks) {
    for n in 0..burst.count {
        let n = burst.first + n * 5;
        let lasts = blow.between(n, 0.55, 1.1);
        let age = blow.progress / lasts;
        if age >= 1.0 {
            continue;
        }
        let angle = burst.angle + burst.spread * (blow.random(n + 1) - blow.random(n + 2));
        let far = burst.reach * blow.between(n + 3, 0.25, 1.0);
        let place = |age: f32| {
            let out = ease_out(age) * far;
            from + blow.way(angle.cos() * out, angle.sin() * out)
                + vec2(0.0, 0.42 * age * age * blow.height)
        };
        let fading = 1.0 - age;
        let half_width = blow.height * blow.between(n + 4, 0.024, 0.06) * (0.45 + 0.55 * fading);
        let tail = place((age - 0.08 - 0.08 * fading).max(0.0));
        streak(tail, place(age), half_width, blow.glow, 1.5 * fading);
    }
}

/// Spikes of light standing out from `at`, gone almost at once.
fn burst(blow: &Blow, at: Vec2, reach: f32, count: u64) {
    let out = blow.part(0.0, 0.14);
    let fading = 1.0 - blow.part(0.08, 0.42);
    if fading <= 0.0 {
        return;
    }
    for n in 0..count {
        let turn = (n as f32 + 0.8 * blow.random(700 + n)) / count as f32 * TAU;
        let way = Vec2::from_angle(turn);
        let far = reach * blow.height * blow.between(740 + n, 0.4, 1.0) * ease_out(out);
        let half_width = blow.height * 0.03 * fading * blow.between(780 + n, 0.5, 1.2);
        let from = at + way * far * (0.12 + 0.5 * (1.0 - fading));
        stroke(
            &[from, from.lerp(at + way * far, 0.35), at + way * far],
            half_width,
            0.3,
            blow.glow,
            fading,
        );
    }
}

/// One sweep of a blade along `curve`, starting `delay` of the way into the animation. It leaves
/// a glowing cut behind.
fn sweep(blow: &Blow, delay: f32, curve: Curve, half_width: f32) {
    swing(blow, delay, curve, half_width);
    let width = half_width * blow.size * blow.height;
    let cut = blow.part(delay + 0.1, delay + 0.18) * (1.0 - blow.part(0.45, 1.0));
    if cut > 0.0 {
        let path = along_curve(blow, curve, 0.16, 0.84);
        stroke(&path, 0.22 * width, 0.5, blow.glow, cut);
    }
}

/// The part of the curve from `start` to `end`, each 0 to 1 along it, on screen.
fn along_curve(blow: &Blow, curve: Curve, start: f32, end: f32) -> Vec<Vec2> {
    let [a, b, c] = curve.map(|(x, y)| blow.point(x * blow.size, y * blow.size));
    (0..=30)
        .map(|k| {
            let x = start + (end - start) * k as f32 / 30.0;
            a.lerp(b, x).lerp(b.lerp(c, x), x)
        })
        .collect()
}

/// The moving edge of a `sweep`, without the cut.
fn swing(blow: &Blow, delay: f32, curve: Curve, half_width: f32) {
    if blow.progress < delay {
        return;
    }
    let width = half_width * blow.size * blow.height;
    let head = 0.25 + 0.75 * ease_out(blow.part(delay, delay + 0.15));
    let tail = blow.part(delay + 0.12, delay + 0.55).powf(1.5) * 0.8;
    let fading = 1.0 - blow.part(delay + 0.14, delay + 0.6);
    if fading > 0.0 {
        let blade = along_curve(blow, curve, tail, head);
        stroke(&blade, 3.2 * width, 0.62, blow.glow, 0.32 * fading);
        stroke(&blade, width, 0.62, blow.glow, 1.3 * fading);
    }
}

/// The points a blade or a claw goes `from`, bends toward and goes `to`, as `Blow::point` takes
/// them.
type Curve = [(f32, f32); 3];

/// Where a blade enters: high on the attacker's side, down through the middle and out low on
/// the far side.
const DOWNWARD: Curve = [(-0.55, 0.42), (0.2, 0.28), (0.5, -0.45)];
const UPWARD: Curve = [(-0.5, -0.42), (0.22, -0.2), (0.46, 0.46)];
const LEVEL: Curve = [(-0.7, 0.02), (0.0, -0.16), (0.72, 0.08)];

fn draw_slash(blow: &Blow) {
    let middle = blow.point(0.05, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.3);
    flash(middle, 0.5 * blow.height, blow.glow, 0.8 * flashing.powi(2));
    sweep(blow, 0.0, DOWNWARD, 0.075);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 26,
            angle: 0.15,
            spread: 0.9,
            reach: 0.95,
        },
    );
}

fn draw_crit_slash(blow: &Blow) {
    let middle = blow.point(0.05, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.35);
    flash(middle, 0.9 * blow.height, blow.glow, flashing.powi(2));
    burst(blow, middle, 0.95, 16);
    sweep(blow, 0.0, DOWNWARD, 0.085);
    sweep(blow, 0.1, UPWARD, 0.075);
    shock_ring(blow, middle, Vec2::splat(0.85 * blow.height), 0.55);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 48,
            angle: 0.25,
            spread: 1.5,
            reach: 1.35,
        },
    );
}

fn draw_killing_slash(blow: &Blow) {
    let middle = blow.point(0.0, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.4);
    flash(middle, 1.2 * blow.height, blow.glow, flashing.powi(2));
    burst(blow, middle, 1.2, 22);
    sweep(blow, 0.0, DOWNWARD, 0.08);
    sweep(blow, 0.08, UPWARD, 0.07);
    sweep(blow, 0.18, LEVEL, 0.09);
    draw_downfall(blow, middle);
}

/// What every kill ends in: rings through the air and along the floor, a storm of sparks, and
/// embers rising off the unit as it comes apart.
fn draw_downfall(blow: &Blow, middle: Vec2) {
    let tall = blow.height;
    shock_ring(blow, middle, Vec2::splat(1.15 * tall), 0.6);
    let feet = blow.point(0.0, -0.46);
    shock_ring(blow, feet, vec2(1.3, 0.3) * tall, 0.85);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 64,
            angle: 0.4,
            spread: 2.2,
            reach: 1.6,
        },
    );
    for n in 0..46 {
        let id = 2000 + n * 4;
        let start = blow.between(id, 0.08, 0.5);
        let age = blow.part(start, start + 0.5);
        if age <= 0.0 || age >= 1.0 {
            continue;
        }
        let x = blow.between(id + 1, -0.3, 0.38) + 0.25 * age;
        let y = blow.between(id + 2, -0.4, 0.35) + age * blow.between(id + 3, 0.2, 0.6);
        let sway = 0.03 * (age * 9.0 + n as f32).sin();
        let strength = (age * 6.0).min(1.0) * (1.0 - age);
        let reach = tall * 0.035 * (1.0 - 0.5 * age);
        flash(blow.point(x + sway, y), reach, blow.glow, 1.4 * strength);
    }
}

/// The bolt itself, in from the attacker's side to `middle`.
fn tracer(blow: &Blow, middle: Vec2, half_width: f32) {
    let fading = 1.0 - blow.part(0.02, 0.3);
    if fading > 0.0 {
        let from = blow.shot_from(middle);
        let tail = from.lerp(middle, 0.75 * ease_out(blow.part(0.0, 0.3)));
        let width = half_width * blow.height;
        streak(tail, middle, 3.0 * width, blow.glow, 0.35 * fading);
        streak(tail, middle, width, blow.glow, 1.3 * fading);
    }
}

/// Dark smoke rolling off where a shot hit.
fn smoke_puffs(blow: &Blow, middle: Vec2, count: u64) {
    for n in 0..count {
        let id = 3000 + n * 4;
        let age = blow.part(0.04 + 0.12 * blow.random(id), 1.0);
        let x = (blow.random(id + 1) - 0.4) * 0.5 * ease_out(age);
        let y = (blow.random(id + 2) - 0.35) * 0.4 * ease_out(age) + 0.14 * age;
        let reach = blow.height * blow.between(id + 3, 0.14, 0.26) * (0.4 + 0.6 * ease_out(age));
        let cover = 0.5 * (age * 8.0).min(1.0) * (1.0 - age).powf(1.2);
        let shade = 0.42;
        blob(
            middle + blow.way(x, y) * blow.size,
            Vec2::splat(reach * blow.size),
            smoke(shade, cover),
            smoke(shade, 0.7 * cover),
        );
    }
}

fn draw_shot(blow: &Blow) {
    let middle = blow.point(0.0, 0.08);
    smoke_puffs(blow, middle, 7);
    tracer(blow, middle, 0.022);
    let flashing = 1.0 - blow.part(0.0, 0.5);
    flash(middle, 0.55 * blow.height, blow.glow, flashing.powi(2));
    burst(blow, middle, 0.55, 11);
    shock_ring(blow, middle, Vec2::splat(0.42 * blow.height), 0.4);
    // Most sparks go on through; some come back off the armour.
    for (first, count, angle, reach) in [(0, 28, 0.2, 1.15), (300, 12, PI - 0.5, 0.65)] {
        let burst = Sparks {
            first,
            count,
            angle,
            spread: 0.8,
            reach,
        };
        sparks(blow, middle, burst);
    }
}

fn draw_crit_shot(blow: &Blow) {
    let middle = blow.point(0.0, 0.08);
    smoke_puffs(blow, middle, 11);
    tracer(blow, middle, 0.034);
    let flashing = 1.0 - blow.part(0.0, 0.4);
    flash(middle, 0.9 * blow.height, blow.glow, flashing.powi(2));
    burst(blow, middle, 1.05, 18);
    shock_ring(blow, middle, Vec2::splat(0.85 * blow.height), 0.5);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 52,
            angle: 0.25,
            spread: 1.8,
            reach: 1.35,
        },
    );
}

fn draw_killing_shot(blow: &Blow) {
    let middle = blow.point(0.0, 0.05);
    smoke_puffs(blow, middle, 16);
    tracer(blow, middle, 0.04);
    let flashing = 1.0 - blow.part(0.0, 0.45);
    flash(middle, 1.25 * blow.height, blow.glow, flashing.powi(2));
    burst(blow, middle, 1.3, 24);
    draw_downfall(blow, middle);
}

/// What a set of claws leaves in what it goes through.
#[derive(Clone, Copy, PartialEq)]
enum Torn {
    Nothing,
    /// Dark gashes with glowing edges.
    Gashes,
}

/// Four claws raking side by side along `curve`, the middle two reaching furthest.
fn rake(blow: &Blow, delay: f32, curve: Curve, apart: f32, torn: Torn) {
    let [from, bend, to] = curve;
    let across = vec2(from.1 - to.1, to.0 - from.0).normalize() * apart;
    for claw in 0..4 {
        let side = claw as f32 - 1.5;
        let delay = delay + 0.012 * claw as f32;
        let short = 0.07 * (side.abs() - 0.5);
        let moved = |(x, y): (f32, f32)| (x + across.x * side, y + across.y * side);
        let nearer = |a: (f32, f32), b: (f32, f32)| {
            let a = vec2(a.0, a.1).lerp(vec2(b.0, b.1), short);
            moved((a.x, a.y))
        };
        let finger = [nearer(from, bend), moved(bend), nearer(to, bend)];
        if torn == Torn::Gashes {
            gash(blow, delay, finger);
        }
        swing(blow, delay, finger, 0.034);
    }
}

/// A tear along `curve` that opens as the claw passes and stays open until the unit is let go.
fn gash(blow: &Blow, delay: f32, curve: Curve) {
    let opened = ease_out(blow.part(delay + 0.04, delay + 0.2));
    let there = opened * (1.0 - blow.part(0.68, 1.0));
    if there <= 0.0 {
        return;
    }
    let mut path = along_curve(blow, curve, 0.1, 0.1 + 0.8 * opened);
    for point in &mut path {
        *point += blow.on_unit - blow.at;
    }
    let last = path.len() - 1;
    let wide = 0.03 * blow.size.sqrt() * blow.height;
    let heat = 1.0 - 0.6 * blow.part(delay + 0.1, 0.8);
    let glow = vec3(blow.glow.r, blow.glow.g, blow.glow.b);
    let cuts: Vec<Cut> = (0..=last)
        .map(|i| {
            let swell = (i as f32 / last as f32 * PI).sin().sqrt();
            let forward = path[(i + 1).min(last)] - path[i.saturating_sub(1)];
            Cut {
                at: path[i],
                half: forward.normalize_or_zero().perp() * wide * swell,
                middle: Paint {
                    rgb: glow * 0.12 * there,
                    cover: 0.9 * there,
                },
                partway: Paint {
                    rgb: glow * heat * there,
                    cover: 0.5 * there,
                },
            }
        })
        .collect();
    ribbon(&cuts);
}

/// Where each hand's claws go in: down across the body, and back up across that.
const RAKE_DOWN: Curve = [(-0.4, 0.5), (0.14, 0.2), (0.3, -0.42)];
const RAKE_UP: Curve = [(-0.42, -0.36), (0.12, -0.16), (0.4, 0.42)];

fn draw_claw(blow: &Blow) {
    let middle = blow.point(0.05, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.25);
    flash(
        middle,
        0.45 * blow.height,
        blow.glow,
        0.6 * flashing.powi(2),
    );
    rake(blow, 0.0, RAKE_DOWN, 0.13, Torn::Gashes);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 26,
            angle: -0.5,
            spread: 0.9,
            reach: 0.9,
        },
    );
}

fn draw_crit_claw(blow: &Blow) {
    let middle = blow.point(0.05, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.32);
    flash(middle, 0.8 * blow.height, blow.glow, 0.9 * flashing.powi(2));
    rake(blow, 0.0, RAKE_DOWN, 0.13, Torn::Gashes);
    rake(blow, 0.13, RAKE_UP, 0.12, Torn::Gashes);
    shock_ring(blow, middle, Vec2::splat(0.8 * blow.height), 0.5);
    sparks(
        blow,
        middle,
        Sparks {
            first: 0,
            count: 48,
            angle: 0.1,
            spread: 1.7,
            reach: 1.3,
        },
    );
}

fn draw_killing_claw(blow: &Blow) {
    let middle = blow.point(0.0, 0.05);
    let flashing = 1.0 - blow.part(0.0, 0.36);
    flash(middle, 1.1 * blow.height, blow.glow, flashing.powi(2));
    rake(blow, 0.0, RAKE_DOWN, 0.13, Torn::Nothing);
    rake(blow, 0.12, RAKE_UP, 0.12, Torn::Nothing);
    draw_downfall(blow, middle);
}

fn draw_clawed_air(blow: &Blow) {
    gusts(blow);
    rake(blow, 0.0, RAKE_DOWN, 0.14, Torn::Nothing);
}

fn draw_clawed_shield(blow: &Blow) {
    draw_shield(blow);
    // Down the wall, which stands on the attacker's side and is seen from its edge.
    let down_the_wall = [(-0.5, 0.42), (-0.36, 0.06), (-0.44, -0.36)];
    let claws = Blow {
        glow: CRIMSON,
        ..*blow
    };
    rake(&claws, 0.0, down_the_wall, 0.075, Torn::Gashes);
}

/// Fire at `heat`, from 0, a dull red about to go out, to 1, near white. `strength` is how much
/// of it there is.
fn fire(heat: f32, strength: f32) -> Paint {
    const COLORS: [Vec3; 4] = [
        vec3(0.3, 0.03, 0.01),
        vec3(0.85, 0.2, 0.03),
        vec3(1.0, 0.5, 0.1),
        vec3(1.0, 0.88, 0.5),
    ];
    let place = heat.clamp(0.0, 1.0) * 3.0;
    let cooler = (place as usize).min(2);
    let strength = strength.clamp(0.0, 1.0);
    Paint {
        rgb: COLORS[cooler].lerp(COLORS[cooler + 1], place - cooler as f32) * strength,
        cover: 0.55 * strength,
    }
}

/// One flame from `root`, `tall` pixels up the screen whichever way the blow went, `half_width`
/// at its fattest. `id` tells its flicker from the others'.
fn flame(blow: &Blow, root: Vec2, tall: f32, half_width: f32, id: u64, strength: f32) {
    const PIECES: usize = 12;
    let beat = blow.random(id) * TAU;
    let time = blow.progress * blow.between(id + 1, 16.0, 26.0) + beat;
    let tall = tall * (0.82 + 0.18 * (1.7 * time).sin());
    let cuts: Vec<Cut> = (0..=PIECES)
        .map(|k| {
            let up = k as f32 / PIECES as f32;
            // Waves run up it and grow toward the tip.
            let sway = 0.16 * tall * up * (5.0 * up - time).sin();
            let swell = match up < 0.25 {
                true => (up / 0.25 * PI / 2.0).sin(),
                false => (1.0 - (up - 0.25) / 0.75).powf(0.8),
            };
            Cut {
                at: root + vec2(sway, -tall * up),
                half: vec2(half_width * swell, 0.0),
                middle: fire(1.0 - 0.6 * up, strength),
                partway: fire(0.62 - 0.4 * up, 0.8 * strength),
            }
        })
        .collect();
    ribbon(&cuts);
}

/// The flamer's jet, from its muzzle to `to`, pouring for the first `lasts` of the animation.
/// `width` is how far it spreads to each side by then, in body heights.
fn jet(blow: &Blow, to: Vec2, width: f32, lasts: f32) {
    let from = blow.shot_from(to);
    let across = (to - from).perp().normalize_or_zero();
    let head = 0.45 + 0.55 * ease_out(blow.part(0.0, 0.08));
    let tail = blow.part(0.75 * lasts, 1.25 * lasts);
    let pouring = 1.0 - blow.part(0.8 * lasts, 1.25 * lasts);
    if pouring <= 0.0 {
        return;
    }
    // Waves run from the muzzle to the victim.
    let time = blow.progress * 60.0;
    let spread = |x: f32| (0.05 + (width - 0.05) * x.powf(1.4)) * blow.height;
    let at = |x: f32, side: f32| from.lerp(to, x) + across * spread(x) * side;

    // Billows round the edge of the stream, cooler than its middle.
    let billows = 34;
    for n in 0..billows {
        let id = 6000 + n * 4;
        let along = (blow.random(id) + blow.progress * blow.between(id + 1, 4.0, 6.0)).fract();
        if along < tail || along > head {
            continue;
        }
        let side = blow.between(id + 2, -0.8, 0.8);
        let reach = spread(along) * blow.between(id + 3, 0.8, 1.4);
        let strength = 0.6 * pouring * (6.0 * along).min(1.0);
        let heat = 0.6 - 0.25 * along;
        blob(
            at(along, side),
            Vec2::splat(reach),
            fire(heat, strength),
            fire(heat - 0.2, 0.6 * strength),
        );
    }
    for (thread, strength) in [(0.0, 0.9), (2.1, 0.6), (4.2, 0.6)] {
        let cuts: Vec<Cut> = (0..=26)
            .map(|k| {
                let x = tail + (head - tail) * k as f32 / 26.0;
                let wave = (9.0 * x - time + thread).sin() + 0.5 * (21.0 * x - 1.6 * time).sin();
                // Thin at the muzzle and soft where it meets the unit.
                let end = (8.0 * (x - tail)).min(4.0 * (head - x)).clamp(0.0, 1.0);
                let half_width = spread(x) * (0.75 + 0.12 * wave);
                Cut {
                    at: at(x, 0.35 * wave * x),
                    half: across * half_width,
                    middle: fire(1.0 - 0.25 * x, strength * pouring * end),
                    partway: fire(0.65 - 0.2 * x, 0.6 * strength * pouring * end),
                }
            })
            .collect();
        ribbon(&cuts);
    }
    let flicker = 0.8 + 0.2 * time.sin();
    let muzzle = 0.3 * blow.height;
    flash(from, muzzle, blow.glow, 0.8 * pouring * flicker);
}

/// Where a fire burns on the unit or the floor.
struct Fire {
    count: u64,
    /// Where the flames stand, in body heights from the unit's middle: how far to each side, and
    /// from how far down to how far up.
    wide: f32,
    low: f32,
    high: f32,
    /// How tall they get, in body heights.
    tall: f32,
}

/// Flames that catch round `middle` as the jet arrives, burn, and go out, throwing embers.
fn burn(blow: &Blow, middle: Vec2, fire_at: Fire) {
    let up_from = |x: f32, y: f32| middle + vec2(x, -y) * blow.height;
    for n in 0..fire_at.count {
        let id = 7000 + n * 7;
        // The furthest up are drawn first, so the lower ones stand in front.
        let down = n as f32 / fire_at.count as f32;
        let y = fire_at.high + (fire_at.low - fire_at.high) * down;
        let x = fire_at.wide * blow.between(id, -1.0, 1.0);
        let catches = 0.02 + 0.14 * blow.random(id + 1);
        let lit = ease_out(blow.part(catches, catches + 0.16));
        let goes_out = blow.between(id + 2, 0.62, 0.82);
        let left = 1.0 - blow.part(goes_out, goes_out + 0.18);
        if lit * left <= 0.0 {
            continue;
        }
        let size = blow.between(id + 3, 0.6, 1.0) * lit * (0.4 + 0.6 * left);
        let tall = fire_at.tall * size * blow.height;
        let half_width = 0.24 * tall;
        flame(blow, up_from(x, y), tall, half_width, id + 4, 0.8 * left);
    }
    for n in 0..2 * fire_at.count {
        let id = 9000 + n * 5;
        let start = blow.between(id, 0.05, 0.55);
        let age = blow.part(start, start + 0.45);
        if age <= 0.0 || age >= 1.0 {
            continue;
        }
        let x = 1.3 * fire_at.wide * blow.between(id + 1, -1.0, 1.0);
        let y = blow.between(id + 2, fire_at.low, fire_at.high + 0.2);
        let sway = 0.05 * (age * 9.0 + n as f32).sin();
        let risen = y + age * blow.between(id + 3, 0.4, 0.9);
        let reach = blow.height * 0.03 * (1.0 - 0.5 * age);
        flash(up_from(x + sway, risen), reach, FIRE, 1.5 * (1.0 - age));
    }
}

fn draw_flames(blow: &Blow) {
    let middle = blow.point(0.0, 0.05);
    smoke_puffs(blow, blow.point(0.1, 0.3), 7);
    let glowing = blow.part(0.0, 0.1) * (1.0 - blow.part(0.4, 0.95));
    flash(middle, 0.8 * blow.height, blow.glow, 0.4 * glowing);
    burn(
        blow,
        blow.on_unit,
        Fire {
            count: 16,
            wide: 0.28,
            low: -0.46,
            high: 0.2,
            tall: 0.55,
        },
    );
    jet(blow, middle, 0.17, 0.34);
}

fn draw_killing_flames(blow: &Blow) {
    let middle = blow.point(0.0, 0.05);
    smoke_puffs(blow, blow.point(0.1, 0.4), 16);
    let glowing = blow.part(0.0, 0.08) * (1.0 - blow.part(0.45, 1.0));
    flash(middle, 1.4 * blow.height, blow.glow, 0.75 * glowing);
    draw_downfall(blow, middle);
    burn(
        blow,
        blow.on_unit,
        Fire {
            count: 28,
            wide: 0.4,
            low: -0.5,
            high: 0.35,
            tall: 0.95,
        },
    );
    jet(blow, middle, 0.3, 0.45);
}

/// The jet washes over the floor the victim jumped off.
fn draw_flames_on_floor(blow: &Blow) {
    gusts(blow);
    burn(
        blow,
        blow.at,
        Fire {
            count: 12,
            wide: 0.42,
            low: -0.52,
            high: -0.4,
            tall: 0.3,
        },
    );
    let fire = Blow {
        glow: FIRE,
        ..*blow
    };
    jet(&fire, blow.point(0.0, -0.38), 0.13, 0.32);
}

/// The jet breaks on the field and never reaches the unit inside.
fn draw_flames_on_field(blow: &Blow) {
    let fire = Blow {
        glow: FIRE,
        ..*blow
    };
    jet(&fire, blow.point(-0.5, 0.06), 0.18, 0.34);
    draw_electric_field(blow);
}

/// The rush of air as the blow goes through where the victim stood.
fn draw_wind(blow: &Blow) {
    // The blow itself, going by.
    let passing = 1.0 - blow.part(0.1, 0.34);
    if passing > 0.0 {
        let head = -0.9 + 2.9 * ease_out(blow.part(0.0, 0.2));
        let tail = -0.9 + 2.9 * blow.part(0.04, 0.4);
        let path = [tail, 0.4 * tail + 0.6 * head, head].map(|x| blow.point(x, 0.12 - 0.05 * x));
        let half_width = 0.05 * blow.height;
        stroke(&path, 3.0 * half_width, 0.6, blow.glow, 0.35 * passing);
        stroke(&path, half_width, 0.6, blow.glow, 1.1 * passing);
    }
    gusts(blow);
}

/// The air a dodging unit leaves moving behind it.
fn gusts(blow: &Blow) {
    for n in 0..11 {
        let id = n * 6;
        let start = 0.3 * blow.random(id);
        let age = blow.part(start, start + 0.6);
        if age <= 0.0 || age >= 1.0 {
            continue;
        }
        let y = -0.42 + 0.84 * (n as f32 + blow.random(id + 1)) / 11.0;
        let bow = blow.between(id + 2, 0.04, 0.16) * if y > 0.0 { 1.0 } else { -1.0 };
        let long = blow.between(id + 3, 0.5, 0.95);
        let head = -0.75 + 1.9 * ease_out(age);
        let path: Vec<Vec2> = (0..=18)
            .map(|k| {
                let x = head - long * (1.0 - k as f32 / 18.0);
                // Bent around the middle of the unit, as air is around something solid.
                blow.point(x, y + bow * (-6.0 * x * x).exp())
            })
            .collect();
        let half_width = blow.height * blow.between(id + 4, 0.008, 0.022);
        let strength = (age * 7.0).min(1.0) * (1.0 - age).powf(0.8);
        stroke(&path, 3.0 * half_width, 0.7, blow.glow, 0.3 * strength);
        stroke(&path, half_width, 0.7, blow.glow, 0.9 * strength);
    }
}

/// A wall of light on the attacker's side that the blow breaks against.
fn draw_shield(blow: &Blow) {
    let up = ease_out(blow.part(0.0, 0.1));
    let fading = 1.0 - blow.part(0.35, 0.95);
    let middle = blow.point(-0.4, 0.04);
    // Seen from the side, so it is narrow along the blow.
    let on_wall = |x: f32, y: f32| middle + blow.way(0.4 * x, y);
    let corner = |k: usize, reach: f32| {
        let way = Vec2::from_angle(PI / 6.0 + k as f32 * PI / 3.0);
        on_wall(way.x * reach, way.y * reach)
    };
    let hexagon = |centre: Vec2, reach: f32, half_width: f32, strength: f32| {
        let cuts: Vec<Cut> = (0..=6)
            .map(|k| {
                let out = corner(k, 1.0) - middle;
                Cut {
                    at: centre + out * reach,
                    half: out.normalize() * half_width,
                    middle: hot(blow.glow, strength),
                    partway: light(blow.glow, 0.7 * strength),
                }
            })
            .collect();
        ribbon(&cuts);
    };
    let reach = 0.56 * (0.6 + 0.4 * up);

    // The wall itself, clearest in the middle.
    let mut vertices = vec![vertex(middle, light(blow.glow, 0.16 * fading))];
    vertices.extend((0..6).map(|k| vertex(corner(k, reach), light(blow.glow, 0.55 * fading))));
    let indices = (0..6).flat_map(|k| [0, 1 + k, 1 + (k + 1) % 6]).collect();
    draw_shape(vertices, indices);

    // Its cells light up in a wave from where the blow struck.
    let wave = 0.75 * ease_out(blow.part(0.0, 0.5));
    let cell = 0.112;
    for q in -3..=3_i32 {
        for r in -3..=3_i32 {
            if (q + r).abs() > 2 || q.abs() > 2 || r.abs() > 2 {
                continue;
            }
            let x = 3f32.sqrt() * (q as f32 + r as f32 / 2.0) * cell;
            let y = 1.5 * r as f32 * cell;
            let lit = 1.0 - ((x.hypot(y) - wave).abs() / 0.2).min(1.0);
            let strength = (0.12 + 0.75 * lit) * fading;
            hexagon(on_wall(x, y), 0.92 * cell, 0.012 * blow.height, strength);
        }
    }
    hexagon(middle, reach, 0.06 * blow.height, 0.5 * fading);
    hexagon(middle, reach, 0.022 * blow.height, fading);

    let struck = blow.point(-0.46, 0.06);
    let flashing = 1.0 - blow.part(0.0, 0.35);
    flash(
        struck,
        0.55 * blow.height,
        blow.glow,
        1.1 * flashing.powi(2),
    );
    burst(blow, struck, 0.55, 9);
    sparks(
        blow,
        struck,
        Sparks {
            first: 0,
            count: 34,
            angle: PI - 0.35,
            spread: 1.3,
            reach: 0.85,
        },
    );
}

/// A jagged bolt from `from` to `to`, a new shape for each `shape`.
fn bolt(blow: &Blow, from: Vec2, to: Vec2, shape: u64, half_width: f32, strength: f32) {
    const PIECES: u64 = 9;
    let across = (to - from).perp();
    let path: Vec<Vec2> = (0..=PIECES)
        .map(|k| {
            let x = k as f32 / PIECES as f32;
            let loose = (x * PI).sin();
            let off = (blow.random(shape * 31 + k) - 0.5) * 0.5 * loose;
            from.lerp(to, x) + across * off
        })
        .collect();
    let width = half_width * blow.height;
    stroke(&path, 4.0 * width, 0.5, blow.glow, 0.4 * strength);
    stroke(&path, width, 0.5, blow.glow, 1.3 * strength);
}

/// The Voltagheist Field: a shell of lightning around the unit.
fn draw_electric_field(blow: &Blow) {
    let fading = (1.0 - blow.part(0.45, 1.0)) * ease_out(blow.part(0.0, 0.08));
    let reach = vec2(0.52, 0.58) * blow.height * (0.9 + 0.1 * ease_out(blow.part(0.0, 0.2)));
    let on_shell = |turn: f32| blow.at + Vec2::from_angle(turn) * reach;

    // The shell glows at its edge, the way a bubble does.
    ring(
        blow.at,
        reach * 0.9,
        0.16 * blow.height,
        blow.glow,
        0.3 * fading,
    );
    ring(blow.at, reach, 0.03 * blow.height, blow.glow, 0.7 * fading);

    // Every bolt jumps to a new shape many times a second.
    let shape = (blow.progress * 15.0) as u64;
    let flicker = 0.65 + 0.35 * blow.random(5000 + shape);
    for n in 0..9 {
        let id = 100 + shape * 40 + n * 3;
        let start = (n as f32 + blow.random(id)) / 9.0 * TAU;
        let sweep = blow.between(id + 1, 0.45, 1.1);
        let strength = fading * flicker * blow.between(id + 2, 0.5, 1.0);
        bolt(
            blow,
            on_shell(start),
            on_shell(start + sweep),
            id,
            0.013,
            strength,
        );
    }
    let struck = blow.point(-0.5, 0.06);
    let earthed = 1.0 - blow.part(0.3, 0.75);
    if earthed > 0.0 {
        for n in 0..5 {
            let id = 4000 + shape * 40 + n * 3;
            let turn = blow.random(id) * TAU;
            bolt(blow, struck, on_shell(turn), id, 0.011, earthed * flicker);
        }
    }
    let flashing = 1.0 - blow.part(0.0, 0.35);
    flash(struck, 0.5 * blow.height, blow.glow, 1.1 * flashing.powi(2));
    sparks(
        blow,
        struck,
        Sparks {
            first: 0,
            count: 20,
            angle: PI - 0.3,
            spread: 1.4,
            reach: 0.7,
        },
    );
}

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec4 color0;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;

void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    color = color0 / 255.0;
}"#;

const FRAGMENT: &str = r#"#version 100
varying lowp vec4 color;

void main() {
    gl_FragColor = color;
}"#;

/// Draws the effects so that overlapping light adds up, which macroquad's own drawing does not.
pub struct EffectLight(Material);

impl EffectLight {
    pub fn load() -> EffectLight {
        let material = load_material(
            ShaderSource::Glsl {
                vertex: VERTEX,
                fragment: FRAGMENT,
            },
            MaterialParams {
                pipeline_params: PipelineParams {
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::One,
                        BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                    )),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .expect("effect material");
        EffectLight(material)
    }

    /// Draws `animation` for `blow`, under the default 2D camera.
    pub fn draw(&self, animation: &Animation, blow: &Blow) {
        gl_use_material(&self.0);
        (animation.draw)(blow);
        gl_use_default_material();
    }
}
