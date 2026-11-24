//! POC: Blackstone cover models laid out along cover edges as small ruins. Every piece is
//! grounded from its transformed mesh and checked against the pieces already placed, so
//! nothing passes through anything else; leaning pieces are slid into contact.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::hex::Edge;
use crate::view::wall_span;

const GLB: &str = "assets/cover/blackstone_cover.glb";
const ALBEDO: &str = "assets/cover/blackstone_cover_albedo.png";
const BRIGHTEN: f32 = 1.3;
const CHUNK_VERTS: usize = 19_000;
const CHUNK_INDICES: usize = 39_000;

/// Top of the tile inlays, where pieces stand.
pub const FLOOR_Y: f32 = 0.015;
/// Deepest a settled panel or pillar may sink into the floor.
pub const MAX_SINK: f32 = 0.01;
/// Air left between a leaning piece and what it leans on.
const GAP: f32 = 0.005;
/// Largest OBB overlap allowed between pieces that don't lean on each other.
pub const EPS: f32 = 0.003;
/// Every piece stays within this distance across its edge.
const BAND: f32 = 0.28;
const MAX_PANEL_H: f32 = 0.62;

/// A mesh recentred so its base centre is the origin. Panel_Hex's medallion is on +Z.
pub struct Piece {
    verts: Vec<(Vec3, Vec2, Vec3)>,
    indices: Vec<u16>,
    lo: Vec3,
    hi: Vec3,
    /// Vertex positions deduplicated on a 4 mm grid, for grounding and contact tests.
    pts: Vec<Vec3>,
}

pub struct Pieces(HashMap<String, Piece>);

impl Pieces {
    pub fn load() -> Pieces {
        let (doc, buffers, _) = gltf::import(GLB).expect("load cover glb");
        let mut pieces = HashMap::new();
        for node in doc.nodes() {
            let (Some(mesh), Some(name)) = (node.mesh(), node.name()) else {
                continue;
            };
            let prim = mesh.primitives().next().unwrap();
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let pos: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
            let nrm: Vec<[f32; 3]> = reader.read_normals().unwrap().collect();
            let uv: Vec<[f32; 2]> = reader.read_tex_coords(0).unwrap().into_f32().collect();
            let indices = reader
                .read_indices()
                .unwrap()
                .into_u32()
                .map(|i| i as u16)
                .collect();
            let mut verts: Vec<(Vec3, Vec2, Vec3)> = pos
                .iter()
                .zip(&uv)
                .zip(&nrm)
                .map(|((p, t), n)| (Vec3::from(*p), Vec2::from(*t), Vec3::from(*n)))
                .collect();
            let lo = verts.iter().fold(Vec3::MAX, |m, v| m.min(v.0));
            let hi = verts.iter().fold(Vec3::MIN, |m, v| m.max(v.0));
            let shift = vec3((lo.x + hi.x) / 2.0, lo.y, (lo.z + hi.z) / 2.0);
            for v in &mut verts {
                v.0 -= shift;
            }
            let mut seen = HashSet::new();
            let pts = verts
                .iter()
                .map(|v| v.0)
                .filter(|p| seen.insert((*p * 250.0).round().as_ivec3().to_array()))
                .collect();
            let piece = Piece {
                verts,
                indices,
                lo: lo - shift,
                hi: hi - shift,
                pts,
            };
            pieces.insert(name.to_string(), piece);
        }
        Pieces(pieces)
    }

    fn get(&self, name: &str) -> &Piece {
        &self.0[name]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Panel,
    Shard,
    Pillar,
    Rubble,
}

#[derive(Clone, Copy, Debug)]
pub struct Obb {
    c: Vec3,
    ax: [Vec3; 3],
    h: Vec3,
}

impl Obb {
    fn contains(&self, p: Vec3, grow: f32) -> bool {
        let d = p - self.c;
        (0..3).all(|i| d.dot(self.ax[i]).abs() <= self.h[i] + grow)
    }

