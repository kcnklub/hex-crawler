//! POC: textured Blackstone cover models drawn along cover edges, loaded from the glTF set.

use std::collections::{HashMap, HashSet};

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
}

const PANELS: [&str; 4] = ["Panel_Hex", "Shard_1", "Panel_Hex", "Shard_2"];
const PANEL_WIDTH: f32 = 0.80;
const PILLAR_SCALE: f32 = 0.55;
const RUBBLE_SCALE: f32 = 1.0;
const BRIGHTEN: f32 = 1.5;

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
            pieces.insert(name.to_string(), Piece { verts, indices });
        }
        let mut image = load_image(ALBEDO).await.expect("load cover albedo");
        for px in image.bytes.chunks_exact_mut(4) {
            for c in &mut px[..3] {
                *c = ((0.10 + (*c as f32 / 255.0).powf(0.7) * BRIGHTEN) * 255.0).min(255.0) as u8;
            }
        }
        let texture = Texture2D::from_image(&image);
        texture.set_filter(FilterMode::Linear);
        gl_set_drawcall_buffer_capacity(20_000, 40_000);
        CoverModels { pieces, texture }
    }

    /// Draws `name` with its local X along `along`, Y up, scaled by `s`, base centred at `at`.
    fn draw_piece(&self, name: &str, at: Vec3, along: Vec3, s: f32) {
        let piece = &self.pieces[name];
        let across = vec3(-along.z, 0.0, along.x);
        let light = vec3(-0.4, 0.8, 0.45).normalize();
        let vertices = piece
            .verts
            .iter()
            .map(|&(p, uv, n)| {
                let w = at + along * (p.x * s) + Vec3::Y * (p.y * s) + across * (p.z * s);
                let n = along * n.x + Vec3::Y * n.y + across * n.z;
                let l = 0.45 + 0.55 * n.dot(light).max(0.0);
                Vertex::new2(w, uv, Color::new(l, l, l, 1.0))
            })
            .collect();
        draw_mesh(&Mesh {
            vertices,
            indices: piece.indices.clone(),
            texture: Some(self.texture.clone()),
        });
    }

    pub fn draw(&self, edges: impl Iterator<Item = Edge>) {
        let mut corners = HashSet::new();
        for e in edges {
            let (from, to) = wall_span(e);
            let along = (to - from).normalize();
            let mid = (from + to) / 2.0;
            let [a, b] = e.hexes();
            let seed = (a.q * 73 + a.r * 37 + b.q * 19 + b.r * 11).unsigned_abs() as usize;
            let forced = std::env::var("COVER_PIECE").ok();
            let name = forced.as_deref().unwrap_or(PANELS[seed % PANELS.len()]);
            let width = self.width_of(name);
            self.draw_piece(name, mid, along, PANEL_WIDTH / width);
            for c in [from, to] {
                let key = ((c.x * 100.0).round() as i32, (c.z * 100.0).round() as i32);
                if corners.insert(key) {
                    let pillar = if seed % 3 == 0 {
                        "Pillar_A"
                    } else {
                        "Pillar_Broken"
                    };
                    self.draw_piece(pillar, c, along, PILLAR_SCALE);
                }
            }
            let across = vec3(-along.z, 0.0, along.x);
            for k in 0..2 {
                let r = (seed / 4 + k * 5) % 14;
                let side = if k == 0 { 1.0 } else { -1.0 };
                let offset = along * (0.25 - 0.5 * k as f32) + across * (0.12 * side);
                self.draw_piece(
                    &format!("Rubble_{r}"),
                    mid + offset + vec3(0.0, 0.03, 0.0),
                    along,
                    RUBBLE_SCALE,
                );
            }
        }
    }

    fn width_of(&self, name: &str) -> f32 {
        let xs = self.pieces[name].verts.iter().map(|(p, _, _)| p.x);
        let (lo, hi) = xs.fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(x), h.max(x)));
        hi - lo
    }
}
