//! Merges many placed copies of glTF meshes into a few large meshes, so a board full of
//! floor tiles draws in a few calls.

use std::collections::HashMap;

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::hex::Hex;

const CHUNK_VERTS: usize = 19_000;
const CHUNK_INDICES: usize = 39_000;

/// Vertices (position, uv, normal) and triangles of one glTF mesh.
pub struct Source {
    verts: Vec<(Vec3, Vec2, Vec3)>,
    indices: Vec<u32>,
}

/// Every mesh in the `.glb` at `path`, by mesh name.
pub fn load_glb(path: &str) -> HashMap<String, Source> {
    let (doc, buffers, _) = gltf::import(path).expect("load glb");
    doc.meshes()
        .map(|mesh| {
            let prim = mesh.primitives().next().unwrap();
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let pos = reader.read_positions().unwrap();
            let nrm = reader.read_normals().unwrap();
            let uv = reader.read_tex_coords(0).unwrap().into_f32();
            let verts = pos
                .zip(uv)
                .zip(nrm)
                .map(|((p, t), n)| (Vec3::from(p), Vec2::from(t), Vec3::from(n)))
                .collect();
            let indices = reader.read_indices().unwrap().into_u32().collect();
            let name = mesh.name().unwrap_or_default().to_string();
            (name, Source { verts, indices })
        })
        .collect()
}

/// Loads a colour texture and builds its mipmaps.
pub async fn load_albedo(path: &str) -> Texture2D {
    let texture = load_texture(path).await.expect("load albedo");
    texture.set_filter(FilterMode::Linear);
    crate::lighting::build_mipmaps(&texture);
    texture
}

/// Mesh copies that share one texture, merged into chunks small enough for one macroquad draw
/// call each.
pub struct Chunks {
    texture: Texture2D,
    meshes: Vec<Mesh>,
}

impl Chunks {
    pub fn new(texture: Texture2D) -> Chunks {
        // macroquad's draw buffer must hold a whole chunk to draw it in one call.
        gl_set_drawcall_buffer_capacity(CHUNK_VERTS + 1_000, CHUNK_INDICES + 1_000);
        Chunks {
            texture,
            meshes: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.meshes.clear();
    }

    /// Adds one copy of `src`, rotated by `turn` and moved to `at`. The lit material reads
    /// `color` as the glow colour and `glow` as the glow strength.
    pub fn add(&mut self, src: &Source, at: Vec3, turn: Quat, color: Color, glow: f32) {
        let color: [u8; 4] = color.into();
        let mut remap: HashMap<u32, u16> = HashMap::new();
        for tri in src.indices.as_chunks::<3>().0 {
            let full = self.meshes.last().is_none_or(|c| {
                c.vertices.len() + 3 > CHUNK_VERTS || c.indices.len() + 3 > CHUNK_INDICES
            });
            if full {
                self.meshes.push(Mesh {
                    vertices: Vec::new(),
                    indices: Vec::new(),
                    texture: Some(self.texture.clone()),
                });
                remap.clear();
            }
            let c = self.meshes.last_mut().unwrap();
            for &i in tri {
                let j = *remap.entry(i).or_insert_with(|| {
                    let (p, uv, n) = src.verts[i as usize];
                    c.vertices.push(Vertex {
                        position: at + turn * p,
                        uv,
                        color,
                        normal: (turn * n).extend(glow),
                    });
                    (c.vertices.len() - 1) as u16
                });
                c.indices.push(j);
            }
        }
    }

    pub fn draw(&self) {
        for m in &self.meshes {
            draw_mesh(m);
        }
    }
}

/// A fixed pseudo-random number per hex, so each hex picks the same model and turn every run.
pub fn hash(h: Hex) -> u64 {
    let mut z = (h.q as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (h.r as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
