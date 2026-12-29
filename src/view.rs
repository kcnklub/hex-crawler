//! Pure 3D view math: world mapping, orbit camera, projection, picking, the camera glide to
//! the unit whose turn it is, and the close view of a unit being struck.
//! Depends on `macroquad::math` types only, so every test here runs without a window.

use macroquad::camera::Camera;
use macroquad::math::{DMat4, DVec3, Mat4, Rect, Vec2, Vec3, Vec4, vec2, vec3};
use macroquad::prelude::RenderPass;

use crate::board::{Board, Terrain};
use crate::encounter::{Encounter, HEX_SHARES, Side, Size, Unit, UnitId, stats};
use crate::hex::{Edge, Hex};

/// Tile centre-to-corner radius in world units. Board lies on y = 0, +Y is up.
pub const HEX_R: f32 = 1.0;
const INLAY_FRACTION: f32 = 0.9;
const SQRT_3: f32 = 1.732_050_8;
const TILE_SPAN: f32 = INLAY_FRACTION * SQRT_3 * HEX_R;

const FOVY: f32 = 40.0 * std::f32::consts::PI / 180.0;
const Z_NEAR: f32 = 0.5;
const Z_FAR: f32 = 400.0;
/// At zoom 1.0 the board's bounding sphere fills this fraction of the stage's short side.
const FILL: f32 = 0.92;
/// Magnification over the fit distance: 1 fits the whole board from any angle.
const ZOOM_RANGE: (f32, f32) = (0.6, 8.0);
const PITCH_RANGE: (f32, f32) = (
    12.0 * std::f32::consts::PI / 180.0,
    85.0 * std::f32::consts::PI / 180.0,
);
const DEFAULT_PITCH: f32 = 55.0 * std::f32::consts::PI / 180.0;
const DRAG_RAD_PER_PX: f32 = 0.006;
const KEY_ORBIT_RAD_PER_S: f32 = 1.6;
const WHEEL_ZOOM_PER_NOTCH: f32 = 1.15;
const KEY_ZOOM_PER_S: f32 = 1.5;
/// Held-key pan speed, in window heights per second measured at the orbit target. Scaling by
/// view size (not world units) makes the board slide at the same on-screen rate at any zoom.
const KEY_PAN_SCREENS_PER_S: f32 = 0.8;
/// How fast a glide closes on its goal: each second the gap shrinks by a factor of e^this.
const GLIDE_RATE: f32 = 5.0;
/// A glide within this world distance of its goal snaps there and stops.
const GLIDE_DONE: f32 = 0.02;

/// The close view looks down no more steeply than this, so the cards stand tall.
const CLOSE_MAX_PITCH: f32 = 20.0 * std::f32::consts::PI / 180.0;
/// How much of the free area's height the struck unit's card fills in the close view. The
/// figure on it stands on the card's bottom edge and is about two thirds as tall, so it fills
/// 60% and leaves the room above for the unit's nameplate.
const CLOSE_CARD_HEIGHT: f32 = 0.92;
/// A neighbouring attacker's card may stick out above the free area until only this much of it
/// is inside, since the figure is on its lower part.
const CLOSE_ATTACKER_HEIGHT: f32 = 0.72;
/// How much of the free area's width the cards may fill in the close view.
const CLOSE_CARDS_WIDTH: f32 = 0.9;
/// Units closer than this stand on neighbouring hexes, so the close view shows both.
const MAX_NEIGHBOUR_DISTANCE: f32 = 2.6 * HEX_R;
/// How far from the struck unit toward a neighbouring attacker the close view aims.
const CLOSE_AIM_TOWARD_ATTACKER: f32 = 0.4;

/// World position of a hex centre (on the tile top, y = 0). The only hex -> world mapping.
pub fn world_of(h: Hex) -> Vec3 {
    let (x, z) = h.to_pixel(HEX_R);
    vec3(x, 0.0, z)
}

/// Inverse of `world_of` on the ground plane. The only world -> hex mapping.
pub fn hex_at(p: Vec3) -> Hex {
    Hex::from_pixel(p.x, p.z, HEX_R)
}

/// Radius of the unit's footprint on its hex.
pub fn unit_radius(size: Size) -> f32 {
    HEX_R
        * match size {
            Size::Small => 0.25,
            Size::Medium => 0.37,
            Size::Large => 0.55,
        }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub id: UnitId,
    pub hex: Hex,
    pub slot: usize,
    /// Where the unit's card stands, on the floor.
    pub base: Vec3,
    pub radius: f32,
}

impl Placement {
    /// Where the nameplate pins for this unit: the top of its card.
    pub fn plate_anchor(&self) -> Vec3 {
        self.base + vec3(0.0, card_height(self.radius), 0.0)
    }
}

const CARD_HEIGHT_PER_RADIUS: f32 = 3.75;

pub fn card_height(radius: f32) -> f32 {
    CARD_HEIGHT_PER_RADIUS * radius
}

/// How wide a card is, so that a picture of `size` pixels on it is never squeezed.
pub fn card_width(radius: f32, size: Vec2) -> f32 {
    card_height(radius) * size.x / size.y
}

/// Unit vector on the floor pointing from `at` toward the camera.
pub fn facing(at: Vec3, eye: Vec3) -> Vec3 {
    let f = vec3(eye.x - at.x, 0.0, eye.z - at.z);
    if f.length_squared() < 1e-6 {
        vec3(0.0, 0.0, 1.0)
    } else {
        f.normalize()
    }
}

/// Screen-right on the floor for something facing the camera along `f`.
pub fn screen_right(f: Vec3) -> Vec3 {
    vec3(f.z, 0.0, -f.x)
}

pub fn is_explorer(encounter: &Encounter, id: UnitId) -> bool {
    encounter
        .unit(id)
        .is_some_and(|u| stats(u.kind).side() == crate::encounter::Side::Explorers)
}

/// Hit distance for one unit's card.
fn ray_unit(ray: &Ray, p: &Placement, eye: Vec3) -> Option<f32> {
    let n = facing(p.base, eye);
    let denom = ray.dir.dot(n);
    if denom.abs() < 1e-6 {
        return None;
    }
    let t = (p.base - ray.origin).dot(n) / denom;
    let q = ray.origin + ray.dir * t;
    let side = (q - p.base).dot(screen_right(n)).abs();
    (t >= 0.0 && side <= p.radius && q.y >= 0.0 && q.y <= card_height(p.radius)).then_some(t)
}

pub fn placements(encounter: &Encounter) -> Vec<Placement> {
    let mut out = Vec::new();
    for (hex, stack) in encounter.stacks() {
        let sizes: Vec<Size> = stack.iter().map(|u| stats(u.kind).size).collect();
        for (slot, (u, (x, radius))) in stack.iter().zip(row(&sizes)).enumerate() {
            out.push(Placement {
                id: u.id,
                hex,
                slot,
                base: world_of(hex) + vec3(x, 0.0, 0.0),
                radius,
            });
        }
    }
    out
}

/// Where `unit` stands on the board, or the middle of its hex if it has since moved or fallen.
pub fn placement_of(encounter: &Encounter, unit: &Unit) -> Placement {
    placements(encounter)
        .into_iter()
        .find(|p| p.id == unit.id && p.hex == unit.pos)
        .unwrap_or(Placement {
            id: unit.id,
            hex: unit.pos,
            slot: 0,
            base: world_of(unit.pos),
            radius: unit_radius(stats(unit.kind).size),
        })
}

fn row(sizes: &[Size]) -> Vec<(f32, f32)> {
    let part = |s: Size| TILE_SPAN * f32::from(s.shares()) / f32::from(HEX_SHARES);
    let mut x = -sizes.iter().map(|&s| part(s)).sum::<f32>() / 2.0;
    sizes
        .iter()
        .map(|&s| {
            let centre = x + part(s) / 2.0;
            x += part(s);
            (centre, unit_radius(s))
        })
        .collect()
}

