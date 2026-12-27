//! Merges many placed copies of glTF meshes, already lit, into a few large meshes that stay on
//! the GPU, so a board full of floor tiles draws in a few calls and is sent only once.

use std::borrow::Cow;
use std::collections::HashMap;

use macroquad::miniquad::{
    Bindings, BufferId, BufferLayout, BufferSource, BufferType, BufferUsage, Comparison,
    FilterMode as MqFilter, MipmapFilterMode, PassAction, Pipeline, PipelineParams, ShaderMeta,
    ShaderSource, UniformBlockLayout, UniformDesc, UniformType, UniformsSource, VertexAttribute,
    VertexFormat,
};
use macroquad::prelude::{
    FilterMode, ImageFormat, Mat4, Quat, Texture2D, Vec2, Vec3, Vec4, get_internal_gl, next_frame,
};

use crate::hex::Hex;
use crate::lighting::light_on;

/// The most vertices a mesh can hold and still number them in 16 bits.
const CHUNK_VERTS: usize = 65_535;

/// Light is worked out at vertices and blended between them, so no edge may be longer than
/// this or the pools of light on the flat plates would smear.
const MAX_EDGE: f32 = 0.6;

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 tint;
attribute vec4 glow;
attribute vec3 light;

varying highp vec2 uv;
varying lowp vec3 surface;
varying lowp vec3 shine;
varying mediump vec3 lit;

uniform mat4 Projection;

void main() {
    gl_Position = Projection * vec4(position, 1.0);
    uv = texcoord;
    surface = tint.rgb / 255.0;
    shine = glow.rgb / 255.0;
    lit = light;
}"#;

const FRAGMENT: &str = r#"#version 100
precision mediump float;
varying highp vec2 uv;
varying lowp vec3 surface;
varying lowp vec3 shine;
varying mediump vec3 lit;

uniform sampler2D Albedo;
uniform sampler2D Emission;

void main() {
    vec3 base = max(surface * texture2D(Albedo, uv).rgb, vec3(0.10, 0.10, 0.11));
    gl_FragColor = vec4(base * lit + texture2D(Emission, uv).rgb * shine, 1.0);
}"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct LitVertex {
    position: Vec3,
    uv: Vec2,
    tint: [u8; 4],
    glow: [u8; 4],
    light: Vec3,
}

/// Vertices (position, uv, normal) and triangles of one mesh.
pub struct Source {
    verts: Vec<(Vec3, Vec2, Vec3)>,
    indices: Vec<u32>,
}

impl Source {
    /// One flat, untextured four-sided face, corners in order around it.
    pub fn face(corners: [Vec3; 4], normal: Vec3) -> Source {
        let mut face = Source {
            verts: corners.map(|p| (p, Vec2::ZERO, normal)).to_vec(),
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        face.split_long_edges(MAX_EDGE);
        face
    }

    /// Halves every edge longer than `max_edge` until none is. Triangles that share an edge
    /// halve it at the same point, so no gaps open between them.
    fn split_long_edges(&mut self, max_edge: f32) {
        let mut middles: HashMap<(u32, u32), u32> = HashMap::new();
        let mut todo: Vec<[u32; 3]> = self.indices.as_chunks::<3>().0.to_vec();
        self.indices.clear();
        while let Some([a, b, c]) = todo.pop() {
            let length = |i: u32, j: u32| {
                let [p, q] = [i, j].map(|k| self.verts[k as usize].0);
                p.distance(q)
            };
            let (longest, from, to, opposite) = [(a, b, c), (b, c, a), (c, a, b)]
                .map(|(i, j, k)| (length(i, j), i, j, k))
                .into_iter()
                .max_by(|x, y| x.0.total_cmp(&y.0))
                .unwrap();
            if longest <= max_edge {
                self.indices.extend([a, b, c]);
                continue;
            }
            let middle = *middles
                .entry((from.min(to), from.max(to)))
                .or_insert_with(|| {
                    let [(p, uv, n), (q, uw, m)] = [from, to].map(|k| self.verts[k as usize]);
                    self.verts
                        .push(((p + q) / 2.0, (uv + uw) / 2.0, (n + m).normalize_or(n)));
                    (self.verts.len() - 1) as u32
                });
            todo.push([from, middle, opposite]);
            todo.push([middle, to, opposite]);
        }
    }
}

/// One `.glb` file: its meshes, and the PNG bytes of its one material's colour and glow
/// textures.
pub struct Glb<'a> {
    doc: gltf::Document,
    bin: &'a [u8],
}

