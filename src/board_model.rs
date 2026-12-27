//! Everything solid on the board, floor, walls and cover, as one lit model kept on the GPU. It
//! is built again only when the board changes.

use macroquad::Error;
use macroquad::math::{Mat4, Quat, Vec3, Vec4, vec3};

use crate::assets::{self, AssetFile};
use crate::baked::{Chunks, LitPipeline, Paint, Source};
use crate::board::Board;
use crate::floor::FloorTiles;
use crate::lighting::place_lights;
use crate::loading::all;
use crate::view::{HEX_R, wall_span};
use crate::walls::WallModels;

const COVER_SIDE: Vec3 = vec3(0.47, 0.42, 0.35);
const COVER_TOP: Vec3 = vec3(0.70, 0.64, 0.53);
const COVER_HEIGHT: f32 = 0.16;
const COVER_THICK: f32 = 0.10 * HEX_R;

pub struct BoardModel {
    pipeline: LitPipeline,
    floor: FloorTiles,
    walls: WallModels,
    cover: Chunks,
    built_for: Option<Board>,
}

impl BoardModel {
    /// Fails only in the browser, when a model does not download.
    pub async fn load() -> Result<BoardModel, Error> {
        let models = [assets::FLOOR, assets::WALL_LATTICE, assets::WALL_SENTINEL];
        let models: Result<Vec<_>, _> =
            all(models.map(AssetFile::load)).await.into_iter().collect();
        let [floor, lattice, sentinel] = &models?[..] else {
            unreachable!("one result per model")
        };
        Ok(BoardModel {
            pipeline: LitPipeline::load(),
            floor: FloorTiles::load(floor).await,
            walls: WallModels::load(lattice, sentinel).await,
            cover: Chunks::plain(),
            built_for: None,
        })
    }

    pub fn draw(&mut self, board: &Board, projection: Mat4) {
        if self.built_for.as_ref() != Some(board) {
            let lights = place_lights(board);
            self.floor.build(board, &lights);
            self.walls.build(board, &lights);
            for e in board.cover_edges() {
                let (from, to) = wall_span(e);
                add_cover(&mut self.cover, from, to, &lights);
            }
            self.cover.upload();
            self.built_for = Some(board.clone());
        }
        let chunks = [&self.floor.chunks, &self.cover];
        self.pipeline
            .draw(projection, chunks.into_iter().chain(self.walls.chunks()));
    }
}

/// A low box along a cover edge, each face with its own flat normal.
fn add_cover(chunks: &mut Chunks, from: Vec3, to: Vec3, lights: &[(Vec4, Vec4)]) {
    let along = (to - from).normalize();
    let across = vec3(-along.z, 0.0, along.x) * (COVER_THICK / 2.0);
    let corner_overlap = along * COVER_THICK / 2.0;
    let (start, end) = (from - corner_overlap, to + corner_overlap);
    let footprint = [start - across, start + across, end + across, end - across];
    let middle = (start + end) / 2.0;
    let up = vec3(0.0, COVER_HEIGHT, 0.0);
    let mut add = |corners: [Vec3; 4], normal: Vec3, tint: Vec3| {
        let face = Source::face(corners, normal);
        let glow = Vec3::ZERO;
        chunks.add(
            &face,
            Vec3::ZERO,
            Quat::IDENTITY,
            Paint { tint, glow },
            lights,
        );
    };
    for i in 0..4 {
        let (a, b) = (footprint[i], footprint[(i + 1) % 4]);
        let outward = ((a + b) / 2.0 - middle).normalize();
        add([a, b, b + up, a + up], outward, COVER_SIDE);
    }
    add(footprint.map(|p| p + up), Vec3::Y, COVER_TOP);
}