/// Corner `k` (0..6) of the hex at `centre`. Same orientation as macroquad's 6-sided cylinder
/// (vertex 0 on +Z), which is pointy-top in `Hex::to_pixel` space.
pub fn hex_corner(centre: Vec3, k: usize, r: f32) -> Vec3 {
    let a = k as f32 * std::f32::consts::FRAC_PI_3;
    centre + vec3(a.sin() * r, 0.0, a.cos() * r)
}

/// World endpoints (on y = 0) of the border `e`: the two corners its hexes share.
pub fn wall_span(e: Edge) -> (Vec3, Vec3) {
    let [a, b] = e.hexes().map(world_of);
    let mid = (a + b) / 2.0;
    let along = vec3(-(b - a).z, 0.0, (b - a).x).normalize() * (HEX_R / 2.0);
    (mid - along, mid + along)
}

/// Orbit target, bounding sphere and pan limits of the floor. Derived from the board each frame.
#[derive(Clone, Copy, Debug)]
pub struct Framing {
    pub centre: Vec3,
    pub radius: f32,
    /// Half size (x, z) of the box around the floor's hex centres; pan stays inside it.
    pub half_extents: Vec2,
}

impl Framing {
    pub fn of(board: &Board) -> Framing {
        let pts: Vec<Vec3> = board.cells().map(|(h, _)| world_of(h)).collect();
        let (mut lo, mut hi) = (vec3(f32::MAX, 0.0, f32::MAX), vec3(f32::MIN, 0.0, f32::MIN));
        for p in &pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let centre = (lo + hi) / 2.0;
        let radius = pts.iter().map(|p| p.distance(centre)).fold(0.0, f32::max) + HEX_R;
        let half_extents = vec2(hi.x - lo.x, hi.z - lo.z) / 2.0;
        Framing {
            centre,
            radius,
            half_extents,
        }
    }
}

/// Live window size plus the part of it left free by the HUD ("stage").
/// The 3D picture is centred on the stage, so the board never hides under the side panel.
#[derive(Clone, Copy, Debug)]
pub struct Canvas {
    pub size: Vec2,
    pub stage: Rect,
}

/// Raw per-frame camera input, already gathered from devices by the shell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraInput {
    /// Cursor this frame, or the midpoint of a pinch. Zoom keeps the floor point under it fixed.
    pub cursor: Vec2,
    /// Cursor movement in pixels while the orbit button is held, else zero.
    pub orbit_drag_px: Vec2,
    /// Cursor movement in pixels while the pan button is held, else zero.
    pub pan_drag_px: Vec2,
    /// Held arrow keys: x = right(+)/left(-), y = down(+)/up(-), each in -1..=1.
    pub key_orbit: Vec2,
    /// Wheel notches, positive = away from the user (zoom in).
    pub wheel: f32,
    /// Held zoom keys: +1 in, -1 out.
    pub key_zoom: f32,
    /// How much two fingers spread this frame, as a magnification: 2.0 doubles the zoom, 1.0
    /// leaves it.
    pub pinch_zoom: f32,
    /// Held pan keys, the way the view travels: x = right(+)/left(-), y = down(+)/up(-),
    /// each in -1..=1. Same axes as `key_orbit`.
    pub key_pan: Vec2,
}

impl CameraInput {
    /// Whether the player is moving the camera this frame.
    pub fn moves_camera(&self) -> bool {
        let CameraInput { cursor, .. } = *self;
        *self
            != CameraInput {
                cursor,
                ..CameraInput::default()
            }
    }
}

impl Default for CameraInput {
    fn default() -> Self {
        CameraInput {
            cursor: Vec2::ZERO,
            orbit_drag_px: Vec2::ZERO,
            pan_drag_px: Vec2::ZERO,
            key_orbit: Vec2::ZERO,
            wheel: 0.0,
            key_zoom: 0.0,
            pinch_zoom: 1.0,
            key_pan: Vec2::ZERO,
        }
    }
}

/// Orbit state. Fields are private: `apply` is the only mutator, so the invariants
/// (pitch, zoom and pan in range, yaw wrapped) cannot be broken from outside.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitCamera {
    yaw: f32,
    pitch: f32,
    /// Magnification over the "whole board fits from any angle" distance.
    zoom: f32,
    /// Orbit target offset (x, z) from the floor centre.
    pan: Vec2,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        OrbitCamera {
            yaw: 0.0,
            pitch: DEFAULT_PITCH,
            zoom: 1.0,
            pan: Vec2::ZERO,
        }
    }
}

impl OrbitCamera {
    /// A fixed pose (radians, magnification), clamped like `apply` would leave it.
    pub fn posed(yaw: f32, pitch: f32, zoom: f32) -> OrbitCamera {
        OrbitCamera {
            yaw: yaw.rem_euclid(std::f32::consts::TAU),
            pitch: pitch.clamp(PITCH_RANGE.0, PITCH_RANGE.1),
            zoom: zoom.clamp(ZOOM_RANGE.0, ZOOM_RANGE.1),
            pan: Vec2::ZERO,
        }
    }

    /// Prototype screenshot hook: aim the orbit target at a floor point.
    pub fn focus(&mut self, f: &Framing, at: Vec3) {
        self.pan = vec2(at.x - f.centre.x, at.z - f.centre.z);
    }