    fn reach(&self, axis: Vec3) -> f32 {
        (0..3).map(|i| self.h[i] * self.ax[i].dot(axis).abs()).sum()
    }

    fn corners(&self) -> impl Iterator<Item = Vec3> + '_ {
        (0..8).map(move |k| {
            let sx = if k & 1 == 0 { -1.0 } else { 1.0 };
            let sy = if k & 2 == 0 { -1.0 } else { 1.0 };
            let sz = if k & 4 == 0 { -1.0 } else { 1.0 };
            self.c
                + self.ax[0] * (sx * self.h.x)
                + self.ax[1] * (sy * self.h.y)
                + self.ax[2] * (sz * self.h.z)
        })
    }
}

/// Separating-axis test. Returns the smallest overlap over all 15 axes: negative means apart.
pub fn overlap(a: &Obb, b: &Obb) -> f32 {
    let d = b.c - a.c;
    if d.length() > a.h.length() + b.h.length() {
        return -1.0;
    }
    let mut min = f32::MAX;
    let mut test = |axis: Vec3| {
        let o = a.reach(axis) + b.reach(axis) - d.dot(axis).abs();
        min = min.min(o);
    };
    for i in 0..3 {
        test(a.ax[i]);
        test(b.ax[i]);
        for bj in b.ax {
            let c = a.ax[i].cross(bj);
            if c.length_squared() > 1e-6 {
                test(c.normalize());
            }
        }
    }
    min
}

#[derive(Clone, Debug)]
pub struct Placed {
    pub name: String,
    #[allow(dead_code)]
    pub kind: Kind,
    pos: Vec3,
    pub rot: Quat,
    s: f32,
    pub obb: Obb,
}

#[derive(Default)]
pub struct Layout {
    pub placed: Vec<Placed>,
    /// Pieces deliberately resting on each other, lower index first.
    pub lean_pairs: HashSet<(usize, usize)>,
}

struct Frame {
    mid: Vec3,
    q: Quat,
}

impl Frame {
    fn of(e: Edge) -> Frame {
        let (from, to) = wall_span(e);
        let along = (to - from).normalize();
        let across = vec3(-along.z, 0.0, along.x);
        Frame {
            mid: (from + to) / 2.0,
            q: Quat::from_mat3(&Mat3::from_cols(along, Vec3::Y, across)),
        }
    }
    fn across(&self) -> Vec3 {
        self.q * Vec3::Z
    }
    fn along(&self) -> Vec3 {
        self.q * Vec3::X
    }
}

struct Builder<'a> {
    p: &'a Pieces,
    out: Layout,
}

