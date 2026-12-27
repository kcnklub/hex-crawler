//! The browser page's own text boxes, laid unseen over the ones the menu draws. A phone opens
//! its keyboard only when one of these is tapped. The page shows them only on a touch screen, and
//! the desktop game has none.

pub use platform::{edited, hide, show};

#[cfg(target_arch = "wasm32")]
mod platform {
    use macroquad::math::Rect;

    use crate::menu::Field;

    #[link(wasm_import_module = "env")]
    unsafe extern "C" {
        fn hex_text_box_show(
            field: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            text: *const u8,
            len: usize,
        );
        safe fn hex_text_box_hide();
        /// Stages the box's text and returns its length, or -1 when nobody touched the box.
        safe fn hex_text_box_edited(field: u32) -> i32;
        fn hex_text_box_take(dest: *mut u8);
    }

    /// Checked against web/text_box.js's version by miniquad's loader.
    #[unsafe(no_mangle)]
    pub extern "C" fn hex_text_box_crate_version() -> u32 {
        1
    }

    /// Lays the box for `field` over `at`, holding `text` until the player taps it.
    pub fn show(field: Field, at: Rect, text: &str) {
        let (ptr, len) = (text.as_ptr(), text.len());
        unsafe { hex_text_box_show(field as u32, at.x, at.y, at.w, at.h, ptr, len) };
    }

    /// Takes the boxes away and closes the phone's keyboard.
    pub fn hide() {
        hex_text_box_hide();
    }

    /// What the box for `field` holds, if the player tapped it or typed in it since last asked.
    pub fn edited(field: Field) -> Option<String> {
        let len = usize::try_from(hex_text_box_edited(field as u32)).ok()?;
        let mut bytes = vec![0u8; len];
        unsafe { hex_text_box_take(bytes.as_mut_ptr()) };
        String::from_utf8(bytes).ok()
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod platform {
    use macroquad::math::Rect;

    use crate::menu::Field;

    pub fn show(_: Field, _: Rect, _: &str) {}

    pub fn hide() {}

    pub fn edited(_: Field) -> Option<String> {
        None
    }
}