    pub fn apply(&mut self, input: &CameraInput, dt: f32, f: &Framing, c: Canvas) {
        // Grab semantics: dragging right swings the camera left so the board follows the hand;
        // dragging down raises the camera.
        let yaw_delta =
            -input.orbit_drag_px.x * DRAG_RAD_PER_PX - input.key_orbit.x * KEY_ORBIT_RAD_PER_S * dt;
        let pitch_delta =
            input.orbit_drag_px.y * DRAG_RAD_PER_PX + input.key_orbit.y * KEY_ORBIT_RAD_PER_S * dt;
        self.yaw = (self.yaw + yaw_delta).rem_euclid(std::f32::consts::TAU);
        self.pitch = (self.pitch + pitch_delta).clamp(PITCH_RANGE.0, PITCH_RANGE.1);

        // Pan and zoom translate the eye and target together, so shifting the target by the
        // floor-point error puts the anchored floor point back under the cursor exactly.
        if input.pan_drag_px != Vec2::ZERO {
            let v = self.view(f, c);
            if let (Some(grabbed), Some(now)) = (
                v.floor_point(input.cursor - input.pan_drag_px),
                v.floor_point(input.cursor),
            ) {
                self.pan += vec2(grabbed.x - now.x, grabbed.z - now.z);
            }
        }
        let zoom_factor = WHEEL_ZOOM_PER_NOTCH.powf(input.wheel.clamp(-3.0, 3.0))
            * (input.key_zoom * KEY_ZOOM_PER_S * dt).exp()
            * input.pinch_zoom;
        if zoom_factor != 1.0 {
            let before = self.view(f, c).floor_point(input.cursor);
            self.zoom = (self.zoom * zoom_factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
            if let (Some(a), Some(b)) = (before, self.view(f, c).floor_point(input.cursor)) {
                self.pan += vec2(a.x - b.x, a.z - b.z);
            }
        }
        // Key pan is a velocity, not an anchor: a floor translation in the camera's frame, sized by
        // this frame's final yaw and zoom. Translations commute with the anchored steps above.
        if input.key_pan != Vec2::ZERO {
            let (s, c_) = self.yaw.sin_cos();
            let right = vec2(c_, -s);
            let back = vec2(s, c_); // screen-down on the floor: from the target toward the eye
            let dir = input.key_pan.clamp_length_max(1.0);
            let speed =
                KEY_PAN_SCREENS_PER_S * 2.0 * (FOVY / 2.0).tan() * Self::fit_distance(f, &c)
                    / self.zoom;
            self.pan += (right * dir.x + back * dir.y) * speed * dt;
        }
        self.pan = self.pan.clamp(-f.half_extents, f.half_extents);
    }

    /// Distance at zoom 1.0: the board's bounding sphere spans `FILL` of the stage's short side.
    fn fit_distance(f: &Framing, c: &Canvas) -> f32 {
        let short = c.stage.w.min(c.stage.h).max(1.0);
        f.radius * c.size.y.max(1.0) / ((FOVY / 2.0).tan() * FILL * short)
    }

    /// The default angle at the tightest zoom that still shows the whole floor inside the stage.
    /// Used at startup and for the reset key; later resizes keep the zoom ratio.
    pub fn framed(f: &Framing, board: &Board, c: Canvas) -> OrbitCamera {
        let at = |zoom: f32| OrbitCamera {
            zoom,
            ..OrbitCamera::default()
        };
        let fits = |zoom: f32| {
            let view = at(zoom).view(f, c);
            board.cells().all(|(h, _)| {
                (0..6).all(|k| {
                    view.project(hex_corner(world_of(h), k, HEX_R))
                        .is_some_and(|p| c.stage.contains(p))
                })
            })
        };
        let (mut lo, mut hi) = (1.0, ZOOM_RANGE.1); // zoom 1 always fits
        if fits(hi) {
            return at(hi);
        }
        for _ in 0..16 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) { lo = mid } else { hi = mid }
        }
        at(lo)
    }

    /// Moves the point the camera looks at part of the way to `at`, keeping angle and zoom.
    /// True once it is there.
    pub fn glide(&mut self, f: &Framing, at: Vec3, dt: f32) -> bool {
        let goal =
            vec2(at.x - f.centre.x, at.z - f.centre.z).clamp(-f.half_extents, f.half_extents);
        self.pan += (goal - self.pan) * (1.0 - (-GLIDE_RATE * dt).exp());
        let there = self.pan.distance(goal) < GLIDE_DONE;
        if there {
            self.pan = goal;
        }
        there
    }

    /// The point on the board the camera looks at.
    pub fn target(&self, f: &Framing) -> Vec3 {
        f.centre + vec3(self.pan.x, 0.0, self.pan.y)
    }

    pub fn view(&self, f: &Framing, c: Canvas) -> View {
        self.look(f, &c).view(c)
    }

    fn look(&self, f: &Framing, c: &Canvas) -> Look {
        Look {
            target: self.target(f),
            yaw: self.yaw,
            pitch: self.pitch,
            distance: Self::fit_distance(f, c) / self.zoom,
            centre: c.stage.center(),
        }
    }

    /// The view part of the way from the player's own to a close one of the struck unit, seen
    /// from low down with the attacker beside it. The camera itself stays where it is.
    pub fn close_view(&self, f: &Framing, c: Canvas, close: &CloseLook) -> View {
        let own = self.look(f, &c);
        let CloseLook {
            victim, attacker, ..
        } = close;
        let height = card_height(victim.radius);
        let gap = attacker.base - victim.base;
        let neighbours = gap.length() < MAX_NEIGHBOUR_DISTANCE;
        let aside = match neighbours {
            true => CLOSE_AIM_TOWARD_ATTACKER * gap,
            false => Vec3::ZERO,
        };
        let tallest = match neighbours {
            true => height.max(CLOSE_ATTACKER_HEIGHT * card_height(attacker.radius)),
            false => height,
        };
        let aim = victim.base + aside + vec3(0.0, tallest / 2.0, 0.0);
        let pitch = own.pitch.min(CLOSE_MAX_PITCH);

        // Unit art is square, so the struck unit's card is as wide as it is tall. Of a
        // neighbouring attacker the figure has to fit, but not the empty edge of its card.
        let half_width = match neighbours {
            true => {
                let attacker_edge = (gap - aside).length() + attacker.radius;
                attacker_edge.max(aside.length() + height / 2.0)
            }
            false => height / 2.0,
        };
        let px_at_distance_1 = c.size.y.max(1.0) / (2.0 * (FOVY / 2.0).tan());
        let tall = tallest * pitch.cos() / (CLOSE_CARD_HEIGHT * close.area.h);
        let wide = 2.0 * half_width / (CLOSE_CARDS_WIDTH * close.area.w);
        let distance = (px_at_distance_1 * tall.max(wide)).min(own.distance);

        // From straight across the line between the two, on the side the player is already on.
        let across = match gap.length_squared() > 1e-6 {
            true => gap.z.atan2(-gap.x),
            false => own.yaw,
        };
        let turn = |yaw: f32| {
            (yaw - own.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU)
                - std::f32::consts::PI
        };
        let (a, b) = (turn(across), turn(across + std::f32::consts::PI));
        let yaw_change = if a.abs() <= b.abs() { a } else { b };

        let push = close.push;
        let nearer = (distance / own.distance).powf(push);
        let centre = close.area.center();
        Look {
            // Slowed by how near the camera is, so the struck unit slides straight to its place
            // on screen and never swings out of the window on the way.
            target: own.target + (aim - own.target) * (1.0 - (1.0 - push) * nearer),
            yaw: own.yaw + yaw_change * push,
            pitch: own.pitch + (pitch - own.pitch) * push,
            distance: own.distance * nearer,
            centre: own.centre + (centre - own.centre) * push + close.jolt * close.area.h,
        }
        .view(c)
    }
}

/// The close view of a strike at one moment.
#[derive(Clone, Copy, Debug)]
pub struct CloseLook {
    pub victim: Placement,
    pub attacker: Placement,
    /// How far in the camera is: 0 is the player's own view, 1 all the way close.
    pub push: f32,
    /// How far a blow has knocked the picture off its place, in heights of `area`.
    pub jolt: Vec2,
    /// The part of the window the struck unit is shown in.
    pub area: Rect,
}

/// Where a camera is looking from and at, and the window point its target lands on.
struct Look {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    centre: Vec2,
}

impl Look {
    fn view(self, c: Canvas) -> View {
        let dir = vec3(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        );
        let eye = self.target + dir * self.distance;
        let aspect = c.size.x.max(1.0) / c.size.y.max(1.0);
        let proj = Mat4::perspective_rh_gl(FOVY, aspect, Z_NEAR, Z_FAR);
        let look = Mat4::look_at_rh(eye, self.target, Vec3::Y);
        // Slide the picture so the orbit target lands on `centre`. Pre-multiplying a
        // clip-space translation adds shift * w to x/y, i.e. a constant NDC shift at any depth.
        let shift = vec3(
            self.centre.x / c.size.x * 2.0 - 1.0,
            1.0 - self.centre.y / c.size.y * 2.0,
            0.0,
        );
        let view_proj = Mat4::from_translation(shift) * proj * look;
        View {
            eye,
            view_proj,
            inv: view_proj.as_dmat4().inverse(),
            canvas: c,
            depth: true,
        }
    }
}

/// Where the camera should glide as turns pass: to each unit when its turn starts, and after
/// an enemy moves, to the hex it moved to. An explorer's own moves are not followed, so the
/// player keeps the view they chose.
#[derive(Clone, Copy, Debug, Default)]
pub struct TurnCamera {
    /// The active unit, and its hex if it is an enemy, as last seen.
    seen: Option<(UnitId, Option<Hex>)>,
    goal: Option<Vec3>,
}

impl TurnCamera {
    /// Sets a new goal when the turn passes to another unit or the active enemy moves.
    pub fn watch(&mut self, encounter: &Encounter) {
        let Some(unit) = encounter.active_unit().and_then(|id| encounter.unit(id)) else {
            return;
        };
        let enemy_hex = (stats(unit.kind).side() == Side::Enemies).then_some(unit.pos);
        let now = Some((unit.id, enemy_hex));
        if now != self.seen {
            self.seen = now;
            self.goal = Some(world_of(unit.pos));
        }
    }

    /// Glides `cam` toward the goal, if there is one, and drops the goal once it is reached.
    pub fn steer(&mut self, cam: &mut OrbitCamera, f: &Framing, dt: f32) {
        if let Some(at) = self.goal
            && cam.glide(f, at, dt)
        {
            self.goal = None;
        }
    }

    /// Drops the goal, so the player's own panning is not pulled back.
    pub fn stop(&mut self) {
        self.goal = None;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Unit(UnitId),
    Hex(Hex),
}

/// One frame's camera: the single matrix used both to render (via `Camera`) and to unproject.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub eye: Vec3,
    view_proj: Mat4,
    /// f64 so unprojected floor points stay within 1e-3 of where they render at any zoom.
    inv: DMat4,
    canvas: Canvas,
    /// Whether nearer things hide what is behind them.
    depth: bool,
}

