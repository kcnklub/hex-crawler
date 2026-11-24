//! POC: per-pixel world-space lighting for the 3D pass. One dim overhead light, ambient, and up
//! to `MAX_LIGHTS` warm point lights. Vertex `normal.xyz` is the world normal; `normal.w` = 1
//! turns on the cover emission map.

use std::f32::consts::TAU;

use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, Comparison, Equation};
use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::board::Terrain;
use crate::game::Game;
use crate::hex::Hex;
use crate::view::{HEX_R, wall_span, world_of};

pub const MAX_LIGHTS: usize = 64;
const EMISSION: &str = "assets/cover/blackstone_cover_emission.png";

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;

varying lowp vec4 color;
varying highp vec2 uv;
varying highp vec3 world;
varying highp vec4 nrm;

uniform mat4 Model;
uniform mat4 Projection;

void main() {
    vec4 w = Model * vec4(position, 1.0);
    gl_Position = Projection * w;
    world = w.xyz;
    nrm = normal;
    color = color0 / 255.0;
    uv = texcoord;
}"#;

const FRAGMENT: &str = r#"#version 100
precision highp float;
varying lowp vec4 color;
varying highp vec2 uv;
varying highp vec3 world;
varying highp vec4 nrm;

uniform sampler2D Texture;
uniform sampler2D Emission;
uniform vec4 LightPos[64];
uniform vec4 LightColor[64];
uniform float LightCount;
uniform vec3 SunDir;
uniform vec3 SunColor;
uniform vec3 Ambient;

void main() {
    vec4 base = color * texture2D(Texture, uv);
    if (nrm.w > 0.5) base.rgb = max(base.rgb, vec3(0.10, 0.10, 0.11));
    vec3 n = normalize(nrm.xyz);
    vec3 lit = Ambient + SunColor * max(dot(n, SunDir), 0.0);
    for (int i = 0; i < 64; i++) {
        if (float(i) >= LightCount) break;
        vec3 d = LightPos[i].xyz - world;
        float dist = length(d);
        float r = LightPos[i].w;
        float fall = 1.0 / (1.0 + 2.5 * (dist * dist) / (r * r));
        fall *= clamp(1.0 - dist / r, 0.0, 1.0);
        float wrap = max(dot(n, d / dist) * 0.8 + 0.2, 0.0);
        lit += LightColor[i].rgb * LightColor[i].w * fall * wrap;
    }
    vec3 rgb = base.rgb * lit;
    if (nrm.w > 0.5) {
        rgb += texture2D(Emission, uv).rgb * 1.2 * nrm.w;
    }
    gl_FragColor = vec4(rgb, base.a);
}"#;

/// Which emission map the next lit draws use. Each has its own material, since macroquad binds
/// a material's textures when the frame is drawn, not per draw call.
#[derive(Clone, Copy)]
pub enum Emitter {
    Cover = 0,
    Lattice = 1,
    Sentinel = 2,
}

const EMISSIONS: [&str; 3] = [
    EMISSION,
    "assets/walls/blackstone_wall_lattice_emission.png",
    "assets/walls/blackstone_wall_sentinel_emission.png",
];

pub struct Lighting {
    materials: Vec<Material>,
}

impl Lighting {
    pub async fn load() -> Lighting {
        let mut materials = Vec::new();
        for path in EMISSIONS {
            let emission = load_texture(path).await.expect("load emission map");
            emission.set_filter(FilterMode::Linear);
            build_mipmaps(&emission);
            let material = Self::material();
            material.set_texture("Emission", emission);
            materials.push(material);
        }
        Lighting { materials }
    }

    fn material() -> Material {
        load_material(
            ShaderSource::Glsl {
                vertex: VERTEX,
                fragment: FRAGMENT,
            },
            MaterialParams {
                pipeline_params: PipelineParams {
                    depth_write: true,
                    depth_test: Comparison::LessOrEqual,
                    color_blend: Some(BlendState::new(
                        Equation::Add,
                        BlendFactor::Value(BlendValue::SourceAlpha),
                        BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                    )),
                    ..Default::default()
                },
                uniforms: vec![
                    UniformDesc::new("LightPos", UniformType::Float4).array(MAX_LIGHTS),
                    UniformDesc::new("LightColor", UniformType::Float4).array(MAX_LIGHTS),
                    UniformDesc::new("LightCount", UniformType::Float1),
                    UniformDesc::new("SunDir", UniformType::Float3),
                    UniformDesc::new("SunColor", UniformType::Float3),
                    UniformDesc::new("Ambient", UniformType::Float3),
                ],
                textures: vec!["Emission".to_string()],
            },
        )
        .expect("lit material")
    }

