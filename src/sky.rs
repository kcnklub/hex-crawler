//! The backdrop behind the board: the void around the Blackstone Fortress. Dim stars, a faint
//! violet nebula band, and the fortress itself, a cluster of huge dark pyramids with dim purple
//! seams. Drawn from the view direction alone, so it never moves when the camera pans or zooms,
//! only when it turns. Kept dark and grey so the board stays the brightest thing. The nebula's
//! noise is too slow for a phone to work out every frame, so it is painted once into a texture.

use macroquad::miniquad::{Comparison, TextureWrap};
use macroquad::models::{Mesh, Vertex, draw_mesh};
use macroquad::prelude::*;

use crate::view::View;

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;

varying highp vec2 ndc;

void main() {
    ndc = position.xy;
    // At the far plane, so anything already drawn hides the sky.
    gl_Position = vec4(position.xy, 1.0, 1.0);
}"#;

/// Shared by both shaders below.
const NOISE: &str = r#"#version 100
precision highp float;
varying highp vec2 ndc;

float hash3(vec3 p) {
    p = fract(p * 0.3183099 + 0.1);
    p *= 17.0;
    return fract(p.x * p.y * p.z * (p.x + p.y + p.z));
}

float noise(vec3 x) {
    vec3 i = floor(x);
    vec3 f = fract(x);
    f = f * f * (3.0 - 2.0 * f);
    return mix(mix(mix(hash3(i + vec3(0, 0, 0)), hash3(i + vec3(1, 0, 0)), f.x),
                   mix(hash3(i + vec3(0, 1, 0)), hash3(i + vec3(1, 1, 0)), f.x), f.y),
               mix(mix(hash3(i + vec3(0, 0, 1)), hash3(i + vec3(1, 0, 1)), f.x),
                   mix(hash3(i + vec3(0, 1, 1)), hash3(i + vec3(1, 1, 1)), f.x), f.y), f.z);
}
"#;

/// Paints the nebula's noise over every direction, longitude across and latitude up: the clouds
/// in red, the dust lanes in green and the mix of its two colours in blue.
const NEBULA_FRAGMENT: &str = r#"
float fbm(vec3 p) {
    float sum = 0.0;
    float amp = 0.5;
    for (int i = 0; i < 5; i++) {
        sum += amp * noise(p);
        p = p * 2.03 + vec3(1.7, 9.2, 4.1);
        amp *= 0.5;
    }
    return sum;
}

void main() {
    float lon = ndc.x * 3.14159265;
    float lat = ndc.y * 1.57079633;
    vec3 d = vec3(cos(lat) * cos(lon), sin(lat), cos(lat) * sin(lon));
    float cloud = smoothstep(0.30, 0.85, fbm(d * 2.6));
    float dust = smoothstep(0.42, 0.68, fbm(d * 5.0 + 3.0));
    float hue = smoothstep(0.4, 0.7, fbm(d * 1.3 + 7.0));
    gl_FragColor = vec4(cloud, dust, hue, 1.0);
}"#;

const FRAGMENT: &str = r#"
uniform mat4 Unproject;
uniform sampler2D Nebula;

// One layer of stars: at most one per grid cell, and only in a few cells.
float stars(vec3 d, float cells, float chance, float size) {
    vec3 p = d * cells;
    vec3 cell = floor(p);
    float pick = hash3(cell);
    if (pick > chance) return 0.0;
    vec3 jitter = vec3(hash3(cell + 11.0), hash3(cell + 23.0), hash3(cell + 37.0));
    vec3 star = normalize((cell + 0.25 + 0.5 * jitter) / cells);
    float angle = length(d - star);
    float glow = 1.0 - smoothstep(0.0, size, angle);
    return glow * glow * (0.35 + 0.65 * hash3(cell + 51.0));
}

