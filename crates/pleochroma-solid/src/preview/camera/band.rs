//! The band-aware part of the orbit camera: how a stone is framed in the part of the picture
//! the overlays leave free, and the zoom range that follows from it.
//!
//! An app with toolbars, banners or a figures card lying over its picture hands the crate a
//! [`FreeBand`]; an app whose picture is not covered passes [`FreeBand::FULL`] and gets the
//! plain whole-picture framing and range.

use super::{fit_distance_for_view, orbit_distance_bounds};

/// A band narrower than this share of the picture's height is not worth framing into: the stone
/// would shrink to a dot, so [`framed_view`] frames the whole picture instead.
pub const MIN_BAND_FRACTION: f32 = 0.4;

/// The picture a stone is framed in: its size and how much of its top and bottom edge the
/// overlays cover. The four numbers share one unit (logical or physical pixels).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FreeBand {
    /// The picture's width.
    pub width: f32,
    /// The picture's height.
    pub height: f32,
    /// How much of the top the overlays cover.
    pub top: f32,
    /// How much of the bottom the overlays cover.
    pub bottom: f32,
}

impl FreeBand {
    /// A square picture with nothing covered: the whole-picture framing at aspect 1, which a
    /// picture at least as wide as tall (the web and mobile Solid views) gets as well.
    pub const FULL: Self = Self {
        width: 1.0,
        height: 1.0,
        top: 0.0,
        bottom: 0.0,
    };

    /// The picture `width x height` with `top` and `bottom` covered.
    #[must_use]
    pub const fn new(width: f32, height: f32, top: f32, bottom: f32) -> Self {
        Self {
            width,
            height,
            top,
            bottom,
        }
    }
}

/// How a stone is framed: the orbit distance and the vertical shift that centres it in the
/// part of the picture the overlays leave free.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Framing {
    /// The orbit distance.
    pub distance: f32,
    /// How far the stone sits below the picture's centre, in image half-heights; `0.0` for a
    /// stone centred in the whole picture. An app's own offset, never the cutter's pan.
    pub shift: f32,
}

impl Framing {
    /// The framing of a stone of `radius` in `band` ([`framed_view`]).
    #[must_use]
    pub fn of(radius: f64, band: FreeBand) -> Self {
        let (distance, shift) = framed_view(radius, band.width, band.height, band.top, band.bottom);
        Self { distance, shift }
    }
}

/// `width / height`, or `1.0` before the picture has a size.
fn ratio(width: f32, height: f32) -> f32 {
    if width > 0.0 && height > 0.0 {
        width / height
    } else {
        1.0
    }
}

/// The distance and the shift that fit a stone of `radius` into a `width x height` picture whose
/// top `top` and bottom `bottom` (the same unit) are covered by overlays.
///
/// The stone is fitted into the free band `width x (height - top - bottom)` and centred in it.
/// The camera's field of view spans the whole picture height, so a band of `b` pixels sees
/// `b / height` of it: [`fit_distance_for_view`] gets the aspect `min(width, b) / height`, which
/// is the picture's own `min(aspect, 1)` when nothing is covered. The shift, in image
/// half-heights, is how far the band's centre lies below the picture's: `(top - bottom) /
/// height`.
///
/// A band under [`MIN_BAND_FRACTION`] of the height (a tiny window), a size that is not positive
/// and inputs that are not finite fall back to the whole picture with no shift.
#[must_use]
pub fn framed_view(radius: f64, width: f32, height: f32, top: f32, bottom: f32) -> (f32, f32) {
    let (min, _) = orbit_distance_bounds(radius);
    let whole = || {
        (
            fit_distance_for_view(radius, ratio(width, height)).max(min),
            0.0,
        )
    };
    let finite = [width, height, top, bottom].iter().all(|v| v.is_finite());
    if !finite || width <= 0.0 || height <= 0.0 {
        return whole();
    }
    let (top, bottom) = (top.max(0.0), bottom.max(0.0));
    let band = height - top - bottom;
    if band < MIN_BAND_FRACTION * height {
        return whole();
    }
    // Not clamped to the far end: a very tall band needs the stone further out than the zoom
    // range allows, and clamping would crop it again.
    let distance = fit_distance_for_view(radius, width.min(band) / height).max(min);
    (distance, (top - bottom) / height)
}

/// The orbit camera's zoom range for a stone of `radius` in `band`.
///
/// [`orbit_distance_bounds`], with the far end moved out where the Fit framing of the picture
/// needs it. Overlays that leave a small band put Fit further out than the plain range allows
/// ([`framed_view`] does not clamp it), and a zoom clamped to the plain range would snap the
/// fitted stone closer on its first step and could never zoom back out to Fit. The far end keeps
/// the plain range's headroom past the whole-picture fit, past the band's fit. A
/// [`FreeBand::FULL`] picture gives exactly [`orbit_distance_bounds`].
#[must_use]
pub fn orbit_distance_bounds_in(radius: f64, band: FreeBand) -> (f32, f32) {
    let (min, max) = orbit_distance_bounds(radius);
    if band == FreeBand::FULL {
        return (min, max);
    }
    let headroom = max / fit_distance_for_view(radius, 1.0);
    (min, max.max(Framing::of(radius, band).distance * headroom))
}