impl Builder<'_> {
    fn world_verts<'b>(&'b self, pl: &'b Placed) -> impl Iterator<Item = Vec3> + 'b {
        self.p
            .get(&pl.name)
            .pts
            .iter()
            .map(move |&v| pl.pos + pl.rot * (v * pl.s))
    }

    /// A piece at edge-frame `t` (x along, z across), rotated by `local` in that frame, with its
    /// lowest transformed vertex `sink` below the floor.
    #[allow(clippy::too_many_arguments)]
    fn make(
        &self,
        name: &str,
        kind: Kind,
        f: &Frame,
        t: Vec3,
        local: Quat,
        s: f32,
        sink: f32,
    ) -> Placed {
        let piece = self.p.get(name);
        let rot = f.q * local;
        let low = piece
            .pts
            .iter()
            .map(|&v| (rot * (v * s)).y)
            .fold(f32::MAX, f32::min);
        let mut pos = f.mid + f.q * vec3(t.x, 0.0, t.z);
        pos.y = FLOOR_Y - low - sink;
        let obb = Obb {
            c: pos + rot * ((piece.lo + piece.hi) / 2.0 * s),
            ax: [rot * Vec3::X, rot * Vec3::Y, rot * Vec3::Z],
            h: (piece.hi - piece.lo) / 2.0 * s,
        };
        Placed {
            name: name.to_string(),
            kind,
            pos,
            rot,
            s,
            obb,
        }
    }

    fn clear(&self, c: &Placed, ignore: &[usize]) -> bool {
        self.out
            .placed
            .iter()
            .enumerate()
            .all(|(i, o)| ignore.contains(&i) || overlap(&c.obb, &o.obb) <= EPS)
    }

    fn in_band(&self, f: &Frame, c: &Placed) -> bool {
        let across = f.across();
        c.obb
            .corners()
            .all(|p| (p - f.mid).dot(across).abs() <= BAND)
    }

    /// True when any vertex of either piece is inside (or within `GAP` of) the other's box.
    fn touching(&self, a: &Placed, b: &Placed) -> bool {
        if overlap(&a.obb, &b.obb) < -GAP {
            return false;
        }
        self.world_verts(a).any(|p| b.obb.contains(p, GAP))
            || self.world_verts(b).any(|p| a.obb.contains(p, GAP))
    }

    /// Slides `at(u)` from `far` toward `near` and stops just before it touches `target`.
    /// None when it never reaches `target` or already touches at `far`.
    fn slide(
        &self,
        at: impl Fn(f32) -> Placed,
        target: usize,
        far: f32,
        near: f32,
    ) -> Option<Placed> {
        let t = &self.out.placed[target];
        if self.touching(&at(far), t) || !self.touching(&at(near), t) {
            return None;
        }
        let (mut free, mut hit) = (far, near);
        for _ in 0..16 {
            let m = (free + hit) / 2.0;
            if self.touching(&at(m), t) {
                hit = m;
            } else {
                free = m;
            }
        }
        Some(at(free))
    }

    fn push(&mut self, p: Placed) -> usize {
        self.out.placed.push(p);
        self.out.placed.len() - 1
    }

    fn lean(&mut self, a: usize, b: usize) {
        self.out.lean_pairs.insert((a.min(b), a.max(b)));
    }

    fn panel_scale(&self, name: &str, width: f32) -> f32 {
        let p = self.p.get(name);
        (width / (p.hi.x - p.lo.x)).min(MAX_PANEL_H / (p.hi.y - p.lo.y))
    }

    /// A panel standing on the edge with a little yaw, lean and sinking. Shifted toward the
    /// edge centre and shrunk until it fits, or dropped.
    fn upright(
        &mut self,
        f: &Frame,
        r: &mut Rand,
        name: &str,
        x: f32,
        width: f32,
        face: Quat,
    ) -> Option<usize> {
        let mut s = self.panel_scale(name, width);
        let mut x = x;
        let rot = Quat::from_rotation_y(r.range(-0.1, 0.1))
            * Quat::from_rotation_x(r.range(-0.08, 0.08))
            * Quat::from_rotation_z(r.range(-0.05, 0.05))
            * face;
        let z = r.range(-0.02, 0.02);
        let sink = r.range(0.0, MAX_SINK);
        for _ in 0..6 {
            let c = self.make(name, Kind::Panel, f, vec3(x, 0.0, z), rot, s, sink);
            if self.in_band(f, &c) && self.clear(&c, &[]) {
                return Some(self.push(c));
            }
            x *= 0.75;
            s *= 0.92;
        }
        None
    }

    /// A panel tipped sideways by `roll` toward `wall`, slid along the edge until it rests on it.
    #[allow(clippy::too_many_arguments)]
    fn tipped(
        &mut self,
        f: &Frame,
        r: &mut Rand,
        name: &str,
        wall: usize,
        width: f32,
        roll: f32,
        face: Quat,
    ) {
        let s = self.panel_scale(name, width);
        let wall_x = (self.out.placed[wall].obb.c - f.mid).dot(f.along());
        let dir = if wall_x <= 0.0 { 1.0 } else { -1.0 };
        let rot =
            Quat::from_rotation_y(r.range(-0.12, 0.12)) * Quat::from_rotation_z(-dir * roll) * face;
        let z = r.range(-0.03, 0.03);
        let at = |x: f32| self.make(name, Kind::Panel, f, vec3(x, 0.0, z), rot, s, 0.0);
        let Some(c) = self.slide(at, wall, wall_x + dir * 1.1, wall_x) else {
            return;
        };
        if self.in_band(f, &c) && self.clear(&c, &[wall]) {
            let i = self.push(c);
            self.lean(i, wall);
        }
    }

    /// A lattice shard on `side` (+1 or -1 across) leaning back onto `target`, either face out.
    #[allow(clippy::too_many_arguments)]
    fn shard(
        &mut self,
        f: &Frame,
        r: &mut Rand,
        target: usize,
        side: f32,
        x: f32,
        max_h: f32,
        tilt: f32,
    ) -> Option<usize> {
        let name = ["Shard_1", "Shard_2", "Shard_3", "Shard_4"][r.i(4)];
        let p = self.p.get(name);
        let t = &self.out.placed[target];
        let face_reach = side * (t.obb.c - f.mid).dot(f.across()) + t.obb.reach(f.across());
        let band_h = (BAND - 0.03 - face_reach) / tilt.sin();
        let fit = (max_h / tilt.cos()).min(band_h) / (p.hi.y - p.lo.y);
        let fit = fit.min(1.0);
        let s = fit * r.range(0.8, 1.0);
        if s < 0.25 {
            return None;
        }
        let flip = if r.f() < 0.5 {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_y(PI)
        };
        let rot = Quat::from_rotation_y(r.range(-0.12, 0.12))
            * Quat::from_rotation_x(-side * tilt)
            * Quat::from_rotation_z(r.range(-0.12, 0.12))
            * flip;
        let target_z = (self.out.placed[target].obb.c - f.mid).dot(f.across());
        let mut s = s;
        for k in 0..6 {
            let xk = x + [0.0, 0.1, -0.1, 0.0, 0.15, -0.15][k];
            if k == 3 {
                s *= 0.8;
            }
            let at = |z: f32| self.make(name, Kind::Shard, f, vec3(xk, 0.0, z), rot, s, 0.0);
            let Some(c) = self.slide(at, target, target_z + side * 0.5, target_z) else {
                continue;
            };
            if self.in_band(f, &c) && self.clear(&c, &[target]) {
                let i = self.push(c);
                self.lean(i, target);
                return Some(i);
            }
        }
        None
    }

    fn rubble_heap(&mut self, f: &Frame, r: &mut Rand, centre: Vec3) {
        let n = 3 + r.i(4);
        for _ in 0..n {
            let (name, s) = if r.f() < 0.12 {
                ("Capstone".to_string(), 0.35)
            } else {
                (format!("Rubble_{}", r.i(14)), r.range(0.6, 1.3))
            };
            let rot = Quat::from_euler(
                EulerRot::YXZ,
                r.range(0.0, 2.0 * PI),
                r.range(-0.5, 0.5),
                r.range(-0.5, 0.5),
            );
            for _ in 0..6 {
                let t = centre + vec3(r.range(-0.14, 0.14), 0.0, r.range(-0.07, 0.07));
                let c = self.make(&name, Kind::Rubble, f, t, rot, s, 0.0);
                if self.in_band(f, &c) && self.clear(&c, &[]) {
                    self.push(c);
                    break;
                }
            }
        }
    }

    fn top_of(&self, i: usize) -> f32 {
        self.out.placed[i]
            .obb
            .corners()
            .map(|p| p.y)
            .fold(f32::MIN, f32::max)
            - FLOOR_Y
    }

    fn x_of(&self, f: &Frame, i: usize) -> f32 {
        (self.out.placed[i].obb.c - f.mid).dot(f.along())
    }

    fn ruin(&mut self, f: &Frame, r: &mut Rand) {
        // Panels are finished on both faces; the sigil medallion (+Z) faces `face`.
        let face: f32 = if r.f() < 0.5 { 1.0 } else { -1.0 };
        let face_rot = if face > 0.0 {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_y(PI)
        };
        let mut walls: Vec<usize> = Vec::new();
        let mut heaps: Vec<Vec3> = Vec::new();
        let style = r.i(4);
        match style {
            0 => {
                let name = ["Panel_Hex", "Panel_Back"][r.i(2)];
                let (x, w) = (r.range(-0.08, 0.08), r.range(0.72, 0.84));
                walls.extend(self.upright(f, r, name, x, w, face_rot));
            }
            1 | 2 => {
                // A panel with a second tipped onto it: gently (1) or nearly toppled (2).
                let steep = style == 2;
                let n1 = ["Panel_Hex", "Panel_Back", "Panel_Fallen"][r.i(3)];
                let x1 = r.range(-0.3, -0.15) * if r.f() < 0.5 { 1.0 } else { -1.0 };
                let w1 = r.range(0.46, 0.54);
                if let Some(w) = self.upright(f, r, n1, x1, w1, face_rot) {
                    walls.push(w);
                    let n2 = ["Panel_Hex", "Panel_Fallen"][r.i(2)];
                    let roll = if steep {
                        r.range(0.9, 1.2)
                    } else {
                        r.range(0.25, 0.5)
                    };
                    let w2 = r.range(0.42, 0.5);
                    self.tipped(f, r, n2, w, w2, roll, face_rot);
                    heaps.push(vec3(-x1 * 0.8, 0.0, face * 0.17));
                }
            }
            _ => {
                for x in [-0.26f32, 0.27] {
                    let name = ["Panel_Hex", "Panel_Back", "Panel_Fallen"][r.i(3)];
                    let x = x + r.range(-0.04, 0.04);
                    let w = r.range(0.44, 0.52);
                    walls.extend(self.upright(f, r, name, x, w, face_rot));
                }
            }
        }
        if walls.is_empty() {
            return;
        }
        // One to three shards per wall, on either face, each sometimes carrying a chain of
        // one or two smaller shards leaning on it.
        for &w in &walls.clone() {
            let half = self.out.placed[w].obb.h.x;
            for _ in 0..1 + r.i(3) {
                let side = if r.f() < 0.5 { 1.0 } else { -1.0 };
                let x = self.x_of(f, w) + half * r.range(-0.7, 0.7);
                let max_h = self.top_of(w) - 0.03;
                let mut tilt = r.range(0.26, 0.45);
                let Some(mut t) = self.shard(f, r, w, side, x, max_h, tilt) else {
                    continue;
                };
                if r.f() < 0.4 {
                    heaps.push(vec3(x, 0.0, side * 0.19));
                }
                for _ in 0..2 {
                    if r.f() > 0.55 {
                        break;
                    }
                    tilt += r.range(0.15, 0.3);
                    let x = self.x_of(f, t) + r.range(-0.08, 0.08);
                    let max_h = self.top_of(t) * 0.75;
                    match self.shard(f, r, t, side, x, max_h, tilt) {
                        Some(i) => t = i,
                        None => break,
                    }
                }
            }
        }
        let back = if r.f() < 0.5 { 1.0 } else { -1.0 };
        if heaps.is_empty() || r.f() < 0.5 {
            heaps.push(vec3(r.range(-0.35, 0.35), 0.0, back * 0.19));
        }
        for h in heaps.into_iter().take(2) {
            self.rubble_heap(f, r, h);
        }
    }
}