impl<'a> Glb<'a> {
    /// Panics on a malformed file. A test parses every `.glb` the game uses.
    pub fn parse(bytes: &'a [u8]) -> Glb<'a> {
        let glb = gltf::Glb::from_slice(bytes).expect("glb container");
        let root = gltf::json::Root::from_slice(&glb.json).expect("glb json");
        let doc = gltf::Document::from_json(root).expect("glb document");
        let Some(Cow::Borrowed(bin)) = glb.bin else {
            panic!("glb has no binary chunk")
        };
        Glb { doc, bin }
    }

    /// Every mesh, by mesh name.
    pub fn meshes(&self) -> HashMap<String, Source> {
        self.doc
            .meshes()
            .map(|mesh| {
                let prim = mesh.primitives().next().unwrap();
                let reader = prim.reader(|_| Some(self.bin));
                let pos = reader.read_positions().unwrap();
                let nrm = reader.read_normals().unwrap();
                let uv = reader.read_tex_coords(0).unwrap().into_f32();
                let verts = pos
                    .zip(uv)
                    .zip(nrm)
                    .map(|((p, t), n)| (Vec3::from(p), Vec2::from(t), Vec3::from(n)))
                    .collect();
                let indices = reader.read_indices().unwrap().into_u32().collect();
                let name = mesh.name().unwrap_or_default().to_string();
                let mut source = Source { verts, indices };
                source.split_long_edges(MAX_EDGE);
                (name, source)
            })
            .collect()
    }

    pub fn albedo(&self) -> &'a [u8] {
        let material = self.material();
        let info = material.pbr_metallic_roughness().base_color_texture();
        self.png(info.expect("albedo texture").texture())
    }

    pub fn emission(&self) -> &'a [u8] {
        let info = self.material().emissive_texture();
        self.png(info.expect("emission texture").texture())
    }

    fn material(&self) -> gltf::Material<'_> {
        self.doc.materials().next().expect("glb material")
    }

    fn png(&self, texture: gltf::Texture) -> &'a [u8] {
        let gltf::image::Source::View { view, .. } = texture.source().source() else {
            panic!("texture image is not inside the glb")
        };
        &self.bin[view.offset()..view.offset() + view.length()]
    }
}

/// Decodes a PNG into a texture with smaller copies of itself, so distant surfaces sample a
/// blend instead of flickering between single texels.
fn mipmapped_texture(png: &[u8]) -> Texture2D {
    let texture = Texture2D::from_file_with_format(png, Some(ImageFormat::Png));
    texture.set_filter(FilterMode::Linear);
    let ctx = unsafe { get_internal_gl() }.quad_context;
    let id = texture.raw_miniquad_id();
    ctx.texture_generate_mipmaps(id);
    ctx.texture_set_min_filter(id, MqFilter::Linear, MipmapFilterMode::Linear);
    texture
}

/// The colours of one placed mesh.
#[derive(Clone, Copy)]
pub struct Paint {
    /// Multiplies the surface texture.
    pub tint: Vec3,
    /// Multiplies the glow texture.
    pub glow: Vec3,
}

impl Paint {
    /// A surface whose glow texture shines in `color`, which also lightly tints the surface.
    pub fn glowing(color: Vec3, strength: f32) -> Paint {
        Paint {
            tint: Vec3::ONE.lerp(color, 0.15),
            glow: color * 1.2 * strength,
        }
    }
}

/// Mesh copies that share one pair of textures. Built with `add`, then sent to the GPU once
/// with `upload`.
pub struct Chunks {
    albedo: Texture2D,
    emission: Texture2D,
    building: Vec<(Vec<LitVertex>, Vec<u16>)>,
    uploaded: Vec<(BufferId, BufferId, i32)>,
}

impl Chunks {
    /// Decodes one texture a frame, so the menu keeps moving while the models load.
    pub async fn textured(glb: &Glb<'_>) -> Chunks {
        next_frame().await;
        let albedo = mipmapped_texture(glb.albedo());
        next_frame().await;
        Chunks::new(albedo, mipmapped_texture(glb.emission()))
    }

    /// For meshes coloured by their `Paint` alone.
    pub fn plain() -> Chunks {
        let texel = |rgb: u8| Texture2D::from_rgba8(1, 1, &[rgb, rgb, rgb, 255]);
        Chunks::new(texel(255), texel(0))
    }

    fn new(albedo: Texture2D, emission: Texture2D) -> Chunks {
        Chunks {
            albedo,
            emission,
            building: Vec::new(),
            uploaded: Vec::new(),
        }
    }

    /// Adds one copy of `src`, turned by `turn` and moved to `at`, lit by `lights`.
    pub fn add(
        &mut self,
        src: &Source,
        at: Vec3,
        turn: Quat,
        paint: Paint,
        lights: &[(Vec4, Vec4)],
    ) {
        let bytes = |c: Vec3| (c.extend(1.0) * 255.0).round().to_array().map(|x| x as u8);
        let full = |(verts, _): &(Vec<LitVertex>, _)| verts.len() + src.verts.len() > CHUNK_VERTS;
        if self.building.last().is_none_or(full) {
            self.building.push(Default::default());
        }
        let (verts, indices) = self.building.last_mut().unwrap();
        let first = verts.len() as u32;
        indices.extend(src.indices.iter().map(|i| (first + i) as u16));
        verts.extend(src.verts.iter().map(|&(p, uv, n)| {
            let position = at + turn * p;
            LitVertex {
                position,
                uv,
                tint: bytes(paint.tint),
                glow: bytes(paint.glow),
                light: light_on(position, turn * n, lights),
            }
        }));
    }