// Where the ray first enters an elongated octahedron, a double pyramid centred at c with
// half width w and half height h. Returns the distance, or -1 for a miss; n gets the face.
float pyramid(vec3 d, vec3 c, float w, float h, out vec3 n) {
    float tin = 0.0;
    float tout = 1e9;
    n = vec3(0.0);
    for (int i = 0; i < 8; i++) {
        float sx = mod(float(i), 2.0) < 1.0 ? 1.0 : -1.0;
        float sy = mod(floor(float(i) / 2.0), 2.0) < 1.0 ? 1.0 : -1.0;
        float sz = float(i) < 4.0 ? 1.0 : -1.0;
        vec3 face = normalize(vec3(sx / w, sy / h, sz / w));
        float s = dot(face, vec3(sx * w, 0.0, 0.0));
        float num = s + dot(face, c);
        float den = dot(face, d);
        if (abs(den) < 1e-6) {
            if (num < 0.0) return -1.0;
        } else if (den > 0.0) {
            tout = min(tout, num / den);
        } else if (num / den > tin) {
            tin = num / den;
            n = face;
        }
    }
    return (tin > 0.0 && tin <= tout) ? tin : -1.0;
}

// Seams on a fortress face: a triangle lattice in the face plane, only partly lit.
float seams(vec3 p, vec3 n) {
    vec3 u = normalize(cross(n, vec3(0.0, 1.0, 0.0)));
    vec3 v = cross(n, u);
    vec2 q = vec2(dot(p, u), dot(p, v)) * 0.035;
    float a = q.y;
    float b = 0.866 * q.x + 0.5 * q.y;
    float c = 0.866 * q.x - 0.5 * q.y;
    float line = 0.0;
    for (int i = 0; i < 3; i++) {
        float t = i == 0 ? a : (i == 1 ? b : c);
        float dist = abs(fract(t) - 0.5);
        line = max(line, smoothstep(0.455, 0.49, dist));
    }
    float lit = smoothstep(0.5, 0.7, noise(p * 0.02));
    return line * lit;
}

void main() {
    vec4 near = Unproject * vec4(ndc, -1.0, 1.0);
    vec4 far = Unproject * vec4(ndc, 1.0, 1.0);
    vec3 d = normalize(far.xyz / far.w - near.xyz / near.w);

    // The void: near black, a touch bluer above than below.
    vec3 col = mix(vec3(0.010, 0.010, 0.014), vec3(0.020, 0.021, 0.030), d.y * 0.5 + 0.5);

    // A wide, faint nebula band, tilted across the sky, with dark dust lanes in it.
    vec3 band_n = normalize(vec3(0.35, 0.80, -0.25));
    float across = dot(d, band_n);
    float band = exp(-across * across / 0.09);
    vec2 lon_lat = vec2(atan(d.z, d.x) / 6.2831853, asin(clamp(d.y, -1.0, 1.0)) / 3.14159265);
    vec3 nebula = texture2D(Nebula, lon_lat + 0.5).rgb;
    float dust = nebula.g;
    float neb = band * nebula.r * (1.0 - 0.7 * dust);
    vec3 violet = vec3(0.100, 0.068, 0.135);
    vec3 teal = vec3(0.035, 0.065, 0.075);
    col += neb * mix(violet, teal, nebula.b);

    float star = stars(d, 150.0, 0.04, 0.0022) * 0.55 + stars(d, 320.0, 0.02, 0.0014) * 0.30;
    star *= 1.0 - 0.8 * dust * band;
    col += star * vec3(0.80, 0.82, 0.90);

    // The fortress: three dark pyramids far off, slightly below the board.
    vec3 fort_dir = normalize(vec3(-0.12, -0.42, -0.90));
    // Every pyramid lies within 0.35 radians of that direction.
    if (dot(d, fort_dir) > 0.939) {
        vec3 fort = fort_dir * 1000.0;
        vec3 n;
        vec3 bestn = vec3(0.0);
        float best = 1e9;
        float t;
        t = pyramid(d, fort, 120.0, 220.0, n);
        if (t > 0.0 && t < best) { best = t; bestn = n; }
        t = pyramid(d, fort + vec3(-150.0, -40.0, 60.0), 70.0, 130.0, n);
        if (t > 0.0 && t < best) { best = t; bestn = n; }
        t = pyramid(d, fort + vec3(120.0, -70.0, -40.0), 55.0, 95.0, n);
        if (t > 0.0 && t < best) { best = t; bestn = n; }
        if (best < 1e8) {
            vec3 p = d * best;
            float side = max(dot(bestn, normalize(vec3(-0.6, 0.5, 0.6))), 0.0);
            col = vec3(0.012, 0.012, 0.016) + vec3(0.030, 0.029, 0.040) * side;
            col += vec3(0.30, 0.16, 0.48) * 0.30 * seams(p - fort, bestn);
        }
    }

    // Dither, so the dark gradients do not band.
    col += (hash3(vec3(gl_FragCoord.xy, 3.0)) - 0.5) / 255.0;
    gl_FragColor = vec4(col, 1.0);
}"#;

