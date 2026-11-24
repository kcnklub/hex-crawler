//! POC: Blackstone wall models standing on blocked hexes, baked once into world-space chunks.

use std::cell::RefCell;
use std::collections::HashMap;
use std::f32::consts::PI;

use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::board::Terrain;
use crate::game::Game;
use crate::hex::Hex;
use crate::lighting::{Emitter, Lighting, build_mipmaps};
use crate::view::world_of;

const CHUNK_VERTS: usize = 19_000;
const CHUNK_INDICES: usize = 39_000;
/// Emission strength, so the lens and glow tiles read as lit.
const GLOW: f32 = 2.0;

const MODELS: [(&str, &str, Emitter); 2] = [
    (
        "assets/walls/blackstone_wall_lattice.glb",
        "assets/walls/blackstone_wall_lattice_albedo.png",
        Emitter::Lattice,
    ),
    (
        "assets/walls/blackstone_wall_sentinel.glb",
        "assets/walls/blackstone_wall_sentinel_albedo.png",
        Emitter::Sentinel,
    ),
];

struct Model {
    verts: Vec<(Vec3, Vec2, Vec3)>,
    indices: Vec<u32>,
    texture: Texture2D,
    emitter: Emitter,
    chunks: Vec<Mesh>,
}

pub struct WallModels {
    models: RefCell<Vec<Model>>,
    built_for: RefCell<Vec<Hex>>,
}

impl WallModels {
    pub async fn load() -> WallModels {
        let mut models = Vec::new();
        for (glb, albedo, emitter) in MODELS {
            let (doc, buffers, _) = gltf::import(glb).expect("load wall glb");
            let prim = doc.meshes().next().unwrap().primitives().next().unwrap();
            let reader = prim.reader(|b| Some(&buffers[b.index()]));
            let pos: Vec<[f32; 3]> = reader.read_positions().unwrap().collect();
            let nrm: Vec<[f32; 3]> = reader.read_normals().unwrap().collect();
            let uv: Vec<[f32; 2]> = reader.read_tex_coords(0).unwrap().into_f32().collect();
            let indices = reader.read_indices().unwrap().into_u32().collect();
            let verts = pos
                .iter()
                .zip(&uv)
                .zip(&nrm)
                .map(|((p, t), n)| (Vec3::from(*p), Vec2::from(*t), Vec3::from(*n)))
                .collect();
            let texture = load_texture(albedo).await.expect("load wall albedo");
            texture.set_filter(FilterMode::Linear);
            build_mipmaps(&texture);
            models.push(Model {
                verts,
                indices,
                texture,
                emitter,
                chunks: Vec::new(),
            });
        }
        // Each chunk is one draw call, so macroquad's batch must hold a whole chunk.
        gl_set_drawcall_buffer_capacity(CHUNK_VERTS + 1_000, CHUNK_INDICES + 1_000);
        WallModels {
            models: RefCell::new(models),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Draws a wall on every blocked hex, rebaking only when the blocked hexes change. Leaves
    /// the plain material selected.
    pub fn draw(&self, game: &Game, lighting: &Lighting) {
        let blocked: Vec<Hex> = game
            .board
            .cells()
            .filter(|(_, c)| c.terrain == Terrain::Blocked)
            .map(|(h, _)| h)
            .collect();
        if *self.built_for.borrow() != blocked {
            let mut models = self.models.borrow_mut();
            for m in models.iter_mut() {
                m.chunks.clear();
            }
            for &h in &blocked {
                let (kind, turn) = pick(h);
                bake(&mut models[kind], world_of(h), turn);
            }
            *self.built_for.borrow_mut() = blocked;
        }
        for m in self.models.borrow().iter() {
            lighting.use_emitter(m.emitter);
            for c in &m.chunks {
                draw_mesh(c);
            }
        }
        lighting.use_emitter(Emitter::Plain);
    }
}

/// Which model stands on blocked hex `h` (0 Lattice, 1 Sentinel) and how it is turned.
fn pick(h: Hex) -> (usize, Quat) {
    let k = hash(h);
    let turn = Quat::from_rotation_y(((k >> 1) % 6) as f32 * PI / 3.0);
    ((k & 1) as usize, turn)
}

/// A cyan light inside each Lattice crystal's core and just in front of each Sentinel's lens,
/// so the floor and nearby pieces pick up their glow. (position.xyz, radius), (rgb, intensity).
pub fn wall_lights(game: &Game) -> Vec<(Vec4, Vec4)> {
    const CRYSTAL_CORE: Vec3 = vec3(0.0, 0.7, 0.0);
    const SENTINEL_EYE: Vec3 = vec3(0.0, 0.95, 0.7);
    game.board
        .cells()
        .filter(|(_, c)| c.terrain == Terrain::Blocked)
        .map(|(h, _)| {
            let (kind, turn) = pick(h);
            let at = world_of(h);
            if kind == 0 {
                ((at + CRYSTAL_CORE).extend(3.2), vec4(0.3, 0.85, 1.0, 3.0))
            } else {
                (
                    (at + turn * SENTINEL_EYE).extend(2.6),
                    vec4(0.3, 0.85, 1.0, 2.0),
                )
            }
        })
        .collect()
}

fn hash(h: Hex) -> u64 {
    let mut z = (h.q as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (h.r as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Appends one copy standing on the tile at `at` (its lip rests on the tile rim at y = 0 and
/// its base swallows the inlay), turned by `turn`.
fn bake(m: &mut Model, at: Vec3, turn: Quat) {
    let mut remap: HashMap<u32, u16> = HashMap::new();
    for tri in m.indices.as_chunks::<3>().0 {
        let full = m.chunks.last().is_none_or(|c| {
            c.vertices.len() + 3 > CHUNK_VERTS || c.indices.len() + 3 > CHUNK_INDICES
        });
        if full {
            m.chunks.push(Mesh {
                vertices: Vec::new(),
                indices: Vec::new(),
                texture: Some(m.texture.clone()),
            });
            remap.clear();
        }
        let c = m.chunks.last_mut().unwrap();
        for &i in tri {
            let j = *remap.entry(i).or_insert_with(|| {
                let (p, uv, n) = m.verts[i as usize];
                c.vertices.push(Vertex {
                    position: at + turn * p,
                    uv,
                    color: [255; 4],
                    normal: (turn * n).extend(GLOW),
                });
                (c.vertices.len() - 1) as u16
            });
            c.indices.push(j);
        }
    }
}
