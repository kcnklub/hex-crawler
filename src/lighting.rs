//! The light on the board: one dim light from above, a flat ambient light, warm torches and the
//! glow of the walls. None of it moves and none of it depends on the camera, so `light_on` works
//! it out once per vertex when a board is built, and the GPU only blends the result.

use macroquad::math::{Vec3, Vec4, vec3, vec4};

use crate::board::{Board, Terrain};
use crate::hex::Hex;
use crate::view::{HEX_R, world_of};

const SUN_DIR: Vec3 = vec3(0.25, 1.0, 0.15);
const SUN_COLOR: Vec3 = vec3(0.26, 0.29, 0.38);
const AMBIENT: Vec3 = vec3(0.14, 0.14, 0.18);

/// Puts a torch over open hexes in board order, skipping any hex closer than `TORCH_SPACING`
/// to a torch already placed, then adds the glow lights of every wall. Each light is
/// (position, with radius in w) and (colour, with brightness in w).
pub fn place_lights(board: &Board) -> Vec<(Vec4, Vec4)> {
    const TORCH_SPACING: u32 = 3;
    let mut torches: Vec<Hex> = Vec::new();
    for (h, cell) in board.cells() {
        if cell.terrain == Terrain::Open && torches.iter().all(|t| t.distance(h) >= TORCH_SPACING) {
            torches.push(h);
        }
    }
    let mut lights: Vec<(Vec4, Vec4)> = torches
        .iter()
        .map(|&h| {
            let p = world_of(h) + vec3(0.0, 1.3, 0.0);
            (p.extend(3.5 * HEX_R * 1.2), vec4(1.0, 0.62, 0.30, 2.6))
        })
        .collect();
    lights.extend(crate::walls::wall_lights(board));
    lights
}

/// The light reaching a surface at `at` that faces along `normal`.
pub fn light_on(at: Vec3, normal: Vec3, lights: &[(Vec4, Vec4)]) -> Vec3 {
    let n = normal.normalize();
    let mut lit = AMBIENT + SUN_COLOR * n.dot(SUN_DIR.normalize()).max(0.0);
    for (pos, color) in lights {
        let to_light = pos.truncate() - at;
        let (dist, radius) = (to_light.length(), pos.w);
        if dist >= radius {
            continue;
        }
        let fall = (1.0 - dist / radius) / (1.0 + 2.5 * (dist * dist) / (radius * radius));
        let wrap = (n.dot(to_light / dist) * 0.8 + 0.2).max(0.0);
        lit += color.truncate() * color.w * fall * wrap;
    }
    lit
}

#[cfg(test)]
mod tests {
    use super::*;

    const LAMP: (Vec4, Vec4) = (vec4(0.0, 1.0, 0.0, 4.0), vec4(1.0, 0.5, 0.0, 2.0));

    #[test]
    fn a_light_fades_with_distance_and_stops_at_its_radius() {
        let floor_at = |x| light_on(vec3(x, 0.0, 0.0), Vec3::Y, &[LAMP]).x;
        assert!(floor_at(0.0) > floor_at(1.0));
        assert!(floor_at(1.0) > floor_at(3.0));
        assert_eq!(
            light_on(vec3(5.0, 0.0, 0.0), Vec3::Y, &[LAMP]),
            light_on(vec3(5.0, 0.0, 0.0), Vec3::Y, &[]),
        );
    }

    #[test]
    fn a_surface_facing_a_light_is_brighter_than_one_facing_away() {
        let at = vec3(0.5, 0.0, 0.0);
        let [towards, away] = [Vec3::Y, -Vec3::Y].map(|n| light_on(at, n, &[LAMP]).x);
        assert!(towards > away);
    }
}
