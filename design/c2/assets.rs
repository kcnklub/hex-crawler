//! src/assets.rs. Every model and texture the game draws, compiled into the exe so the release
//! is one file and a friend cannot end up with a missing assets/ folder. The table is the single
//! list: the macro writes the enum, the embedded bytes, and the dev-disk path from one line each.

use std::borrow::Cow;

macro_rules! assets {
    ($($name:ident => $path:literal,)*) => {
        #[derive(Clone, Copy, Debug)]
        pub enum Asset { $($name),* }
        impl Asset {
            pub const ALL: &'static [Asset] = &[$(Asset::$name),*];
            /// Path under assets/, e.g. "floor/blackstone_floor.glb".
            pub fn path(self) -> &'static str { match self { $(Asset::$name => $path),* } }
            fn embedded(self) -> &'static [u8] {
                match self { $(Asset::$name => include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $path))),* }
            }
        }
    };
}

assets! {
    FloorMesh => "floor/blackstone_floor.glb",
    FloorAlbedo => "floor/blackstone_floor_albedo.png",
    FloorEmission => "floor/blackstone_floor_emission.png",
    LatticeMesh => "walls/blackstone_wall_lattice.glb",
    LatticeAlbedo => "walls/blackstone_wall_lattice_albedo.png",
    LatticeEmission => "walls/blackstone_wall_lattice_emission.png",
    SentinelMesh => "walls/blackstone_wall_sentinel.glb",
    SentinelAlbedo => "walls/blackstone_wall_sentinel_albedo.png",
    SentinelEmission => "walls/blackstone_wall_sentinel_emission.png",
    // explorers/<label>_{portrait,figure}.png, 14 entries
}

/// The bytes to decode. `HEX_CRAWLER_ASSETS=<dir>` (a folder shaped like assets/) reads from
/// disk instead, so art can be iterated without a rebuild; absent, the embedded copy is used.
/// Existing HEX_CRAWLER_ART_DIR keeps working for explorer art in render.rs.
pub fn bytes(asset: Asset) -> Cow<'static, [u8]> { todo!() }

/// Explorer art by roster label, from the same table (portrait, figure).
pub fn explorer_art(label: &str) -> Option<(Cow<'static, [u8]>, Cow<'static, [u8]>)> { todo!() }

// Call-site migrations (each file loses its CARGO_MANIFEST_DIR concat!):
//   baked::load_glb(path: &str)  -> load_glb(bytes: &[u8])      via gltf::import_slice
//   baked::load_albedo(path)     -> load_albedo(bytes)          via Texture2D::from_file_with_format
//   lighting EMISSIONS table of paths -> table of Asset
//   render::Art::load            -> assets::explorer_art(label)
//
// #[cfg(test)] every roster label has both explorer files in the table; every *.glb and *.png
// under assets/floor and assets/walls is in Asset::ALL (the one hand-synced list is guarded
// by a test that fails when the folder and the table disagree).