impl Camera for View {
    fn matrix(&self) -> Mat4 {
        self.view_proj
    }
    fn depth_enabled(&self) -> bool {
        self.depth
    }
    fn render_pass(&self) -> Option<RenderPass> {
        None
    }
    fn viewport(&self) -> Option<(i32, i32, i32, i32)> {
        None
    }
}

impl View {
    /// The same view for drawing over the board: nothing already drawn hides what comes next.
    pub fn over_everything(self) -> View {
        View {
            depth: false,
            ..self
        }
    }

    /// Clip space -> world, for shaders that turn a screen point back into a ray.
    pub fn unproject(&self) -> Mat4 {
        self.inv.as_mat4()
    }

    /// World -> window pixels (logical, y down, same space as `mouse_position`).
    /// `None` for points behind the eye or nearer than the near plane, which zooming in
    /// close makes reachable for parts of the board.
    pub fn project(&self, p: Vec3) -> Option<Vec2> {
        let clip = self.view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
        if clip.w <= Z_NEAR {
            return None;
        }
        let ndc = vec2(clip.x / clip.w, clip.y / clip.w);
        Some(vec2(
            (ndc.x + 1.0) / 2.0 * self.canvas.size.x,
            (1.0 - ndc.y) / 2.0 * self.canvas.size.y,
        ))
    }

    /// Window pixel -> world ray through the near and far planes.
    pub fn ray_at(&self, px: Vec2) -> Ray {
        let x = px.x as f64 / self.canvas.size.x as f64 * 2.0 - 1.0;
        let y = 1.0 - px.y as f64 / self.canvas.size.y as f64 * 2.0;
        let near = self.inv.project_point3(DVec3::new(x, y, -1.0));
        let far = self.inv.project_point3(DVec3::new(x, y, 1.0));
        Ray {
            origin: near.as_vec3(),
            dir: (far - near).normalize().as_vec3(),
        }
    }

    /// Where the ray under `px` meets the y = 0 plane, if it points at it.
    pub fn floor_point(&self, px: Vec2) -> Option<Vec3> {
        let ray = self.ray_at(px);
        ray_ground(&ray).map(|t| ray.origin + ray.dir * t)
    }

