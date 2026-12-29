//! Every file the game draws, models, unit art and fonts, compiled into the executable, so a
//! copy of the exe runs on its own from any folder. The browser build holds only the fonts and
//! downloads the rest. Each .glb already carries its colour and glow textures, so the loose PNGs
//! beside it are not used.

use std::borrow::Cow;

use macroquad::Error;

/// A model or picture. The browser build leaves it out, so the menu opens without waiting for
/// it, and `scripts/web.sh` puts it beside the page at the same path.
#[derive(Clone, Copy)]
pub struct AssetFile {
    #[cfg(target_arch = "wasm32")]
    path: &'static str,
    #[cfg(not(target_arch = "wasm32"))]
    bytes: &'static [u8],
}

impl AssetFile {
    #[cfg(target_arch = "wasm32")]
    #[expect(
        clippy::disallowed_methods,
        reason = "web.sh puts every asset beside the page"
    )]
    pub async fn load(self) -> Result<Cow<'static, [u8]>, Error> {
        macroquad::file::load_file(self.path).await.map(Cow::from)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn load(self) -> Result<Cow<'static, [u8]>, Error> {
        Ok(self.bytes.into())
    }
}

macro_rules! embedded {
    ($($path:literal),+) => {
        include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/", $($path),+))
    };
}

macro_rules! asset {
    ($($path:literal),+) => {
        AssetFile {
            #[cfg(target_arch = "wasm32")]
            path: concat!("assets/", $($path),+),
            #[cfg(not(target_arch = "wasm32"))]
            bytes: embedded!($($path),+),
        }
    };
}

/// Each name is a `.glb` under `assets/`. Tests also get the list, to compare each model's
/// textures with the loose PNGs beside it.
macro_rules! models {
    ($($name:ident = $stem:literal),+ $(,)?) => {
        $(pub const $name: AssetFile = asset!($stem, ".glb");)+

        #[cfg(test)]
        const MODELS: &[(AssetFile, &str)] = &[$(($name, $stem)),+];
    };
}

models! {
    FLOOR = "floor/blackstone_floor",
    WALL_LATTICE = "walls/blackstone_wall_lattice",
    WALL_SENTINEL = "walls/blackstone_wall_sentinel",
}

/// The bundled fonts, listed with their licences in `assets/fonts/SOURCES.md`.
pub const CINZEL: &[u8] = embedded!("fonts/Cinzel.ttf");
pub const BARLOW_REGULAR: &[u8] = embedded!("fonts/BarlowSemiCondensed-Regular.ttf");
pub const BARLOW_SEMIBOLD: &[u8] = embedded!("fonts/BarlowSemiCondensed-SemiBold.ttf");
pub const BARLOW_BOLD: &[u8] = embedded!("fonts/BarlowSemiCondensed-Bold.ttf");
pub const RAJDHANI_MEDIUM: &[u8] = embedded!("fonts/Rajdhani-Medium.ttf");
pub const RAJDHANI_BOLD: &[u8] = embedded!("fonts/Rajdhani-Bold.ttf");

/// One unit's portrait and the figure printed on its card, keyed by its label.
pub struct UnitArt {
    pub label: &'static str,
    pub portrait: AssetFile,
    pub figure: AssetFile,
}

macro_rules! unit_art {
    ($folder:literal, $label:literal) => {
        UnitArt {
            label: $label,
            portrait: asset!($folder, "/", $label, "_portrait.png"),
            figure: asset!($folder, "/", $label, "_figure.png"),
        }
    };
}

pub const EXPLORERS: [UnitArt; 7] = [
    unit_art!("explorers", "JD"),
    unit_art!("explorers", "TP"),
    unit_art!("explorers", "EL"),
    unit_art!("explorers", "PV"),
    unit_art!("explorers", "UR"),
    unit_art!("explorers", "DG"),
    unit_art!("explorers", "AS"),
];

pub const ENEMIES: [UnitArt; 3] = [
    unit_art!("enemies", "D"),
    unit_art!("enemies", "UG"),
    unit_art!("enemies", "NC"),
];

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "tests never run in a browser")]
mod tests {
    use macroquad::prelude::{Image, ImageFormat};

    use super::*;
    use crate::baked::Glb;
    use crate::enemy;

    #[test]
    fn each_model_carries_the_same_textures_as_the_loose_pngs() {
        for &(file, stem) in MODELS {
            let glb = Glb::parse(file.bytes);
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
    fn unit_art_decodes() {
        for art in EXPLORERS.iter().chain(&ENEMIES) {
            for png in [art.portrait, art.figure] {
                Image::from_file_with_format(png.bytes, Some(ImageFormat::Png)).unwrap();
            }
        }
    }

    #[test]
    fn every_enemy_card_has_art() {
        for card in enemy::CARDS.iter() {
            assert!(
                ENEMIES.iter().any(|art| art.label == card.label),
                "{} has art",
                card.name
            );
        }
    }
}
