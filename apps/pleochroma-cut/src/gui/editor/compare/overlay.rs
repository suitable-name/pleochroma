//! The overlay comparison's difference layer as the desktop's pixels.
//!
//! The layer itself is the editor crate's (`compare_view::overlay`). It is built and copied
//! into a [`Pixels`] on the solid worker (never on the UI thread; [`overlay_for_frame`]
//! only keeps or drops it) only while the Overlay layout is showing: the solid request carries
//! that demand, so the other layouts pay for neither the three full-image passes nor the copy.

use super::render::Pixels;

/// `overlay` (RGBA8, `size.0 * size.1 * 4` bytes) as pixels; `None` on a length
/// mismatch (never expected).
pub(super) fn overlay_pixels(overlay: &[u8], size: (u32, u32)) -> Option<Pixels> {
    let expected = (size.0 as usize) * (size.1 as usize) * 4;
    if size.0 == 0 || size.1 == 0 || overlay.len() != expected {
        return None;
    }
    let mut pixels = Pixels::new(size.0, size.1);
    pixels.make_mut_bytes().copy_from_slice(overlay);
    Some(pixels)
}

/// What a solid report's overlay contributes on screen: the worker's pixels iff the worker
/// produced a layer (`overlay` is `Some` only when the request asked for one) AND the report
/// describes the pair on screen (`fits`, `FrameBook::overlay_fits` of the editor crate) -- an
/// older report never shows (stale rejection).
#[must_use]
pub(super) fn overlay_for_frame(overlay: Option<Pixels>, fits: bool) -> Option<Pixels> {
    overlay.filter(|_| fits)
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    const SIZE: (u32, u32) = (3, 2);

    fn layer() -> Vec<u8> {
        (0..SIZE.0 * SIZE.1 * 4)
            .map(|value| u8::try_from(value % 251).expect("below 251 fits a byte"))
            .collect()
    }

    #[test]
    fn a_current_report_without_a_layer_yields_no_overlay() {
        assert!(overlay_for_frame(None, true).is_none());
    }

    #[test]
    fn a_current_report_with_a_layer_yields_its_pixels() {
        let built = overlay_pixels(&layer(), SIZE);
        let pixels = overlay_for_frame(built, true).expect("current layer");
        assert_eq!((pixels.width(), pixels.height()), SIZE);
        assert_eq!(pixels.as_bytes(), layer().as_slice());
    }

    #[test]
    fn a_stale_report_yields_no_overlay_either_way() {
        assert!(overlay_for_frame(overlay_pixels(&layer(), SIZE), false).is_none());
        assert!(overlay_for_frame(None, false).is_none());
    }

    #[test]
    fn a_layer_of_the_wrong_length_yields_no_overlay() {
        assert!(overlay_for_frame(overlay_pixels(&[0; 5], SIZE), true).is_none());
    }
}