    pub fn pick(&self, px: Vec2, encounter: &Encounter) -> Option<Pick> {
        let ray = self.ray_at(px);
        let card_hit = placements(encounter)
            .into_iter()
            .filter_map(|p| ray_unit(&ray, &p, self.eye).map(|t| (t, p.id)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let ground_hit = ray_ground(&ray).map(|t| hex_at(ray.origin + ray.dir * t));
        match (card_hit, ground_hit) {
            (Some((_, id)), _) => Some(Pick::Unit(id)),
            (None, Some(h)) if encounter.board.terrain(h) == Some(Terrain::Open) => {
                Some(Pick::Hex(h))
            }
            _ => None,
        }
    }
}

/// Distance to the y = 0 plane, if the ray points at it.
fn ray_ground(ray: &Ray) -> Option<f32> {
    if ray.dir.y.abs() < 1e-6 {
        return None;
    }
    let t = -ray.origin.y / ray.dir.y;
    (t >= 0.0).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::Cell;
    use crate::encounter::{Kind, Phase, fits};
    use crate::hud::HudLayout;
    use crate::map;
    use crate::rng::doubles::{Lcg, Zero};

    const SCREENS: [(f32, f32); 5] = [
        (1280.0, 800.0),
        (1920.0, 1000.0),
        (800.0, 600.0),
        (600.0, 900.0),
        (2560.0, 1300.0),
    ];

    /// A HUD-shaped stage: top bar, bottom tray and a right panel taken out of the window.
    fn canvas(w: f32, h: f32) -> Canvas {
        Canvas {
            size: vec2(w, h),
            stage: Rect::new(0.0, 0.09 * h, 0.7 * w, 0.75 * h),
        }
    }

    fn on_window(p: Vec2, c: &Canvas) -> bool {
        Rect::new(0.0, 0.0, c.size.x, c.size.y).contains(p)
    }

    fn cameras() -> Vec<OrbitCamera> {
        let mut v = vec![OrbitCamera::default()];
        for yaw in 0..8 {
            for pitch in [0.0, 0.5, 1.0] {
                for zoom in [ZOOM_RANGE.0, 1.0, 2.0, ZOOM_RANGE.1] {
                    let (lo, hi) = PITCH_RANGE;
                    v.push(OrbitCamera {
                        yaw: yaw as f32 * std::f32::consts::FRAC_PI_4 + 0.1,
                        pitch: lo + (hi - lo) * pitch,
                        zoom,
                        pan: Vec2::ZERO,
                    });
                }
            }
        }
        v.push(OrbitCamera {
            zoom: 3.0,
            pan: vec2(-6.0, 2.0),
            ..OrbitCamera::default()
        });
        v
    }

    /// The dungeon with no units. `Encounter::with_units` recurses forever on an empty unit list,
    /// so build with two units and drop them.
    fn bare_encounter() -> Encounter {
        let mut g = encounter_with(vec![
            Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(2, Kind::DRONE, Hex::from_offset(12, 1)),
        ]);
        g.units.clear();
        g
    }

    fn encounter_with(units: Vec<Unit>) -> Encounter {
        Encounter::with_units(Board::dungeon(), units, &mut Zero)
    }

    /// Gives unit `id` the turn.
    fn activate(encounter: &mut Encounter, id: UnitId) {
        encounter.phase = match stats(encounter.unit(id).unwrap().kind).side() {
            Side::Explorers => Phase::ExplorerActivation {
                unit: id,
                dice: vec![],
                selected_die: None,
                destiny_spent: 0,
            },
            Side::Enemies => Phase::EnemyActivation {
                unit: id,
                timer: 0.0,
                acted: false,
            },
        };
    }

    /// Runs `turns` until it has no goal left, as main.rs does each frame.
    fn settle(turns: &mut TurnCamera, cam: &mut OrbitCamera, f: &Framing) {
        for _ in 0..600 {
            turns.steer(cam, f, 1.0 / 60.0);
        }
        assert_eq!(turns.goal, None);
    }

    #[test]
    fn a_wide_picture_makes_a_card_wider_and_never_shorter() {
        let (square, wide) = (vec2(400.0, 400.0), vec2(600.0, 400.0));
        assert_eq!(card_width(0.3, square), card_height(0.3));
        assert_eq!(card_width(0.3, wide), 1.5 * card_height(0.3));
    }

    #[test]
    fn glide_reaches_the_goal_and_keeps_angle_and_zoom() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        let start = OrbitCamera::posed(1.0, 0.7, 2.0);
        let mut cam = start;
        let at = world_of(Hex::from_offset(3, 2));
        let first = cam.glide(&f, at, 1.0 / 60.0);
        assert!(!first, "one frame is only part of the way");
        while !cam.glide(&f, at, 1.0 / 60.0) {}
        assert!(cam.target(&f).distance(at) < 1e-4);
        assert_eq!(
            (cam.yaw, cam.pitch, cam.zoom),
            (start.yaw, start.pitch, start.zoom)
        );
    }

    #[test]
    fn turn_camera_goes_to_each_unit_whose_turn_starts() {
        let mut encounter = encounter_with(vec![
            Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(2, Kind::DRONE, Hex::from_offset(12, 1)),
        ]);
        let f = Framing::of(&encounter.board);
        let (mut turns, mut cam) = (TurnCamera::default(), OrbitCamera::default());
        for id in [1, 2] {
            activate(&mut encounter, id);
            turns.watch(&encounter);
            settle(&mut turns, &mut cam, &f);
            let at = world_of(encounter.unit(id).unwrap().pos);
            assert!(cam.target(&f).distance(at) < 1e-4, "unit {id}");
        }
    }

    #[test]
    fn turn_camera_follows_an_enemy_move_but_not_an_explorer_move() {
        let mut encounter = encounter_with(vec![
            Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(2, Kind::DRONE, Hex::from_offset(12, 1)),
        ]);
        let f = Framing::of(&encounter.board);
        let (mut turns, mut cam) = (TurnCamera::default(), OrbitCamera::default());
        for (id, to) in [(1, Hex::from_offset(2, 1)), (2, Hex::from_offset(10, 1))] {
            activate(&mut encounter, id);
            turns.watch(&encounter);
            settle(&mut turns, &mut cam, &f);
            let start = world_of(encounter.unit(id).unwrap().pos);
            encounter.units.iter_mut().find(|u| u.id == id).unwrap().pos = to;
            turns.watch(&encounter);
            settle(&mut turns, &mut cam, &f);
            let expected = if id == 1 { start } else { world_of(to) };
            assert!(cam.target(&f).distance(expected) < 1e-4, "unit {id}");
        }
    }

    #[test]
    fn stopping_leaves_the_camera_where_the_player_put_it() {
        let encounter = encounter_with(vec![
            Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1)),
            Unit::new(2, Kind::DRONE, Hex::from_offset(12, 1)),
        ]);
        let f = Framing::of(&encounter.board);
        let (mut turns, mut cam) = (TurnCamera::default(), OrbitCamera::default());
        turns.watch(&encounter);
        turns.stop();
        settle(&mut turns, &mut cam, &f);
        assert_eq!(cam, OrbitCamera::default());
    }

    /// A strike between neighbours and one from afar, each along a different line on the board.
    fn strikes() -> Vec<CloseLook> {
        let victim = Hex::from_offset(3, 3);
        let from = |hex| {
            let encounter = encounter_with(vec![
                Unit::new(1, Kind::Explorer, victim),
                Unit::new(2, Kind::NEGAVOLT, hex),
            ]);
            let on = |id| placement_of(&encounter, encounter.unit(id).unwrap());
            CloseLook {
                victim: on(1),
                attacker: on(2),
                push: 1.0,
                jolt: Vec2::ZERO,
                area: Rect::default(),
            }
        };
        victim
            .neighbors()
            .into_iter()
            .chain([Hex::from_offset(8, 5)])
            .map(from)
            .collect()
    }

    /// The view all the way in on `strike` at window size `w` by `h`, and the free area it uses.
    fn all_the_way_in(cam: OrbitCamera, strike: CloseLook, w: f32, h: f32) -> (View, Rect) {
        let hud = HudLayout::new(vec2(w, h), false);
        let area = hud.close_up_area();
        let f = Framing::of(&Board::dungeon());
        let view = cam.close_view(&f, hud.canvas(), &CloseLook { area, ..strike });
        (view, area)
    }

    /// The corners of the card of the unit at `p`, as drawn: square and facing the camera.
    fn card_corners(view: &View, p: &Placement) -> Vec<Vec2> {
        let height = card_height(p.radius);
        let right = screen_right(facing(p.base, view.eye)) * height / 2.0;
        let up = vec3(0.0, height, 0.0);
        [-right, right, up - right, up + right]
            .map(|corner| view.project(p.base + corner).unwrap())
            .to_vec()
    }

    #[test]
    fn a_close_view_not_pushed_in_is_the_players_own_view() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for cam in cameras() {
                for strike in strikes() {
                    let still = CloseLook {
                        push: 0.0,
                        area: c.stage,
                        ..strike
                    };
                    let close = cam.close_view(&f, c, &still);
                    assert_eq!(close.matrix(), cam.view(&f, c).matrix(), "{cam:?} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn the_struck_units_card_is_large_and_wholly_in_the_free_area() {
        for (w, h) in SCREENS {
            for yaw in 0..8 {
                let cam = OrbitCamera::posed(yaw as f32 * 0.8, DEFAULT_PITCH, 1.0);
                for strike in strikes() {
                    let (view, area) = all_the_way_in(cam, strike, w, h);
                    let corners = card_corners(&view, &strike.victim);
                    for &corner in &corners {
                        assert!(area.contains(corner), "{w}x{h} {corner:?} not in {area:?}");
                    }
                    let tall = (corners[0].y - corners[2].y) / area.h;
                    assert!(tall > 0.33, "{w}x{h}: only {tall} of the free height");
                }
            }
        }
    }

    #[test]
    fn a_neighbouring_attacker_stands_beside_the_unit_it_strikes_and_in_the_window() {
        for (w, h) in SCREENS {
            for yaw in 0..8 {
                let cam = OrbitCamera::posed(yaw as f32 * 0.8, DEFAULT_PITCH, 1.0);
                for strike in &strikes()[..6] {
                    let (view, area) = all_the_way_in(cam, *strike, w, h);
                    let struck = view.project(strike.victim.base).unwrap();
                    let by = view.project(strike.attacker.base).unwrap();
                    let apart = (by - struck).abs();
                    assert!(apart.y < 0.05 * apart.x, "{w}x{h} yaw {yaw}: {apart:?}");
                    let side = screen_right(facing(strike.attacker.base, view.eye));
                    for edge in [-1.0, 1.0] {
                        let edge = strike.attacker.base + side * edge * strike.attacker.radius;
                        let edge = view.project(edge).unwrap();
                        assert!((0.0..=w).contains(&edge.x), "{w}x{h} {edge:?}");
                    }
                    assert!(apart.x > 0.2 * area.h);
                }
            }
        }
    }

    #[test]
    fn pushing_in_never_loses_a_struck_unit_the_player_could_see() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        for cam in cameras() {
            for strike in strikes() {
                let middle = |push| {
                    let close = CloseLook {
                        push,
                        area: c.stage,
                        ..strike
                    };
                    cam.close_view(&f, c, &close).project(
                        strike.victim.base
                            + vec3(0.0, card_height(strike.victim.radius) / 2.0, 0.0),
                    )
                };
                if !middle(0.0).is_some_and(|p| c.stage.contains(p)) {
                    continue;
                }
                for step in 1..=20 {
                    let at = middle(step as f32 / 20.0);
                    assert!(
                        at.is_some_and(|p| on_window(p, &c)),
                        "{cam:?} step {step}: {at:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_zoomed_in_player_is_never_moved_back() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let cam = OrbitCamera::posed(0.0, DEFAULT_PITCH, ZOOM_RANGE.1);
        for strike in strikes() {
            let close = CloseLook {
                area: c.stage,
                ..strike
            };
            let middle =
                strike.victim.base + vec3(0.0, card_height(strike.victim.radius) / 2.0, 0.0);
            let near = cam.close_view(&f, c, &close).eye.distance(middle);
            let own = cam.view(&f, c).eye.distance(cam.target(&f));
            assert!(near < own + 1.0, "{near} vs {own}");
        }
    }

    #[test]
    fn hex_corners_match_cylinder_orientation() {
        let c = world_of(Hex::new(2, 1));
        let h = Hex::new(2, 1);
        for k in 0..6 {
            assert_eq!(hex_at(hex_corner(c, k, 0.97 * HEX_R)), h, "corner {k}");
            // Edge midpoints sit between corners; just past the edge is the neighbour.
            let mid = (hex_corner(c, k, HEX_R) + hex_corner(c, k + 1, HEX_R)) / 2.0;
            let inside = c + (mid - c) * 0.97;
            let outside = c + (mid - c) * 1.05;
            assert_eq!(hex_at(inside), h);
            assert_ne!(hex_at(outside), h);
        }
    }

    #[test]
    fn wall_span_runs_between_the_two_shared_corners() {
        let h = Hex::new(2, 1);
        let near = |p: Vec3, of: Hex| {
            (0..6).any(|k| hex_corner(world_of(of), k, HEX_R).distance(p) < 1e-5)
        };
        for n in h.neighbors() {
            let (from, to) = wall_span(Edge::between(h, n));
            for end in [from, to] {
                assert!(
                    near(end, h) && near(end, n),
                    "{end:?} is not a corner {h:?} and {n:?} share"
                );
            }
            assert!(
                (from.distance(to) - HEX_R).abs() < 1e-5,
                "both ends on one corner"
            );
        }
    }

    #[test]
    fn every_visible_hex_centre_and_offset_click_round_trips_at_every_angle_and_size() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        let mut checked = 0;
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for cam in cameras() {
                let view = cam.view(&f, c);
                for (hx, _) in encounter.board.cells() {
                    let centre = world_of(hx);
                    // A point well inside the tile but off-centre (0.6 of the radius, any corner).
                    for p in [centre, hex_corner(centre, 1, 0.6 * HEX_R)] {
                        let Some(px) = view.project(p).filter(|px| on_window(*px, &c)) else {
                            continue;
                        };
                        assert_eq!(
                            view.pick(px, &encounter),
                            Some(Pick::Hex(hx)),
                            "{cam:?} {w}x{h} {hx:?}"
                        );
                        checked += 1;
                    }
                }
            }
        }
        assert!(checked > 20_000, "{checked}");
    }

    #[test]
    fn zoomed_in_close_parts_of_the_floor_are_behind_the_eye_and_do_not_project() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        let c = canvas(1280.0, 800.0);
        let cam = OrbitCamera {
            pitch: PITCH_RANGE.0,
            zoom: ZOOM_RANGE.1,
            ..OrbitCamera::default()
        };
        let view = cam.view(&f, c);
        let behind = encounter
            .board
            .cells()
            .filter(|&(h, _)| view.project(world_of(h)).is_none())
            .count();
        assert!(
            behind > 0,
            "max zoom at low pitch should put the eye inside the board"
        );
        let ray = view.ray_at(c.stage.center());
        assert_eq!(view.project(ray.origin - ray.dir * 3.0), None);
    }

    #[test]
    fn max_zoom_shows_a_tile_about_four_times_larger_than_the_framed_view() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            let tile_px = |cam: OrbitCamera| {
                let view = cam.view(&f, c);
                let centre = vec3(f.centre.x, 0.0, f.centre.z);
                let a = view.project(centre).unwrap();
                let b = view.project(centre + vec3(HEX_R, 0.0, 0.0)).unwrap();
                a.distance(b)
            };
            let framed = OrbitCamera::framed(&f, &encounter.board, c);
            let mut close = framed;
            for _ in 0..100 {
                close.apply(
                    &CameraInput {
                        cursor: c.stage.center(),
                        wheel: 1.0,
                        ..Default::default()
                    },
                    0.016,
                    &f,
                    c,
                );
            }
            let ratio = tile_px(close) / tile_px(framed);
            assert!(
                ratio > 3.5,
                "{w}x{h}: only {ratio:.2}x (framed zoom {:.2})",
                framed.zoom
            );
        }
    }

    /// The pixel a player clicks to pick a unit: partway up its card.
    fn card_px(view: &View, p: &Placement) -> Vec2 {
        view.project(p.base + vec3(0.0, 0.6 * card_height(p.radius), 0.0))
            .unwrap()
    }

    #[test]
    fn cards_win_over_the_ground_behind_them() {
        // Explorer at the south edge of the west room; hex behind it (further from the camera,
        // lower z) is a floor hex the card hides at a low pitch.
        let front = Hex::from_offset(2, 3);
        let encounter = encounter_with(vec![Unit::new(1, Kind::Explorer, front)]);
        let f = Framing::of(&encounter.board);
        let cam = OrbitCamera {
            pitch: PITCH_RANGE.0 + 0.1,
            ..OrbitCamera::default()
        };
        let view = cam.view(&f, canvas(1280.0, 800.0));
        let aim = card_px(&view, &placements(&encounter)[0]);
        let ground = hex_at(view.floor_point(aim).unwrap());
        assert_ne!(
            ground, front,
            "the bare ground at that pixel is a different hex"
        );
        assert_eq!(encounter.board.terrain(ground), Some(Terrain::Open));
        assert_eq!(view.pick(aim, &encounter), Some(Pick::Unit(1)));
    }

    #[test]
    fn ground_beside_the_cards_on_an_occupied_tile_picks_the_hex() {
        let h = Hex::from_offset(2, 2);
        let encounter = encounter_with(vec![
            Unit::new(7, Kind::DRONE, h),
            Unit::new(8, Kind::DRONE, h),
        ]);
        let f = Framing::of(&encounter.board);
        let view = OrbitCamera::default().view(&f, canvas(1280.0, 800.0));
        let corner = view
            .project(hex_corner(world_of(h), 3, 0.85 * HEX_R))
            .unwrap();
        assert_eq!(view.pick(corner, &encounter), Some(Pick::Hex(h)));
    }

    #[test]
    fn every_stack_that_fits_lays_out_disjoint_footprints_inside_the_tile() {
        let mut rows: Vec<Vec<Size>> = Vec::new();
        let mut layer: Vec<Vec<Size>> = vec![vec![]];
        while !layer.is_empty() {
            layer = layer
                .iter()
                .flat_map(|r| Size::ALL.map(|s| [r.clone(), vec![s]].concat()))
                .filter(|r| fits(r.iter().copied()))
                .collect();
            rows.extend(layer.clone());
        }
        assert!(
            rows.contains(&vec![Size::Large])
                && rows.contains(&vec![Size::Small; 3])
                && rows.contains(&vec![Size::Medium, Size::Small])
        );
        let inscribed = TILE_SPAN / 2.0;
        for sizes in &rows {
            let footprints = row(sizes);
            for (i, &(x, r)) in footprints.iter().enumerate() {
                assert!(
                    x.abs() + r <= inscribed,
                    "{sizes:?}: footprint {i} leaves the tile"
                );
                for &(x2, r2) in &footprints[i + 1..] {
                    assert!((x2 - x).abs() >= r + r2, "{sizes:?}: footprints overlap");
                }
            }
        }
    }

    #[test]
    fn each_card_on_a_full_tile_is_pickable() {
        let h = Hex::from_offset(2, 2);
        let encounter = encounter_with(
            (5..8)
                .map(|id| Unit::new(id, Kind::DRONE, h))
                .chain([Unit::new(1, Kind::Explorer, Hex::from_offset(1, 1))])
                .collect(),
        );
        let f = Framing::of(&encounter.board);
        let on_h: Vec<Placement> = placements(&encounter)
            .into_iter()
            .filter(|p| p.hex == h)
            .collect();
        assert_eq!(on_h.len(), 3);
        for cam in [
            OrbitCamera::default(),
            OrbitCamera {
                pitch: PITCH_RANGE.1,
                ..OrbitCamera::default()
            },
        ] {
            let view = cam.view(&f, canvas(1280.0, 800.0));
            for p in &on_h {
                assert_eq!(
                    view.pick(card_px(&view, p), &encounter),
                    Some(Pick::Unit(p.id)),
                    "{cam:?}"
                );
            }
        }
    }

    #[test]
    fn void_and_below_horizon_clicks_pick_nothing() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        let cam = OrbitCamera {
            pitch: PITCH_RANGE.0,
            ..OrbitCamera::default()
        };
        let view = cam.view(&f, canvas(1280.0, 800.0));
        assert_eq!(view.pick(vec2(5.0, 5.0), &encounter), None, "sky");
        let far = view.project(world_of(Hex::from_offset(22, 6))).unwrap();
        assert_eq!(view.pick(far, &encounter), None, "beyond the floor");
    }

    #[test]
    fn clicking_a_blocked_hex_picks_nothing_and_its_open_neighbour_still_picks() {
        let blocked = Hex::from_offset(2, 2);
        let open = Hex::from_offset(3, 2);
        let mut encounter = bare_encounter();
        encounter.board = Board::new(
            encounter.board.cells().map(|(h, c)| {
                let terrain = if h == blocked {
                    Terrain::Blocked
                } else {
                    c.terrain
                };
                (h, Cell { terrain, ..c })
            }),
            [],
        );
        let f = Framing::of(&encounter.board);
        let view = OrbitCamera::default().view(&f, canvas(1280.0, 800.0));
        assert_eq!(
            view.pick(view.project(world_of(blocked)).unwrap(), &encounter),
            None
        );
        assert_eq!(
            view.pick(view.project(world_of(open)).unwrap(), &encounter),
            Some(Pick::Hex(open))
        );
    }

    #[test]
    fn orbit_target_lands_on_stage_centre() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for cam in cameras() {
                let target = f.centre + vec3(cam.pan.x, 0.0, cam.pan.y);
                let p = cam.view(&f, c).project(target).unwrap();
                assert!(
                    p.distance(c.stage.center()) < 0.5,
                    "{p:?} vs {:?}",
                    c.stage.center()
                );
            }
        }
    }

    #[test]
    fn whole_board_is_inside_the_stage_at_zoom_one_from_any_angle() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for cam in cameras() {
                let view = OrbitCamera {
                    zoom: 1.0,
                    pan: Vec2::ZERO,
                    ..cam
                }
                .view(&f, c);
                for (hx, _) in encounter.board.cells() {
                    for k in 0..6 {
                        let p = view.project(hex_corner(world_of(hx), k, HEX_R)).unwrap();
                        assert!(
                            c.stage.contains(p),
                            "{cam:?} {w}x{h} {p:?} not in {:?}",
                            c.stage
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn framed_camera_fits_the_floor_tightly_at_every_window_size() {
        let encounter = bare_encounter();
        let f = Framing::of(&encounter.board);
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            let cam = OrbitCamera::framed(&f, &encounter.board, c);
            let view = cam.view(&f, c);
            let (mut lo, mut hi) = (f32::MAX, f32::MIN);
            for (hx, _) in encounter.board.cells() {
                for k in 0..6 {
                    let p = view.project(hex_corner(world_of(hx), k, HEX_R)).unwrap();
                    assert!(c.stage.contains(p), "{w}x{h} {p:?} not in {:?}", c.stage);
                    lo = lo.min(p.x);
                    hi = hi.max(p.x);
                }
            }
            assert!(
                (hi - lo) > 0.8 * c.stage.w,
                "{w}x{h}: spans {} of {}",
                hi - lo,
                c.stage.w
            );
        }
    }

    #[test]
    fn framed_camera_fits_generated_maps_tightly_and_leaves_room_to_zoom() {
        for seed in 0..30 {
            let board = map::generate(&mut Lcg(seed));
            let f = Framing::of(&board);
            for (w, h) in SCREENS {
                let c = canvas(w, h);
                let cam = OrbitCamera::framed(&f, &board, c);
                assert!(
                    cam.zoom * 3.5 < ZOOM_RANGE.1,
                    "seed {seed} {w}x{h}: framed at zoom {}",
                    cam.zoom
                );
                let view = cam.view(&f, c);
                let (mut lo, mut hi) = (vec2(f32::MAX, f32::MAX), vec2(f32::MIN, f32::MIN));
                for (hx, _) in board.cells() {
                    for k in 0..6 {
                        let p = view.project(hex_corner(world_of(hx), k, HEX_R)).unwrap();
                        assert!(
                            c.stage.contains(p),
                            "seed {seed} {w}x{h} {p:?} not in {:?}",
                            c.stage
                        );
                        lo = lo.min(p);
                        hi = hi.max(p);
                    }
                }
                let span = (hi - lo) / vec2(c.stage.w, c.stage.h);
                assert!(
                    span.max_element() > 0.8,
                    "seed {seed} {w}x{h}: spans {span:?} of the stage"
                );
            }
        }
    }

    #[test]
    fn camera_input_respects_limits_and_signs() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let mut cam = OrbitCamera::default();
        let before = cam;
        let apply = |cam: &mut OrbitCamera, input: CameraInput| cam.apply(&input, 0.016, &f, c);
        apply(
            &mut cam,
            CameraInput {
                cursor: vec2(400.0, 300.0),
                ..Default::default()
            },
        );
        assert_eq!(cam, before, "no input is a no-op");

        apply(
            &mut cam,
            CameraInput {
                orbit_drag_px: vec2(100.0, 0.0),
                ..Default::default()
            },
        );
        assert!(
            cam.yaw > std::f32::consts::PI,
            "drag right wraps to a negative yaw delta"
        );
        apply(
            &mut cam,
            CameraInput {
                orbit_drag_px: vec2(0.0, 100.0),
                ..Default::default()
            },
        );
        assert!(cam.pitch > before.pitch);
        apply(
            &mut cam,
            CameraInput {
                orbit_drag_px: vec2(0.0, 1e6),
                ..Default::default()
            },
        );
        assert_eq!(cam.pitch, PITCH_RANGE.1);
        apply(
            &mut cam,
            CameraInput {
                orbit_drag_px: vec2(0.0, -1e6),
                ..Default::default()
            },
        );
        assert_eq!(cam.pitch, PITCH_RANGE.0);

        for _ in 0..100 {
            apply(
                &mut cam,
                CameraInput {
                    wheel: 1.0,
                    ..Default::default()
                },
            );
        }
        assert_eq!(cam.zoom, ZOOM_RANGE.1);
        for _ in 0..100 {
            apply(
                &mut cam,
                CameraInput {
                    wheel: -1.0,
                    ..Default::default()
                },
            );
        }
        assert_eq!(cam.zoom, ZOOM_RANGE.0);
    }

    #[test]
    fn pan_and_zoom_stay_clamped_under_absurd_input() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for start in cameras() {
                let mut cam = start;
                let wild = CameraInput {
                    cursor: vec2(1.0, 0.1 * h),
                    pan_drag_px: vec2(-1e5, 1e5),
                    orbit_drag_px: vec2(3e4, -1e6),
                    wheel: 1e3,
                    key_zoom: 1.0,
                    key_pan: vec2(1.0, -1.0),
                    ..Default::default()
                };
                cam.apply(&wild, 10.0, &f, c);
                assert!((ZOOM_RANGE.0..=ZOOM_RANGE.1).contains(&cam.zoom), "{cam:?}");
                assert!(
                    (PITCH_RANGE.0..=PITCH_RANGE.1).contains(&cam.pitch),
                    "{cam:?}"
                );
                assert!(
                    cam.pan.abs().cmple(f.half_extents).all(),
                    "{cam:?} vs {:?}",
                    f.half_extents
                );
            }
        }
        let c = canvas(1280.0, 800.0);
        for drag in [vec2(150.0, 0.0), vec2(-150.0, 90.0), vec2(0.0, -120.0)] {
            let mut cam = OrbitCamera {
                zoom: 3.0,
                ..OrbitCamera::default()
            };
            for _ in 0..200 {
                let cursor = c.stage.center();
                cam.apply(
                    &CameraInput {
                        cursor,
                        pan_drag_px: drag,
                        ..Default::default()
                    },
                    0.016,
                    &f,
                    c,
                );
                let edge = c.stage.point() + vec2(5.0, 5.0);
                cam.apply(
                    &CameraInput {
                        cursor: edge,
                        wheel: 1.0,
                        ..Default::default()
                    },
                    0.016,
                    &f,
                    c,
                );
            }
            assert!(
                cam.pan.abs().cmple(f.half_extents + 1e-4).all(),
                "{drag:?}: {:?} vs {:?}",
                cam.pan,
                f.half_extents
            );
            assert!(
                cam.pan.abs().max_element() > 0.99 * f.half_extents.min_element(),
                "the drag reached a bound"
            );
        }
    }

    #[test]
    fn wheel_and_pinch_zoom_keep_the_floor_point_under_the_cursor() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            let s = c.stage;
            for start in [
                OrbitCamera::default(),
                OrbitCamera {
                    yaw: 2.1,
                    pitch: 0.45,
                    zoom: 2.0,
                    ..OrbitCamera::default()
                },
            ] {
                for cursor in [
                    s.center(),
                    s.center() + vec2(-0.2 * s.w, 0.1 * s.h),
                    s.center() + vec2(0.15 * s.w, -0.15 * s.h),
                ] {
                    let wheel = |wheel| CameraInput {
                        cursor,
                        wheel,
                        ..Default::default()
                    };
                    let pinch = |pinch_zoom| CameraInput {
                        cursor,
                        pinch_zoom,
                        ..Default::default()
                    };
                    for input in [wheel(1.0), wheel(-1.0), wheel(3.0), pinch(1.3), pinch(0.8)] {
                        let mut cam = start;
                        let before = cam.view(&f, c).floor_point(cursor).unwrap();
                        cam.apply(&input, 0.016, &f, c);
                        assert_ne!(cam.zoom, start.zoom);
                        let after = cam.view(&f, c).floor_point(cursor).unwrap();
                        assert!(
                            before.distance(after) < 1e-3,
                            "{w}x{h} {cursor:?} {before} -> {after}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn middle_drag_keeps_the_grabbed_floor_point_under_the_cursor() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        for start in [
            OrbitCamera::default(),
            OrbitCamera {
                yaw: 4.0,
                pitch: 0.5,
                zoom: 2.5,
                ..OrbitCamera::default()
            },
        ] {
            let mut cam = start;
            let grab = c.stage.center() + vec2(-40.0, 30.0);
            let to = grab + vec2(70.0, -25.0);
            let grabbed = cam.view(&f, c).floor_point(grab).unwrap();
            cam.apply(
                &CameraInput {
                    cursor: to,
                    pan_drag_px: to - grab,
                    ..Default::default()
                },
                0.016,
                &f,
                c,
            );
            let under = cam.view(&f, c).floor_point(to).unwrap();
            assert!(grabbed.distance(under) < 1e-3, "{grabbed} vs {under}");
        }
    }

    #[test]
    fn drag_right_moves_the_board_right_on_screen() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let front = world_of(Hex::from_offset(7, 11)); // a near-edge hex
        let mut cam = OrbitCamera::default();
        let x0 = cam.view(&f, c).project(front).unwrap().x;
        cam.apply(
            &CameraInput {
                orbit_drag_px: vec2(60.0, 0.0),
                ..Default::default()
            },
            0.016,
            &f,
            c,
        );
        let x1 = cam.view(&f, c).project(front).unwrap().x;
        assert!(x1 > x0, "{x0} -> {x1}");
    }

    /// Where the pre-move orbit target lands on screen after holding `key_pan` for `dt`.
    fn old_target_after(cam: OrbitCamera, key_pan: Vec2, dt: f32, f: &Framing, c: Canvas) -> Vec2 {
        let target = f.centre + vec3(cam.pan.x, 0.0, cam.pan.y);
        let mut moved = cam;
        moved.apply(
            &CameraInput {
                cursor: c.stage.center(),
                key_pan,
                ..Default::default()
            },
            dt,
            f,
            c,
        );
        moved.view(f, c).project(target).unwrap() - c.stage.center()
    }

    #[test]
    fn wasd_moves_the_view_toward_its_screen_direction_at_every_yaw() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        for yaw in 0..16 {
            for pitch in [PITCH_RANGE.0, DEFAULT_PITCH, PITCH_RANGE.1] {
                let cam = OrbitCamera::posed(
                    yaw as f32 * std::f32::consts::TAU / 16.0 + 0.05,
                    pitch,
                    2.0,
                );
                // The view moving toward screen-up carries the old centre down the screen, etc.
                for (key, board_goes) in [
                    (vec2(0.0, -1.0), vec2(0.0, 1.0)),
                    (vec2(0.0, 1.0), vec2(0.0, -1.0)),
                    (vec2(1.0, 0.0), vec2(-1.0, 0.0)),
                    (vec2(-1.0, 0.0), vec2(1.0, 0.0)),
                ] {
                    let d = old_target_after(cam, key, 0.05, &f, c);
                    assert!(
                        d.length() > 5.0,
                        "yaw {yaw} pitch {pitch} key {key}: barely moved {d}"
                    );
                    assert!(
                        d.normalize().dot(board_goes) > 0.999,
                        "yaw {yaw} pitch {pitch} key {key}: {d}"
                    );
                }
            }
        }
    }

    #[test]
    fn sideways_key_pan_slides_the_board_a_fixed_fraction_of_the_window_per_second_at_any_zoom() {
        let f = Framing::of(&Board::dungeon());
        for (w, h) in SCREENS {
            let c = canvas(w, h);
            for zoom in [ZOOM_RANGE.0, 1.0, 3.0, ZOOM_RANGE.1] {
                for pitch in [PITCH_RANGE.0, DEFAULT_PITCH, PITCH_RANGE.1] {
                    let cam = OrbitCamera::posed(1.3, pitch, zoom);
                    let px = old_target_after(cam, vec2(1.0, 0.0), 0.02, &f, c).length();
                    let want = KEY_PAN_SCREENS_PER_S * h * 0.02;
                    assert!(
                        (px - want).abs() < 0.02 * want,
                        "{w}x{h} zoom {zoom}: {px} px, want {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn diagonal_key_pan_is_no_faster_than_one_key() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let cam = OrbitCamera::posed(0.7, PITCH_RANGE.1, 2.0);
        let one = cam_pan_after(cam, vec2(1.0, 0.0), &f, c);
        let both = cam_pan_after(cam, vec2(1.0, -1.0), &f, c);
        assert!(
            (one.length() - both.length()).abs() < 1e-4,
            "{one} vs {both}"
        );
    }

    fn cam_pan_after(cam: OrbitCamera, key_pan: Vec2, f: &Framing, c: Canvas) -> Vec2 {
        let mut moved = cam;
        moved.apply(
            &CameraInput {
                key_pan,
                ..Default::default()
            },
            0.05,
            f,
            c,
        );
        moved.pan - cam.pan
    }

    #[test]
    fn a_held_pan_key_adds_its_slide_on_top_of_a_middle_drag_and_wheel_zoom() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let start = OrbitCamera {
            yaw: 4.0,
            pitch: 0.5,
            zoom: 2.5,
            ..OrbitCamera::default()
        };
        let grab = c.stage.center() + vec2(-40.0, 30.0);
        let to = grab + vec2(70.0, -25.0);
        let mouse = CameraInput {
            cursor: to,
            pan_drag_px: to - grab,
            wheel: 1.0,
            ..Default::default()
        };
        let (mut both, mut then_key) = (start, start);
        both.apply(
            &CameraInput {
                key_pan: vec2(1.0, -1.0),
                ..mouse
            },
            0.016,
            &f,
            c,
        );
        then_key.apply(&mouse, 0.016, &f, c);
        then_key.apply(
            &CameraInput {
                key_pan: vec2(1.0, -1.0),
                ..Default::default()
            },
            0.016,
            &f,
            c,
        );
        assert_eq!(both.zoom, then_key.zoom);
        assert!(
            both.pan.distance(then_key.pan) < 1e-4,
            "{both:?} vs {then_key:?}"
        );
    }

    #[test]
    fn held_pan_key_slides_along_the_world_box_edge() {
        let f = Framing::of(&Board::dungeon());
        let c = canvas(1280.0, 800.0);
        let mut cam = OrbitCamera::posed(std::f32::consts::FRAC_PI_4 * 3.0, DEFAULT_PITCH, 2.0);
        for _ in 0..600 {
            cam.apply(
                &CameraInput {
                    key_pan: vec2(0.0, -1.0),
                    ..Default::default()
                },
                0.016,
                &f,
                c,
            );
        }
        assert!(
            (cam.pan.abs() - f.half_extents).abs().max_element() < 1e-4,
            "{:?} vs {:?}",
            cam.pan,
            f.half_extents
        );

        let mut cam = OrbitCamera {
            pan: vec2(-f.half_extents.x, 0.0),
            ..OrbitCamera::posed(0.5, DEFAULT_PITCH, 2.0)
        };
        let before = cam.pan;
        cam.apply(
            &CameraInput {
                key_pan: vec2(0.0, -1.0),
                ..Default::default()
            },
            0.1,
            &f,
            c,
        );
        assert_eq!(cam.pan.x, before.x, "pinned on the bound axis");
        assert_ne!(cam.pan.y, before.y, "W still moves the free axis");
    }
}
