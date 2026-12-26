//! Per-pixel lighting for the 3D pass: one dim light from above, a flat ambient light, and up
//! to `MAX_LIGHTS` warm torches. Each vertex normal holds the surface direction in xyz and a
//! glow strength in w. Where the glow is above 0, the glow texture shines in the vertex colour
//! and the vertex colour only lightly tints the surface texture. Cover never glows.

use macroquad::miniquad::{BlendFactor, BlendState, BlendValue, Comparison, Equation};
use macroquad::prelude::*;

use crate::assets;
use crate::baked::{Glb, mipmapped_texture};
use crate::board::Terrain;
use crate::encounter::Encounter;
use crate::hex::Hex;
use crate::view::{HEX_R, world_of};

pub const MAX_LIGHTS: usize = 64;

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
    bool glows = nrm.w > 0.0;
    vec4 tint = glows ? vec4(mix(vec3(1.0), color.rgb, 0.15), color.a) : color;
    vec4 base = tint * texture2D(Texture, uv);
    if (glows) base.rgb = max(base.rgb, vec3(0.10, 0.10, 0.11));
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
    if (glows) {
        rgb += texture2D(Emission, uv).rgb * color.rgb * 1.2 * nrm.w;
    }
    gl_FragColor = vec4(rgb, base.a);
}"#;

/// Which glow texture the next lit draws use. Each one has its own material because macroquad
/// binds a material's textures when the frame is drawn, not at each draw call. `Plain` uses a
/// black texture, for everything that does not glow.
#[derive(Clone, Copy)]
pub enum Emitter {
    Plain = 0,
    Floor = 1,
    Lattice = 2,
    Sentinel = 3,
}

/// In `Emitter` value order, because the materials are looked up by that value.
const EMITTERS: [Emitter; 4] = [
    Emitter::Plain,
    Emitter::Floor,
    Emitter::Lattice,
    Emitter::Sentinel,
];

impl Emitter {
    /// The `.glb` whose glow texture this material uses.
    pub fn model(self) -> Option<&'static [u8]> {
        match self {
            Emitter::Plain => None,
            Emitter::Floor => Some(assets::FLOOR),
            Emitter::Lattice => Some(assets::WALL_LATTICE),
            Emitter::Sentinel => Some(assets::WALL_SENTINEL),
        }
    }
}

pub struct Lighting {
    materials: Vec<Material>,
    /// Kept alive because a material stores only texture ids, and dropping a texture frees it
    /// on the GPU.
    _emissions: Vec<Texture2D>,
}

impl Lighting {
    pub fn load() -> Lighting {
        let mut materials = Vec::new();
        let mut emissions = Vec::new();
        for emitter in EMITTERS {
            let emission = match emitter.model() {
                Some(glb) => mipmapped_texture(Glb::parse(glb).emission()),
                None => Texture2D::from_rgba8(1, 1, &[0, 0, 0, 255]),
            };
            let material = Self::material();
            material.set_texture("Emission", emission.clone());
            materials.push(material);
            emissions.push(emission);
        }
        Lighting {
            materials,
            _emissions: emissions,
        }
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

    /// Switches the 3D pass to the lit material and loads the board's torches into it. With
    /// more than `MAX_LIGHTS` torches it keeps the ones nearest `focus`, so far torches switch on
    /// and off as the camera moves.
    pub fn begin(&self, encounter: &Encounter, focus: Vec3) {
        let mut lights = place_lights(encounter);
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
        self.use_emitter(Emitter::Plain);
    }

    pub fn end(&self) {
        gl_use_default_material();
    }
}

/// Puts a torch over open hexes in board order, skipping any hex closer than `TORCH_SPACING`
/// to a torch already placed, then adds the glow lights of every wall. Each light is
/// (position, with radius in w) and (colour, with brightness in w).
fn place_lights(encounter: &Encounter) -> Vec<(Vec4, Vec4)> {
    const TORCH_SPACING: u32 = 3;
    let mut torches: Vec<Hex> = Vec::new();
    for (h, cell) in encounter.board.cells() {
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
    lights.extend(crate::walls::wall_lights(encounter));
    lights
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