    pub fn use_emitter(&self, e: Emitter) {
        gl_use_material(&self.materials[e as usize]);
    }

    /// Switches the 3D pass to the lit material with every light on the board. Only past
    /// `MAX_LIGHTS` does it keep the ones nearest `focus`, and then lights pop as the camera moves.
    pub fn begin(&self, game: &Game, focus: Vec3) {
        let mut lights = place_lights(game);
        lights.sort_by(|a, b| {
            let da = a.0.truncate().distance(focus);
            let db = b.0.truncate().distance(focus);
            da.total_cmp(&db)
        });
        lights.truncate(MAX_LIGHTS);
        let mut pos = [Vec4::ZERO; MAX_LIGHTS];
        let mut col = [Vec4::ZERO; MAX_LIGHTS];
        for (i, (p, c)) in lights.iter().enumerate() {
            pos[i] = *p;
            col[i] = *c;
        }
        for m in &self.materials {
            m.set_uniform_array("LightPos", &pos[..]);
            m.set_uniform_array("LightColor", &col[..]);
            m.set_uniform("LightCount", lights.len() as f32);
            m.set_uniform("SunDir", vec3(0.25, 1.0, 0.15).normalize());
            m.set_uniform("SunColor", vec3(0.26, 0.29, 0.38));
            m.set_uniform("Ambient", vec3(0.14, 0.14, 0.18));
        }
        self.use_emitter(Emitter::Cover);
    }

    pub fn end(&self) {
        gl_use_default_material();
    }
}

/// Torches over open hexes, greedily spaced at least `TORCH_SPACING` hexes apart, plus a cyan
/// rune glow at every fourth cover edge. (position.xyz, radius), (rgb, intensity).
fn place_lights(game: &Game) -> Vec<(Vec4, Vec4)> {
    const TORCH_SPACING: u32 = 3;
    let mut torches: Vec<Hex> = Vec::new();
    for (h, cell) in game.board.cells() {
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
    for (i, e) in game.board.cover_edges().enumerate() {
        if i % 4 == 0 {
            let (a, b) = wall_span(e);
            let p = (a + b) / 2.0 + vec3(0.0, 0.5, 0.0);
            lights.push((p.extend(1.6 * HEX_R), vec4(0.35, 0.85, 1.0, 0.9)));
        }
    }
    lights.extend(crate::walls::wall_lights(game));
    lights
}

/// A lit hexagonal prism standing on `base`, corners as `draw_cylinder_ex` with 6 sides.
pub fn hex_prism(base: Vec3, r: f32, height: f32, side: Color, top: Color) {
    let at = |k: usize, y: f32| {
        let a = k as f32 * TAU / 6.0;
        base + vec3(a.sin() * r, y, a.cos() * r)
    };
    let v = |p: Vec3, n: Vec3, c: Color| Vertex {
        position: p,
        uv: Vec2::ZERO,
        color: c.into(),
        normal: n.extend(0.0),
    };
    let mut vertices = Vec::new();
    let mut indices: Vec<u16> = Vec::new();
    for k in 0..6 {
        let mid = (k as f32 + 0.5) * TAU / 6.0;
        let n = vec3(mid.sin(), 0.0, mid.cos());
        let i = vertices.len() as u16;
        vertices.extend([
            v(at(k, 0.0), n, side),
            v(at(k + 1, 0.0), n, side),
            v(at(k + 1, height), n, side),
            v(at(k, height), n, side),
        ]);
        indices.extend([i, i + 1, i + 2, i, i + 2, i + 3]);
    }
    let c = vertices.len() as u16;
    vertices.push(v(base + vec3(0.0, height, 0.0), Vec3::Y, top));
    for k in 0..6 {
        vertices.push(v(at(k, height), Vec3::Y, top));
    }
    for k in 0..6u16 {
        indices.extend([c, c + 1 + k, c + 1 + (k + 1) % 6]);
    }
    draw_mesh(&Mesh {
        vertices,
        indices,
        texture: None,
    });
}

/// Builds smaller copies of the texture so distant surfaces sample a blend instead of
/// flickering between single texels.
pub fn build_mipmaps(texture: &Texture2D) {
    use macroquad::miniquad::{FilterMode as MqFilter, MipmapFilterMode};
    let ctx = unsafe { get_internal_gl() }.quad_context;
    let id = texture.raw_miniquad_id();
    ctx.texture_generate_mipmaps(id);
    ctx.texture_set_min_filter(id, MqFilter::Linear, MipmapFilterMode::Linear);
}