/// Lays out every cover edge. Deterministic: all variation is seeded from the edge or corner.
pub fn layout(pieces: &Pieces, edges: &[Edge]) -> Layout {
    let mut b = Builder {
        p: pieces,
        out: Layout::default(),
    };
    let key = |c: Vec3| ((c.x * 100.0).round() as i32, (c.z * 100.0).round() as i32);
    let mut corners: HashMap<(i32, i32), Vec<(Edge, Vec3)>> = HashMap::new();
    for &e in edges {
        let (from, to) = wall_span(e);
        corners.entry(key(from)).or_default().push((e, from));
        corners.entry(key(to)).or_default().push((e, to));
    }
    // Pillars first, where a run ends or turns, and only some of those.
    let mut keys: Vec<_> = corners.keys().copied().collect();
    keys.sort();
    for k in keys {
        let at = &corners[&k];
        // Hex edges always meet at 120°, so a run "turns" at every corner. Pillars go at run
        // ends and junctions, and only rarely along a run.
        let chance = if at.len() == 2 { 0.08 } else { 0.6 };
        let mut r = Rand::new(
            (k.0 as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (k.1 as i64 as u64),
        );
        if r.f() > chance {
            continue;
        }
        let f = Frame::of(at[0].0);
        let t = (at[0].1 - f.mid).dot(f.along());
        let name = ["Pillar_A", "Pillar_B", "Pillar_Broken", "Pillar_Broken"][r.i(4)];
        let rot =
            Quat::from_rotation_y(r.range(-0.6, 0.6)) * Quat::from_rotation_z(r.range(-0.05, 0.05));
        let c = b.make(
            name,
            Kind::Pillar,
            &f,
            vec3(t, 0.0, 0.0),
            rot,
            r.range(0.42, 0.5),
            r.range(0.0, MAX_SINK),
        );
        if b.clear(&c, &[]) {
            b.push(c);
        }
    }
    for &e in edges {
        let [a, h] = e.hexes();
        let mut r = Rand::new(
            (a.q as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ (a.r as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                ^ (h.q as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
                ^ (h.r as i64 as u64).wrapping_mul(0x27D4_EB2F_1656_67C5),
        );
        b.ruin(&Frame::of(e), &mut r);
    }
    b.out
}

pub struct CoverModels {
    pieces: Pieces,
    texture: Texture2D,
    /// World-space cover geometry for `built_for`, merged into chunks under the batch limit.
    chunks: RefCell<Vec<Mesh>>,
    built_for: RefCell<Vec<Edge>>,
}

impl CoverModels {
    pub async fn load() -> CoverModels {
        let pieces = Pieces::load();
        let mut image = load_image(ALBEDO).await.expect("load cover albedo");
        for px in image.bytes.as_chunks_mut::<4>().0 {
            for c in &mut px[..3] {
                *c = ((*c as f32 / 255.0).powf(0.8) * BRIGHTEN * 255.0).min(255.0) as u8;
            }
        }
        let texture = Texture2D::from_image(&image);
        texture.set_filter(FilterMode::Linear);
        crate::lighting::build_mipmaps(&texture);
        gl_set_drawcall_buffer_capacity(20_000, 40_000);
        CoverModels {
            pieces,
            texture,
            chunks: RefCell::new(Vec::new()),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Appends a placed piece in world space, splitting by triangle across chunks so a piece
    /// bigger than one batch (Panel_Hex is about 31k vertices) still fits.
    fn append(&self, pl: &Placed) {
        let piece = self.pieces.get(&pl.name);
        let mut chunks = self.chunks.borrow_mut();
        let mut remap: HashMap<u16, u16> = HashMap::new();
        for tri in piece.indices.as_chunks::<3>().0 {
            let full = chunks.last().is_none_or(|m| {
                m.vertices.len() + 3 > CHUNK_VERTS || m.indices.len() + 3 > CHUNK_INDICES
            });
            if full {
                chunks.push(Mesh {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    texture: Some(self.texture.clone()),
                });
                remap.clear();
            }
            let m = chunks.last_mut().unwrap();
            for &i in tri {
                let j = *remap.entry(i).or_insert_with(|| {
                    let (p, uv, n) = piece.verts[i as usize];
                    m.vertices.push(Vertex {
                        position: pl.pos + pl.rot * (p * pl.s),
                        uv,
                        color: [255; 4],
                        normal: (pl.rot * n).extend(1.0),
                    });
                    (m.vertices.len() - 1) as u16
                });
                m.indices.push(j);
            }
        }
    }

    /// Draws the cover for `edges`, rebuilding the cached geometry only when the edges change.
    pub fn draw(&self, edges: impl Iterator<Item = Edge>) {
        let edges: Vec<Edge> = edges.collect();
        if *self.built_for.borrow() != edges {
            let t = std::time::Instant::now();
            self.chunks.borrow_mut().clear();
            for pl in &layout(&self.pieces, &edges).placed {
                self.append(pl);
            }
            *self.built_for.borrow_mut() = edges;
            eprintln!(
                "cover built in {:.1} ms",
                t.elapsed().as_secs_f64() * 1000.0
            );
        }
        let t = std::time::Instant::now();
        for m in self.chunks.borrow().iter() {
            crate::prof::count(m.vertices.len(), m.indices.len());
            draw_mesh(m);
        }
        crate::prof::add("cover draw", t);
    }
}

/// splitmix64, seeded per edge so every run lays the same ruins.
struct Rand(u64);

impl Rand {
    fn new(seed: u64) -> Rand {
        let mut r = Rand(seed ^ 0x5851_F42D_4C95_7F2D);
        r.next();
        r
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.f()
    }
    fn i(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Game;
    use crate::rng::doubles::Lcg;

    #[test]
    fn panel_hex_medallion_is_its_most_plus_z_point() {
        let p = Pieces::load();
        let p = p.get("Panel_Hex");
        let front = p
            .verts
            .iter()
            .max_by(|a, b| a.0.z.total_cmp(&b.0.z))
            .unwrap()
            .0;
        assert!(
            front.y > 0.2 && front.y < 0.6,
            "most +Z vertex at height {}, not on the medallion",
            front.y
        );
    }

    #[test]
    fn ruins_dont_clip_or_sink() {
        let pieces = Pieces::load();
        for seed in [1u64, 2, 3, 7, 11] {
            let game = Game::new(&mut Lcg(seed));
            let edges: Vec<Edge> = game.board.cover_edges().collect();
            let l = layout(&pieces, &edges);
            for k in [Kind::Panel, Kind::Shard, Kind::Pillar, Kind::Rubble] {
                let n = l.placed.iter().filter(|p| p.kind == k).count();
                eprintln!("seed {seed}: {} edges, {k:?} {n}", edges.len());
            }
            assert!(
                l.placed.len() > 3 * edges.len(),
                "seed {seed}: only {} pieces",
                l.placed.len()
            );
            for (i, a) in l.placed.iter().enumerate() {
                for (j, b) in l.placed.iter().enumerate().skip(i + 1) {
                    if l.lean_pairs.contains(&(i, j)) {
                        continue;
                    }
                    let o = overlap(&a.obb, &b.obb);
                    assert!(
                        o <= EPS,
                        "seed {seed}: {} and {} overlap by {o}",
                        a.name,
                        b.name
                    );
                }
                let low = pieces
                    .get(&a.name)
                    .verts
                    .iter()
                    .map(|v| (a.pos + a.rot * (v.0 * a.s)).y)
                    .fold(f32::MAX, f32::min);
                assert!(
                    low >= FLOOR_Y - MAX_SINK - 1e-4,
                    "seed {seed}: {} sunk to {low}",
                    a.name
                );
                if a.kind == Kind::Rubble {
                    assert!(
                        low >= FLOOR_Y - 1e-4,
                        "seed {seed}: {} buried at {low}",
                        a.name
                    );
                }
            }
        }
    }
}
