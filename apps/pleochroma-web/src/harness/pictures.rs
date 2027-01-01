//! What a page draws: a PNG file for a person to look at, and how bright a part of it is.

use std::path::PathBuf;

use slint::{ComponentHandle, Rgba8Pixel, SharedPixelBuffer};

use super::Page;

/// Overrides the folder of [`Page::save_picture`].
const ENV_OUT: &str = "PLEOCHROMA_SCREENS_OUT";

fn folder() -> PathBuf {
    std::env::var_os(ENV_OUT)
        .filter(|value| !value.is_empty())
        .map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../work/screens/browser"),
            PathBuf::from,
        )
}

impl Page {
    /// Draws the window, popups included, with Slint's software renderer and writes it as
    /// `<name>.png` into `work/screens/browser` (or `PLEOCHROMA_SCREENS_OUT`).
    ///
    /// # Panics
    ///
    /// When the window cannot be drawn or the file cannot be written.
    pub fn save_picture(&self, name: &str) {
        let pixels = self.pixels();
        let folder = folder();
        std::fs::create_dir_all(&folder).expect("the picture folder can be made");
        let file = folder.join(format!("{name}.png"));
        image::save_buffer(
            &file,
            pixels.as_bytes(),
            pixels.width(),
            pixels.height(),
            image::ExtendedColorType::Rgba8,
        )
        .expect("the picture is written");
        println!("wrote {}", file.display());
    }

    /// The brightest color channel, 0 to 255, that the window draws inside `rect`, given as
    /// `(x, y, width, height)`.
    ///
    /// # Panics
    ///
    /// When the window cannot be drawn.
    #[must_use]
    pub fn brightest_in(&self, rect: (u32, u32, u32, u32)) -> u8 {
        let (left, top, width, height) = rect;
        let pixels = self.pixels();
        let columns = left..(left + width).min(pixels.width());
        (top..(top + height).min(pixels.height()))
            .flat_map(|row| columns.clone().map(move |column| (row, column)))
            .filter_map(|(row, column)| {
                let at = u64::from(row) * u64::from(pixels.width()) + u64::from(column);
                pixels.as_slice().get(usize::try_from(at).ok()?)
            })
            .map(|pixel| pixel.r.max(pixel.g).max(pixel.b))
            .max()
            .unwrap_or(0)
    }

    /// The window as it is drawn now, popups included, by Slint's software renderer.
    fn pixels(&self) -> SharedPixelBuffer<Rgba8Pixel> {
        self.settle();
        self.ui()
            .window()
            .take_snapshot()
            .expect("the software window draws")
    }
}