    /// Sends everything added since the last upload to the GPU, in place of what was there.
    pub fn upload(&mut self) {
        let ctx = unsafe { get_internal_gl() }.quad_context;
        for (verts, indices, _) in self.uploaded.drain(..) {
            ctx.delete_buffer(verts);
            ctx.delete_buffer(indices);
        }
        for (verts, indices) in self.building.drain(..) {
            let mut buffer = |kind, data| ctx.new_buffer(kind, BufferUsage::Immutable, data);
            self.uploaded.push((
                buffer(BufferType::VertexBuffer, BufferSource::slice(&verts)),
                buffer(BufferType::IndexBuffer, BufferSource::slice(&indices)),
                indices.len() as i32,
            ));
        }
    }
}

/// The GPU program that draws `Chunks`.
pub struct LitPipeline(Pipeline);

impl LitPipeline {
    pub fn load() -> LitPipeline {
        let ctx = unsafe { get_internal_gl() }.quad_context;
        let shader = ctx
            .new_shader(
                ShaderSource::Glsl {
                    vertex: VERTEX,
                    fragment: FRAGMENT,
                },
                ShaderMeta {
                    images: vec!["Albedo".to_string(), "Emission".to_string()],
                    uniforms: UniformBlockLayout {
                        uniforms: vec![UniformDesc::new("Projection", UniformType::Mat4)],
                    },
                },
            )
            .expect("lit shader");
        LitPipeline(ctx.new_pipeline(
            &[BufferLayout::default()],
            &[
                VertexAttribute::new("position", VertexFormat::Float3),
                VertexAttribute::new("texcoord", VertexFormat::Float2),
                VertexAttribute::new("tint", VertexFormat::Byte4),
                VertexAttribute::new("glow", VertexFormat::Byte4),
                VertexAttribute::new("light", VertexFormat::Float3),
            ],
            shader,
            PipelineParams {
                depth_write: true,
                depth_test: Comparison::LessOrEqual,
                ..Default::default()
            },
        ))
    }

    /// Draws straight to the screen, after anything macroquad still holds.
    pub fn draw<'a>(&self, projection: Mat4, chunks: impl Iterator<Item = &'a Chunks>) {
        let mut gl = unsafe { get_internal_gl() };
        gl.flush();
        let ctx = gl.quad_context;
        ctx.begin_default_pass(PassAction::Nothing);
        ctx.apply_pipeline(&self.0);
        for c in chunks {
            for &(verts, indices, count) in &c.uploaded {
                ctx.apply_bindings(&Bindings {
                    vertex_buffers: vec![verts],
                    index_buffer: indices,
                    images: vec![c.albedo.raw_miniquad_id(), c.emission.raw_miniquad_id()],
                });
                ctx.apply_uniforms(UniformsSource::table(&projection));
                ctx.draw(0, count, 1);
            }
        }
        ctx.end_render_pass();
    }
}

/// A fixed pseudo-random number per hex, so each hex picks the same model and turn every run.
pub fn hash(h: Hex) -> u64 {
    let mut z = (h.q as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (h.r as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use macroquad::math::{vec2, vec3};

    fn area(s: &Source) -> f32 {
        (s.indices.as_chunks::<3>().0.iter())
            .map(|tri| {
                let [a, b, c] = tri.map(|i| s.verts[i as usize].0);
                (b - a).cross(c - a).length() / 2.0
            })
            .sum()
    }

    #[test]
    fn splitting_long_edges_keeps_the_surface_and_leaves_no_gaps() {
        let corner = |x: f32, z: f32| (vec3(x, 0.0, z), vec2(x, z), Vec3::Y);
        let mut plate = Source {
            verts: vec![
                corner(0.0, 0.0),
                corner(1.7, 0.0),
                corner(1.7, 0.9),
                corner(0.0, 0.9),
            ],
            indices: vec![0, 2, 1, 0, 3, 2],
        };
        plate.split_long_edges(0.3);
        assert!((area(&plate) - 1.7 * 0.9).abs() < 1e-4);
        let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
        for &[a, b, c] in plate.indices.as_chunks::<3>().0 {
            for (i, j) in [(a, b), (b, c), (c, a)] {
                let [p, q] = [i, j].map(|k| plate.verts[k as usize].0);
                assert!(p.distance(q) <= 0.3);
                *uses.entry((i.min(j), i.max(j))).or_default() += 1;
            }
        }
        for ((i, j), n) in uses {
            let [p, q] = [i, j].map(|k| plate.verts[k as usize].0);
            let on_rim = (p.x == q.x && (p.x == 0.0 || p.x == 1.7))
                || (p.z == q.z && (p.z == 0.0 || p.z == 0.9));
            assert_eq!(n, if on_rim { 1 } else { 2 }, "edge {p} to {q}");
        }
        for (p, uv, n) in plate.verts {
            assert!(uv.distance(vec2(p.x, p.z)) < 1e-5);
            assert_eq!(n, Vec3::Y);
        }
    }
}
