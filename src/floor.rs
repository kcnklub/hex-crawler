//! The textured Blackstone floor model on every hex. The seams between its raised tiles
//! glow in the colour of the map piece the hex belongs to.

use std::cell::RefCell;
use std::f32::consts::PI;

use macroquad::prelude::*;

use crate::assets;
use crate::baked::{Chunks, Glb, Source, hash, mipmapped_texture};
use crate::encounter::Encounter;
use crate::hex::Hex;
use crate::lighting::{Emitter, Lighting};
use crate::view::world_of;

/// Height of the top of the floor model's raised tiles. The plate between them sits at y = 0.
pub const FLOOR_TOP: f32 = 0.036;

/// Seam glow per map piece: blue, violet, cyan and amber.
const PIECE_GLOWS: [Color; 4] = [
    Color::new(0.40, 0.52, 1.00, 1.0),
    Color::new(0.70, 0.40, 1.00, 1.0),
    Color::new(0.40, 0.91, 1.00, 1.0),
    Color::new(1.00, 0.85, 0.40, 1.0),
];
/// How brightly the seams glow.
const GLOW: f32 = 0.6;

pub struct FloorModels {
    tiles: [Source; 2],
    chunks: RefCell<Chunks>,
    built_for: RefCell<Vec<(Hex, u8)>>,
}

impl FloorModels {
    pub fn load() -> FloorModels {
        let glb = Glb::parse(assets::FLOOR);
        let mut meshes = glb.meshes();
        let mut take = |name| meshes.remove(name).expect("floor mesh");
        let tiles = [take("Floor_Tri"), take("Floor_Rhombus")];
        FloorModels {
            tiles,
            chunks: RefCell::new(Chunks::new(mipmapped_texture(glb.albedo()))),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Draws a floor tile on every hex, rebuilding the tiles only when the board changes.
    /// Leaves the non-glowing lit material selected.
    pub fn draw(&self, encounter: &Encounter, lighting: &Lighting) {
        let cells: Vec<(Hex, u8)> = encounter.board.cells().map(|(h, c)| (h, c.piece)).collect();
        if *self.built_for.borrow() != cells {
            let mut chunks = self.chunks.borrow_mut();
            chunks.clear();
            for &(h, piece) in &cells {
                let k = hash(h) >> 8;
                let turn = Quat::from_rotation_y(((k >> 1) % 6) as f32 * PI / 3.0);
                let glow = PIECE_GLOWS[piece as usize % PIECE_GLOWS.len()];
                chunks.add(&self.tiles[(k & 1) as usize], world_of(h), turn, glow, GLOW);
            }
            *self.built_for.borrow_mut() = cells;
        }
        lighting.use_emitter(Emitter::Floor);
        self.chunks.borrow().draw();
        lighting.use_emitter(Emitter::Plain);
    }
}
