//! Every file the game draws, compiled into the executable, so a copy of the exe runs on its
//! own from any folder. Each .glb already carries its colour and glow textures, so the loose
//! PNGs beside it are not compiled in.

macro_rules! asset {
    ($($path:literal),+) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $($path),+))
    };
}

/// Each name is a `.glb` under `assets/`. Tests also get the list, to compare each model's
/// textures with the loose PNGs beside it.
macro_rules! models {
    ($($name:ident = $stem:literal),+ $(,)?) => {
        $(pub const $name: &[u8] = asset!($stem, ".glb");)+

        #[cfg(test)]
        const MODELS: &[(&[u8], &str)] = &[$(($name, $stem)),+];
    };
}

models! {
    FLOOR = "floor/blackstone_floor",
    WALL_LATTICE = "walls/blackstone_wall_lattice",
    WALL_SENTINEL = "walls/blackstone_wall_sentinel",
}

/// The portrait and standee figure of one explorer, keyed by roster label.
pub struct ExplorerArt {
    pub label: &'static str,
    pub portrait: &'static [u8],
    pub figure: &'static [u8],
}

macro_rules! explorer {
    ($label:literal) => {
        ExplorerArt {
            label: $label,
            portrait: asset!("explorers/", $label, "_portrait.png"),
            figure: asset!("explorers/", $label, "_figure.png"),
        }
    };
}

pub const EXPLORERS: [ExplorerArt; 7] = [
    explorer!("JD"),
    explorer!("TP"),
    explorer!("EL"),
    explorer!("PV"),
    explorer!("UR"),
    explorer!("DG"),
    explorer!("AS"),
];

#[cfg(test)]
mod tests {
    use macroquad::prelude::{Image, ImageFormat};

    use super::*;
    use crate::baked::Glb;

    #[test]
    fn each_model_carries_the_same_textures_as_the_loose_pngs() {
        for &(bytes, stem) in MODELS {
            let glb = Glb::parse(bytes);
            for (png, suffix) in [(glb.albedo(), "albedo"), (glb.emission(), "emission")] {
                let path = format!("{}/assets/{stem}_{suffix}.png", env!("CARGO_MANIFEST_DIR"));
                let loose = std::fs::read(&path).unwrap();
                assert!(
                    png == loose.as_slice(),
                    "{stem} {suffix} differs from {path}"
                );
                Image::from_file_with_format(png, Some(ImageFormat::Png)).unwrap();
            }
            assert!(!glb.meshes().is_empty(), "{stem} has meshes");
        }
    }

    #[test]
    fn explorer_art_decodes() {
        for e in &EXPLORERS {
            for png in [e.portrait, e.figure] {
                Image::from_file_with_format(png, Some(ImageFormat::Png)).unwrap();
            }
        }
    }
}
