//! POC: Blackstone wall models standing on blocked hexes, baked once into world-space chunks.

use std::cell::RefCell;
use std::f32::consts::PI;

use macroquad::prelude::*;

use crate::baked::{Chunks, Source, hash, load_albedo, load_glb};
use crate::board::Terrain;
use crate::game::Game;
use crate::hex::Hex;
use crate::lighting::{Emitter, Lighting};
use crate::view::world_of;

/// Emission colour and strength of the lenses and glow tiles, the same cyan as the wall lights.
const GLOW_COLOR: Color = Color::new(0.3, 0.85, 1.0, 1.0);
const GLOW: f32 = 0.6;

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
    source: Source,
    emitter: Emitter,
    chunks: Chunks,
}

pub struct WallModels {
    models: RefCell<Vec<Model>>,
    built_for: RefCell<Vec<Hex>>,
}

impl WallModels {
    pub async fn load() -> WallModels {
        let mut models = Vec::new();
        for (glb, albedo, emitter) in MODELS {
            let source = load_glb(glb).into_values().next().expect("wall mesh");
            let chunks = Chunks::new(load_albedo(albedo).await);
            models.push(Model {
                source,
                emitter,
                chunks,
            });
        }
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
            // Each copy's lip rests on the floor plate at y = 0 and its base covers the tiles.
            for &h in &blocked {
                let (kind, turn) = pick(h);
                let m = &mut models[kind];
                m.chunks.add(&m.source, world_of(h), turn, GLOW_COLOR, GLOW);
            }
            *self.built_for.borrow_mut() = blocked;
        }
        for m in self.models.borrow().iter() {
            lighting.use_emitter(m.emitter);
            m.chunks.draw();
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
