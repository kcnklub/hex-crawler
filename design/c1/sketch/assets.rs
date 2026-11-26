//! Every file the game draws, compiled into the executable. A friend's copy needs no assets
//! folder, no install path, and no particular working directory.
//!
//! Measured on the current assets: each .glb already carries its albedo and emission PNGs
//! (floor: image bufferViews of 3,302,770 and 379,825 bytes, the exact sizes of the
//! separate blackstone_floor_albedo.png and _emission.png). So only the three .glb files and
//! the explorer art are embedded, about 14.5 MB instead of about 27 MB, and textures are
//! read out of the .glb by image name. The loose PNGs stay in the repo as Blender build
//! output but nothing loads them.

use std::collections::HashMap;

use crate::baked::Source;

pub const FLOOR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/floor/blackstone_floor.glb"
));
pub const WALL_LATTICE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/walls/blackstone_wall_lattice.glb"
));
pub const WALL_SENTINEL: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/assets/walls/blackstone_wall_sentinel.glb"
));

pub struct ExplorerArt {
    pub label: &'static str,
    pub portrait: &'static [u8],
    pub figure: &'static [u8],
}

macro_rules! explorer_art {
    ($label:literal) => {
        ExplorerArt {
            label: $label,
            portrait: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/explorers/", $label, "_portrait.png")),
            figure: include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/explorers/", $label, "_figure.png")),
        }
    };
}

/// Replaces render.rs's `LABELS`. A test fails when this list and ROSTER's labels differ.
pub const EXPLORERS: [ExplorerArt; 7] = [
    explorer_art!("JD"),
    explorer_art!("TP"),
    explorer_art!("EL"),
    explorer_art!("PV"),
    explorer_art!("UR"),
    explorer_art!("DG"),
    explorer_art!("AS"),
];

/// One parsed .glb: its meshes by name and the raw PNG bytes of its images by name.
pub struct Glb {
    pub meshes: HashMap<String, Source>,
    pub images: HashMap<String, &'static [u8]>,
}

impl Glb {
    /// `gltf::Glb::from_slice` borrows the JSON and BIN chunks out of `bytes` (so image
    /// slices stay `'static`), `gltf::Document` from the JSON; meshes read from the BIN chunk (what `baked::load_glb`
    /// does today, minus the file read and minus decoding the images into pixels, which
    /// `gltf::import` did and nobody used); images are slices of `bytes` at their
    /// bufferView. Panics on a malformed .glb: it is compiled in and covered by a test.
    pub fn parse(bytes: &'static [u8]) -> Glb {
        todo!()
    }

    /// `images["<stem>_albedo"]` and friends. Panics naming the missing image.
    pub fn image(&self, name: &str) -> &'static [u8] {
        todo!()
    }
}

// Loader changes elsewhere:
// - baked::load_glb(path) -> deleted; callers use Glb::parse(assets::FLOOR).meshes
// - baked::load_albedo(path).await -> load_albedo(png: &[u8]) (sync):
//     Texture2D::from_file_with_format(png, Some(ImageFormat::Png)), set_filter, build_mipmaps
// - lighting::EMISSIONS paths -> emission PNG bytes from the same Glb values
//   (Glb::image("blackstone_floor_emission") etc.)
// - render::Art::load: HEX_CRAWLER_ART_DIR, when set, still reads files (art trials);
//   otherwise EXPLORERS bytes. Missing art still falls back to the roster-colour card.

#[cfg(test)]
mod tests {
    // - each embedded .glb parses, has the meshes floor/walls take by name, and carries
    //   images named <stem>_albedo and <stem>_emission that decode as PNG
    // - EXPLORERS labels == ROSTER labels, as sets
    // - each explorer PNG decodes (macroquad Image::from_file_with_format, no GPU)
}
