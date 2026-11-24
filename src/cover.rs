//! POC: textured Blackstone cover models drawn along cover edges, loaded from the glTF set.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f32::consts::{PI, TAU};

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::hex::Edge;
use crate::view::wall_span;

const GLB: &str = "assets/cover/blackstone_cover.glb";
const ALBEDO: &str = "assets/cover/blackstone_cover_albedo.png";

/// Each piece in its own node space: width along X, base on y = 0, depth along Z.
struct Piece {
    verts: Vec<(Vec3, Vec2, Vec3)>,
    indices: Vec<u16>,
}

pub struct CoverModels {
    pieces: HashMap<String, Piece>,
    texture: Texture2D,
    /// World-space cover geometry for `built_for`, merged into chunks under the batch limit.
    chunks: RefCell<Vec<Mesh>>,
    built_for: RefCell<Vec<Edge>>,
}

const CHUNK_VERTS: usize = 19_000;
const CHUNK_INDICES: usize = 39_000;

const BRIGHTEN: f32 = 1.3;

impl CoverModels {
    pub async fn load() -> CoverModels {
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
            let verts = pos
                .iter()
                .zip(&uv)
                .zip(&nrm)
                .map(|((p, t), n)| (Vec3::from(*p), Vec2::from(*t), Vec3::from(*n)))
                .collect();
            let mut piece = Piece { verts, indices };
            let lo = piece.verts.iter().fold(Vec3::MAX, |m, v| m.min(v.0));
            let hi = piece.verts.iter().fold(Vec3::MIN, |m, v| m.max(v.0));
            let shift = vec3((lo.x + hi.x) / 2.0, lo.y, (lo.z + hi.z) / 2.0);
            for v in &mut piece.verts {
                v.0 -= shift;
            }
            pieces.insert(name.to_string(), piece);
        }
        let mut image = load_image(ALBEDO).await.expect("load cover albedo");
        for px in image.bytes.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c = ((*c as f32 / 255.0).powf(0.8) * BRIGHTEN * 255.0).min(255.0) as u8;
            }
        }
        let texture = Texture2D::from_image(&image);
        texture.set_filter(FilterMode::Linear);
        gl_set_drawcall_buffer_capacity(20_000, 40_000);
        CoverModels {
            pieces,
            texture,
            chunks: RefCell::new(Vec::new()),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Draws `name` in the edge frame (x along the edge, y up, z across), rotated by `rot`,
    /// scaled by `s`, its base centre placed at `t` in that frame.
    fn place(&self, name: &str, f: &Frame, t: Vec3, rot: Quat, s: f32) {
        let piece = &self.pieces[name];
        let to_world = |v: Vec3| f.along * v.x + Vec3::Y * v.y + f.across * v.z;
        let origin = f.mid + to_world(t);
        let mut chunks = self.chunks.borrow_mut();
        let fits = chunks.last().is_some_and(|m| {
            m.vertices.len() + piece.verts.len() <= CHUNK_VERTS
                && m.indices.len() + piece.indices.len() <= CHUNK_INDICES
        });
        if !fits {
            chunks.push(Mesh {
                vertices: Vec::new(),
                indices: Vec::new(),
                texture: Some(self.texture.clone()),
            });
        }
        let m = chunks.last_mut().unwrap();
        let base = m.vertices.len() as u16;
        m.vertices
            .extend(piece.verts.iter().map(|&(p, uv, n)| Vertex {
                position: origin + to_world(rot * (p * s)),
                uv,
                color: [255; 4],
                normal: to_world(rot * n).extend(1.0),
            }));
        m.indices.extend(piece.indices.iter().map(|i| base + i));
    }

    /// Draws the cover for `edges`, rebuilding the cached geometry only when the edges change.
    pub fn draw(&self, edges: impl Iterator<Item = Edge>) {
        let edges: Vec<Edge> = edges.collect();
        if *self.built_for.borrow() != edges {
            let t = std::time::Instant::now();
            self.chunks.borrow_mut().clear();
            self.build(&edges);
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

    fn build(&self, edges: &[Edge]) {
        let key = |c: Vec3| ((c.x * 100.0).round() as i32, (c.z * 100.0).round() as i32);
        let mut corners: HashMap<(i32, i32), Vec<Vec3>> = HashMap::new();
        for &e in edges {
            let (from, to) = wall_span(e);
            corners
                .entry(key(from))
                .or_default()
                .push((to - from).normalize());
            corners
                .entry(key(to))
                .or_default()
                .push((from - to).normalize());
        }
        let mut pillars_done = HashSet::new();
        for &e in edges {
            let (from, to) = wall_span(e);
            let along = (to - from).normalize();
            let f = Frame {
                mid: (from + to) / 2.0,
                along,
                across: vec3(-along.z, 0.0, along.x),
            };
            let [a, b] = e.hexes();
            let mut r = Rand::new(
                (a.q as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (a.r as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
                    ^ (b.q as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9)
                    ^ (b.r as i64 as u64).wrapping_mul(0x27D4_EB2F_1656_67C5),
            );
            self.ruin(&f, &mut r);
            for c in [from, to] {
                let dirs = &corners[&key(c)];
                let end = dirs.len() == 1;
                let turn = dirs.len() >= 2 && dirs[0].dot(dirs[1]) > -0.9;
                if (end || turn) && pillars_done.insert(key(c)) && r.f() < 0.65 {
                    let name = ["Pillar_A", "Pillar_B", "Pillar_Broken", "Pillar_Broken"][r.i(4)];
                    let t = (c - f.mid).dot(f.along);
                    let rot = Quat::from_rotation_y(r.range(-0.6, 0.6))
                        * Quat::from_rotation_z(r.range(-0.06, 0.06));
                    self.place(
                        name,
                        &f,
                        vec3(t, -0.03, r.range(-0.05, 0.05)),
                        rot,
                        r.range(0.42, 0.52),
                    );
                }
            }
        }
    }

    /// One edge's ruin: back-layer panels, shards leaning on them, rubble heaps.
    fn ruin(&self, f: &Frame, r: &mut Rand) {
        // Sigil (+z of the panel mesh) faces `face`; shards always cover the plain back.
        let face: f32 = if r.f() < 0.5 { 1.0 } else { -1.0 };
        let face_rot = if face > 0.0 {
            Quat::IDENTITY
        } else {
            Quat::from_rotation_y(PI)
        };
        let mut heaps: Vec<Vec3> = Vec::new();
        let style = r.i(4);
        match style {
            0 => {
                // One wide panel, slightly crooked.
                let name = ["Panel_Hex", "Panel_Fallen"][r.i(2)];
                let s = 0.75 / self.width_of(name) * r.range(0.95, 1.12);
                self.upright(
                    name,
                    f,
                    vec3(r.range(-0.08, 0.08), 0.0, 0.0),
                    face_rot,
                    s,
                    r,
                );
            }
            1 => {
                // Two smaller panels, the second leaning sideways onto the first.
                let n1 = ["Panel_Hex", "Panel_Back", "Panel_Fallen"][r.i(3)];
                let s1 = 0.50 / self.width_of(n1) * r.range(0.9, 1.1);
                let x1 = r.range(-0.32, -0.18);
                self.upright(n1, f, vec3(x1, 0.0, 0.0), face_rot, s1, r);
                let n2 = ["Panel_Hex", "Panel_Fallen"][r.i(2)];
                let s2 = 0.48 / self.width_of(n2) * r.range(0.85, 1.05);
                let roll = r.range(0.25, 0.45);
                let rot = Quat::from_rotation_y(r.range(-0.15, 0.15))
                    * Quat::from_rotation_z(roll)
                    * face_rot;
                self.place(
                    n2,
                    f,
                    vec3(x1 + 0.52, -0.02, face * r.range(-0.03, 0.05)),
                    rot,
                    s2,
                );
                heaps.push(vec3(x1 + 0.6, 0.0, face * 0.12));
            }
            2 => {
                // A stump panel with a fallen one lying out from the wall.
                let n1 = ["Panel_Back", "Panel_Hex"][r.i(2)];
                let s1 = 0.55 / self.width_of(n1) * r.range(0.9, 1.05);
                let x1 = r.range(-0.25, 0.0);
                self.upright(n1, f, vec3(x1, 0.0, 0.0), face_rot, s1, r);
                let s2 = 0.36 / self.width_of("Panel_Fallen");
                let fall = r.range(0.7, 0.95);
                let rot = Quat::from_rotation_y(r.range(-0.4, 0.4))
                    * Quat::from_rotation_x(face * fall)
                    * face_rot;
                self.place(
                    "Panel_Fallen",
                    f,
                    vec3(x1 + 0.45, -0.02, face * 0.02),
                    rot,
                    s2,
                );
                heaps.push(vec3(x1 + 0.45, 0.0, face * 0.2));
            }
            _ => {
                // Two panels in a slightly broken line.
                for (i, x) in [-0.25f32, 0.27].into_iter().enumerate() {
                    let name = ["Panel_Hex", "Panel_Back", "Panel_Fallen"][r.i(3)];
                    let s = 0.48 / self.width_of(name) * r.range(0.88, 1.1);
                    let z = if i == 0 { 0.0 } else { r.range(-0.04, 0.04) };
                    self.upright(
                        name,
                        f,
                        vec3(x + r.range(-0.04, 0.04), 0.0, z),
                        face_rot,
                        s,
                        r,
                    );
                }
            }
        }
        // Shards on the back side always, sometimes on the sigil side too.
        let back = -face;
        let count = 2 + r.i(2);
        let front_shard = r.f() < 0.35;
        for k in 0..count {
            let side = if k == 2 && front_shard { face } else { back };
            let name = ["Shard_1", "Shard_2", "Shard_3", "Shard_4"][r.i(4)];
            let s = if side == back {
                r.range(0.75, 1.0)
            } else {
                r.range(0.5, 0.7)
            };
            let x = if k == 0 {
                r.range(-0.4, -0.05)
            } else if k == 1 {
                r.range(0.05, 0.4)
            } else {
                r.range(-0.4, 0.4)
            };
            let tilt = r.range(0.26, 0.6);
            let h = self.height_of(name) * s;
            let z = side * (0.08 + h * tilt.sin() * 0.85).min(0.25);
            let rot = Quat::from_rotation_y(r.range(-0.45, 0.45))
                * Quat::from_rotation_x(-side * tilt)
                * Quat::from_rotation_z(r.range(-0.2, 0.2));
            self.place(name, f, vec3(x, -0.02, z), rot, s);
            if r.f() < 0.5 {
                heaps.push(vec3(x, 0.0, side * 0.2));
            }
        }
        if heaps.is_empty() || r.f() < 0.5 {
            heaps.push(vec3(r.range(-0.4, 0.4), 0.0, back * 0.18));
        }
        for h in heaps.iter().take(2) {
            let n = 3 + r.i(4);
            for _ in 0..n {
                let name = if r.f() < 0.12 {
                    "Capstone".to_string()
                } else {
                    format!("Rubble_{}", r.i(14))
                };
                let rot = Quat::from_euler(
                    EulerRot::YXZ,
                    r.range(0.0, TAU),
                    r.range(-0.5, 0.5),
                    r.range(-0.5, 0.5),
                );
                let off = vec3(r.range(-0.1, 0.1), -0.01, r.range(-0.05, 0.05));
                let mut p = *h + off;
                p.z = p.z.clamp(-0.25, 0.25);
                let s = if name == "Capstone" {
                    0.35
                } else {
                    r.range(0.6, 1.3)
                };
                self.place(&name, f, p, rot, s);
            }
        }
    }

    /// A panel standing on the edge with a little yaw, lean and sinking.
    fn upright(&self, name: &str, f: &Frame, t: Vec3, face_rot: Quat, s: f32, r: &mut Rand) {
        let rot = Quat::from_rotation_y(r.range(-0.17, 0.17))
            * Quat::from_rotation_x(r.range(-0.2, 0.2))
            * Quat::from_rotation_z(r.range(-0.06, 0.06))
            * face_rot;
        self.place(name, f, t - vec3(0.0, r.range(0.0, 0.06), 0.0), rot, s);
    }

    fn height_of(&self, name: &str) -> f32 {
        self.pieces[name]
            .verts
            .iter()
            .fold(0.0f32, |m, v| m.max(v.0.y))
    }

    fn width_of(&self, name: &str) -> f32 {
        let xs = self.pieces[name].verts.iter().map(|(p, _, _)| p.x);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        hi - lo
    }
}

struct Frame {
    mid: Vec3,
    along: Vec3,
    across: Vec3,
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
