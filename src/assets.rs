//! Every file the game draws, models, unit art and fonts, compiled into the executable, so a
//! copy of the exe runs on its own from any folder. Each .glb already carries its colour and glow textures, so the loose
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

/// The bundled fonts, listed with their licences in `assets/fonts/SOURCES.md`.
pub const CINZEL: &[u8] = asset!("fonts/Cinzel.ttf");
pub const BARLOW_REGULAR: &[u8] = asset!("fonts/BarlowSemiCondensed-Regular.ttf");
pub const BARLOW_SEMIBOLD: &[u8] = asset!("fonts/BarlowSemiCondensed-SemiBold.ttf");
pub const BARLOW_BOLD: &[u8] = asset!("fonts/BarlowSemiCondensed-Bold.ttf");
pub const RAJDHANI_MEDIUM: &[u8] = asset!("fonts/Rajdhani-Medium.ttf");
pub const RAJDHANI_BOLD: &[u8] = asset!("fonts/Rajdhani-Bold.ttf");

/// One unit's portrait and the figure printed on its card, keyed by its label.
pub struct UnitArt {
    pub label: &'static str,
    pub portrait: &'static [u8],
    pub figure: &'static [u8],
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
mod tests {
    use macroquad::prelude::{Image, ImageFormat};

    use super::*;
    use crate::baked::Glb;
    use crate::enemy;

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
    fn unit_art_decodes() {
        for art in EXPLORERS.iter().chain(&ENEMIES) {
            for png in [art.portrait, art.figure] {
                Image::from_file_with_format(png, Some(ImageFormat::Png)).unwrap();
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