/// Texels across and down the nebula texture.
const NEBULA_SIZE: (u32, u32) = (1024, 512);

pub struct Sky {
    material: Material,
    quad: Mesh,
    /// Kept alive because the material stores only its texture's id.
    _nebula: RenderTarget,
}

impl Sky {
    pub fn load() -> Sky {
        // The four corners of the screen, in the -1..1 space the vertex shader writes straight out.
        let corner = |x: f32, y: f32| Vertex::new(x, y, 0.0, 0.0, 0.0, WHITE);
        let quad = Mesh {
            vertices: vec![
                corner(-1.0, -1.0),
                corner(1.0, -1.0),
                corner(1.0, 1.0),
                corner(-1.0, 1.0),
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texture: None,
        };
        let nebula = paint_nebula(&quad);
        let material = sky_material(
            FRAGMENT,
            PipelineParams {
                // miniquad only tests depth when it also writes it.
                depth_write: true,
                depth_test: Comparison::LessOrEqual,
                ..Default::default()
            },
            vec![UniformDesc::new("Unproject", UniformType::Mat4)],
            vec!["Nebula".to_string()],
        );
        material.set_texture("Nebula", nebula.texture.clone());
        Sky {
            material,
            quad,
            _nebula: nebula,
        }
    }

    /// Fills whatever the solid things drawn so far leave empty. Draw see-through things after
    /// it, or it paints over them.
    #[expect(clippy::disallowed_methods, reason = "one quad")]
    pub fn draw(&self, view: &View) {
        self.material.set_uniform("Unproject", view.unproject());
        gl_use_material(&self.material);
        draw_mesh(&self.quad);
        gl_use_default_material();
    }
}

fn sky_material(
    fragment: &str,
    pipeline_params: PipelineParams,
    uniforms: Vec<UniformDesc>,
    textures: Vec<String>,
) -> Material {
    load_material(
        ShaderSource::Glsl {
            vertex: VERTEX,
            fragment: &format!("{NOISE}{fragment}"),
        },
        MaterialParams {
            pipeline_params,
            uniforms,
            textures,
        },
    )
    .expect("sky material")
}

#[expect(clippy::disallowed_methods, reason = "one quad, drawn once at load")]
fn paint_nebula(quad: &Mesh) -> RenderTarget {
    let (width, height) = NEBULA_SIZE;
    let target = render_target(width, height);
    target.texture.set_filter(FilterMode::Linear);
    // Longitude runs all the way round, so the left and right edges must blend into each other.
    unsafe { get_internal_gl() }.quad_context.texture_set_wrap(
        target.texture.raw_miniquad_id(),
        TextureWrap::Repeat,
        TextureWrap::Clamp,
    );
    set_camera(&Camera2D {
        render_target: Some(target.clone()),
        ..Default::default()
    });
    // Dropping the material frees its shader, and the draw only runs at `set_default_camera`.
    let material = sky_material(NEBULA_FRAGMENT, PipelineParams::default(), vec![], vec![]);
    gl_use_material(&material);
    draw_mesh(quad);
    gl_use_default_material();
    set_default_camera();
    target
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nebula_is_painted_once_and_not_for_every_frame() {
        let calls = FRAGMENT.matches("noise(").count();
        assert!(
            calls <= 1 && !FRAGMENT.contains("fbm"),
            "too slow for a phone: {calls}"
        );
    }
}
