//! POC: the textured Blackstone floor model on every hex. The seams between its raised tiles
//! glow in the colour of the map piece the hex belongs to.

use std::cell::RefCell;
use std::f32::consts::PI;

use macroquad::prelude::*;

use crate::baked::{Chunks, Source, hash, load_albedo, load_glb};
use crate::game::Game;
use crate::hex::Hex;
use crate::lighting::{Emitter, Lighting};
use crate::view::world_of;

/// Highest point of the floor model's raised tiles above y = 0, where its recessed plate sits.
pub const FLOOR_TOP: f32 = 0.017;

/// Seam glow per map piece: blue, violet, cyan and amber.
const PIECE_GLOWS: [Color; 4] = [
    Color::new(0.40, 0.52, 1.00, 1.0),
    Color::new(0.70, 0.40, 1.00, 1.0),
    Color::new(0.40, 0.91, 1.00, 1.0),
    Color::new(1.00, 0.85, 0.40, 1.0),
];
/// Emission strength of the seams.
const GLOW: f32 = 0.6;

pub struct FloorModels {
    tiles: [Source; 2],
    chunks: RefCell<Chunks>,
    built_for: RefCell<Vec<(Hex, u8)>>,
}

impl FloorModels {
    pub async fn load() -> FloorModels {
        let mut meshes = load_glb("assets/floor/blackstone_floor.glb");
        let mut take = |name| meshes.remove(name).expect("floor mesh");
        let tiles = [take("Floor_Tri"), take("Floor_Rhombus")];
        let albedo = load_albedo("assets/floor/blackstone_floor_albedo.png").await;
        FloorModels {
            tiles,
            chunks: RefCell::new(Chunks::new(albedo)),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Draws a floor tile on every hex, rebaking only when the board changes. Leaves the plain
    /// material selected.
    pub fn draw(&self, game: &Game, lighting: &Lighting) {
        let cells: Vec<(Hex, u8)> = game.board.cells().map(|(h, c)| (h, c.piece)).collect();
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
