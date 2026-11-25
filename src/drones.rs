//! POC: the drone model standing where each drone is, baked into world-space chunks.

use std::cell::RefCell;

use macroquad::prelude::*;

use crate::baked::{Chunks, Source, load_albedo, load_glb};
use crate::lighting::{Emitter, Lighting};

/// White, so the red baked into the emission map shows as it is.
const EYE_COLOR: Color = WHITE;
const GLOW: f32 = 1.0;

pub struct DroneModels {
    source: Source,
    chunks: RefCell<Chunks>,
    built_for: RefCell<Vec<Vec3>>,
}

impl DroneModels {
    pub async fn load() -> DroneModels {
        let source = load_glb("assets/enemies/drone.glb")
            .remove("Drone")
            .expect("drone mesh");
        let albedo = load_albedo("assets/enemies/drone_albedo.png").await;
        DroneModels {
            source,
            chunks: RefCell::new(Chunks::new(albedo)),
            built_for: RefCell::new(Vec::new()),
        }
    }

    /// Draws a drone standing on each of `bases`, rebaking only when a drone moves, appears or
    /// dies. Every drone faces +Z, toward the camera's starting angle. Leaves the plain material
    /// selected.
    pub fn draw(&self, bases: Vec<Vec3>, lighting: &Lighting) {
        if *self.built_for.borrow() != bases {
            let mut chunks = self.chunks.borrow_mut();
            chunks.clear();
            for &at in &bases {
                chunks.add(&self.source, at, Quat::IDENTITY, EYE_COLOR, GLOW);
            }
            *self.built_for.borrow_mut() = bases;
        }
        lighting.use_emitter(Emitter::Drone);
        self.chunks.borrow().draw();
        lighting.use_emitter(Emitter::Plain);
    }
}
