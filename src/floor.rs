//! The textured Blackstone floor model on every hex. The seams between its raised tiles
//! glow in the colour of the map piece the hex belongs to.

use std::f32::consts::PI;

use macroquad::math::{Quat, Vec3, Vec4, vec3};

use crate::baked::{Chunks, Glb, Paint, Source, hash};
use crate::board::Board;
use crate::view::world_of;

/// Height of the top of the floor model's raised tiles. The plate between them sits at y = 0.
pub const FLOOR_TOP: f32 = 0.036;

/// Seam glow per map piece: blue, violet, cyan and amber.
const PIECE_GLOWS: [Vec3; 4] = [
    vec3(0.40, 0.52, 1.00),
    vec3(0.70, 0.40, 1.00),
    vec3(0.40, 0.91, 1.00),
    vec3(1.00, 0.85, 0.40),
];
/// How brightly the seams glow.
const GLOW: f32 = 0.6;

pub struct FloorTiles {
    tiles: [Source; 2],
    pub chunks: Chunks,
}

impl FloorTiles {
    /// `glb` holds the bytes of `assets::FLOOR`.
    pub async fn load(glb: &[u8]) -> FloorTiles {
        let glb = Glb::parse(glb);
        let mut meshes = glb.meshes();
        let mut take = |name| meshes.remove(name).expect("floor mesh");
        FloorTiles {
            tiles: [take("Floor_Tri"), take("Floor_Rhombus")],
            chunks: Chunks::textured(&glb).await,
        }
    }

    /// Lays a floor tile on every hex of `board`.
    pub fn build(&mut self, board: &Board, lights: &[(Vec4, Vec4)]) {
        for (h, cell) in board.cells() {
            let k = hash(h) >> 8;
            let turn = Quat::from_rotation_y(((k >> 1) % 6) as f32 * PI / 3.0);
            let color = PIECE_GLOWS[cell.piece as usize % PIECE_GLOWS.len()];
            let paint = Paint::glowing(color, GLOW);
            let tile = &self.tiles[(k & 1) as usize];
            self.chunks.add(tile, world_of(h), turn, paint, lights);
        }
        self.chunks.upload();
    }
}
