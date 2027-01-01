//! The browser's interface scale, without Slint or the DOM.
//!
//! This is how the chosen scale turns into Slint's scale factor and the window's physical
//! size, and how it scales the rasters of the Solid and Diagram views. Slint's scale factor is
//! the browser's device pixel ratio times the chosen percentage over
//! 100 (the device ratio alone for Automatic, `0`). The window is sized in physical pixels
//! (the CSS viewport times the device ratio), so Slint lays out `CSS x 100 / percent` logical
//! pixels and the canvas fills the viewport.
//!
//! Rasters scale with the interface scale too, and only their device-pixel-ratio part is
//! capped at [`MAX_DEVICE_PIXEL_RATIO`].

use pleochroma::cast::{f64_to_f32, f64_to_u32};
use pleochroma_editor::preferences::normalize_ui_scale_percent;

/// The largest device pixel ratio applied to a raster: DPR is a quadratic cost multiplier.
pub const MAX_DEVICE_PIXEL_RATIO: f32 = 1.5;

/// Slint's scale factor for a device pixel ratio and an interface scale `percent`: the
/// device ratio times `percent / 100`, or the device ratio itself for Automatic (`0`).
///
/// A percentage that is not offered counts as Automatic.
#[must_use]
pub fn slint_scale_factor(device_ratio: f64, percent: u16) -> f32 {
    let percent = normalize_ui_scale_percent(i64::from(percent));
    let ratio = if percent == 0 {
        device_ratio
    } else {
        device_ratio * f64::from(percent) / 100.0
    };
    f64_to_f32(ratio)
}

/// The browser viewport in physical pixels: each CSS edge times `device_ratio`, rounded to
/// the nearest pixel and never below `1`.
#[must_use]
pub fn physical_viewport(css: (f64, f64), device_ratio: f64) -> (u32, u32) {
    (
        physical_edge(css.0, device_ratio),
        physical_edge(css.1, device_ratio),
    )
}

/// One edge of [`physical_viewport`]: `css * device_ratio` rounded to the nearest pixel and
/// clamped to at least `1`.
#[must_use]
fn physical_edge(css: f64, device_ratio: f64) -> u32 {
    let scaled = (css.max(0.0) * device_ratio.max(0.0)).round();
    f64_to_u32(scaled).max(1)
}

/// The raster pixels per Slint logical pixel for a window scale factor `scale_factor` and an
/// interface ratio `ui_ratio`.
///
/// It is the interface scale times the device ratio (recovered from
/// `scale_factor / ui_ratio`), clamped to `1.0..=MAX_DEVICE_PIXEL_RATIO`.
///
/// `ui_ratio` is `1.0` for Automatic and the chosen percentage over 100 otherwise, so a
/// large interface scale keeps the raster sharp while only the device ratio is capped.
#[must_use]
pub fn raster_ratio(scale_factor: f32, ui_ratio: f32) -> f32 {
    ui_ratio * (scale_factor / ui_ratio).clamp(1.0, MAX_DEVICE_PIXEL_RATIO)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_slint_scale_factor_is_the_device_ratio_times_the_chosen_percentage() {
        assert_eq!(slint_scale_factor(1.5, 0), 1.5);
        assert_eq!(slint_scale_factor(1.0, 200), 2.0);
        assert_eq!(slint_scale_factor(1.5, 100), 1.5);
        assert_eq!(slint_scale_factor(1.0, 125), 1.25);
        assert_eq!(slint_scale_factor(1.0, 75), 0.75);
    }

    #[test]
    fn an_unknown_scale_is_automatic_in_the_slint_scale_factor() {
        assert_eq!(slint_scale_factor(1.5, 133), 1.5);
        assert_eq!(slint_scale_factor(1.5, 0), slint_scale_factor(1.5, 100));
    }

    #[test]
    fn the_physical_viewport_multiplies_the_css_size_by_the_device_ratio() {
        assert_eq!(physical_viewport((1000.0, 600.0), 1.25), (1250, 750));
        assert_eq!(physical_viewport((0.0, 0.0), 2.0), (1, 1));
        assert_eq!(physical_viewport((333.3, 200.4), 1.5), (500, 301));
    }

    #[test]
    fn a_large_scale_keeps_the_raster_sharp() {
        assert_eq!(raster_ratio(2.0, 2.0), 2.0);
        assert_eq!(raster_ratio(3.0, 2.0), 3.0);
    }

    #[test]
    fn the_raster_ratio_caps_only_the_device_ratio() {
        assert_eq!(raster_ratio(3.0, 1.0), 1.5);
        assert_eq!(raster_ratio(2.0, 1.0), 1.5);
        assert_eq!(raster_ratio(1.0, 1.0), 1.0);
        assert_eq!(raster_ratio(0.75, 0.75), 0.75);
    }
}
