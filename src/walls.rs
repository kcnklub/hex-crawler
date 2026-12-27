//! A Blackstone wall model on every blocked hex, and the cyan light each one gives off.

use std::f32::consts::PI;

use macroquad::math::{Quat, Vec3, Vec4, vec3, vec4};

use crate::baked::{Chunks, Glb, Paint, Source, hash};
use crate::board::{Board, Terrain};
use crate::hex::Hex;
use crate::view::world_of;

/// Colour and strength of the glowing parts of each wall, the same cyan as the wall lights.
const GLOW_COLOR: Vec3 = vec3(0.3, 0.85, 1.0);
const GLOW: f32 = 0.6;

pub struct WallModels {
    /// Lattice, then Sentinel, in the order `pick` numbers them.
    models: [(Source, Chunks); 2],
}

impl WallModels {
    /// `lattice` and `sentinel` hold the bytes of the two wall files in `assets`.
    pub async fn load(lattice: &[u8], sentinel: &[u8]) -> WallModels {
        WallModels {
            models: [load_wall(lattice).await, load_wall(sentinel).await],
        }
    }

    /// Stands a wall on every blocked hex of `board`.
    pub fn build(&mut self, board: &Board, lights: &[(Vec4, Vec4)]) {
        for (h, cell) in board.cells() {
            if cell.terrain == Terrain::Blocked {
                let (kind, turn) = pick(h);
                let (source, chunks) = &mut self.models[kind];
                let paint = Paint::glowing(GLOW_COLOR, GLOW);
                chunks.add(source, world_of(h), turn, paint, lights);
            }
        }
        for (_, chunks) in &mut self.models {
            chunks.upload();
        }
    }

    pub fn chunks(&self) -> impl Iterator<Item = &Chunks> {
        self.models.iter().map(|(_, chunks)| chunks)
    }
}

async fn load_wall(glb: &[u8]) -> (Source, Chunks) {
    let glb = Glb::parse(glb);
    let source = glb.meshes().into_values().next().expect("wall mesh");
    (source, Chunks::textured(&glb).await)
}

/// Which model stands on blocked hex `h` (0 Lattice, 1 Sentinel) and how it is turned.
fn pick(h: Hex) -> (usize, Quat) {
    let k = hash(h);
    let turn = Quat::from_rotation_y(((k >> 1) % 6) as f32 * PI / 3.0);
    ((k & 1) as usize, turn)
}

/// A cyan light inside each Lattice crystal's core and just in front of each Sentinel's lens,
/// so the floor and nearby pieces pick up their glow. Each light is (position, with radius in
/// w) and (colour, with brightness in w).
pub fn wall_lights(board: &Board) -> Vec<(Vec4, Vec4)> {
    const CRYSTAL_CORE: Vec3 = vec3(0.0, 0.7, 0.0);
    const SENTINEL_EYE: Vec3 = vec3(0.0, 0.95, 0.7);
    board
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
