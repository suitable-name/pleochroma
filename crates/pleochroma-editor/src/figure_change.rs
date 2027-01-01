//! The crate's one table of noise bands: how large a change of a figure must be to count.
//!
//! A change at or below its band reads "same" or "about the same". The compare window, live
//! strip, sweeps, trials table, path cards and Optimize result share the bands. The limits on
//! the figures themselves are in [`crate::figure_limits`].
//!
//! The crate's one signed change text, [`signed`], lives here too, so the compare window, the
//! path cards and the live strip print a change with the same minus sign.
//!
//! # Where a band comes from
//!
//! For each displayed figure, use the largest applicable twice-P95 of paired ordinary and
//! half-cell-shifted readings of the same stone, rounded upward to the display step. P95 is
//! the sorted sample at one-based rank `ceil(0.95 * n)`. The table-up ratings use Standard light at
//! grid 48. Tilt uses the complete Standard grid-48 readings for the six displayed mean
//! ranges, including reuse of a complete profile, and Windowing at the fixed 5, 10, 15 and
//! 20 degree tilts. Pattern combines the Standard grid-64 rock stack with rated grid-48
//! Contrast. The Optimize rows round each endpoint to whole points before differencing.
//! Standard grid 24 is for screening, and Tent, Sun and estimated-pose comparisons are
//! diagnostic. Shape and yield come from the solid. The input columns are documented in
//! `apps/pleochroma-cli/docs/calibration-inputs.md`.

#[cfg(test)]
mod tests;

/// Brilliance changes up to this many percentage points read "about the same".
pub const BRILLIANCE_NOISE_POINTS: f64 = 6.0;

/// Windowing changes up to this many percentage points read "about the same".
pub const WINDOWING_NOISE_POINTS: f64 = 6.0;

/// Extinction changes up to this many percentage points read "about the same".
pub const EXTINCTION_NOISE_POINTS: f64 = 7.2;

/// Scintillation changes up to this many percentage points read "about the same".
///
/// Scintillation is the mean change in lightness of a spot of the face while the stone is rocked
/// by 3 degrees.
pub const SCINTILLATION_NOISE_POINTS: f64 = 5.3;

/// Contrast changes up to this many points (on its 0 to 100 scale) read "about the same".
pub const CONTRAST_NOISE_POINTS: f64 = 5.0;

/// A zone share (Red, Green, Blue or Dark) that moved by no more than this many percentage
/// points is left out of [`crate::metric_deltas::aset_change_text`].
pub const ASET_NOISE_POINTS: f64 = 6.8;

/// Fire changes up to this share of the "before" index read "about the same".
///
/// This is twice the measured P95 of the absolute difference divided by positive ordinary
/// Fire, rounded upward to a hundredth. Zero ordinary readings only inform the floor.
pub const FIRE_NOISE_RELATIVE: f64 = 0.46;

/// Fire changes up to this many Fire index units read "about the same".
///
/// This floor is twice the P95 of the absolute difference over all paired readings, rounded
/// upward to a tenth. A comparison uses the larger of the floor and the relative term. The
/// reported change is the plain difference.
pub const FIRE_NOISE_FLOOR: f64 = 3.3;

/// Changes of a displayed tilt mean or fixed-tilt Windowing reading up to this many
/// percentage points read "about the same".
///
/// The fixed 20 degree Windowing reading supplies the largest applicable P95.
pub const TILT_NOISE_POINTS: f64 = 2.6;

/// Changes of the yield up to this many percentage points read "about the same".
///
/// The yield is the carved stone's volume over the rough's: a ratio of two volumes, not a count
/// over the ray grid, so the jitter behind the bands above does not touch it. What does move
/// it between two evaluations of the same design is float noise in the carved volume, which is
/// far below a tenth of a point; 0.1 points leaves room for that and still reads as nothing a
/// cutter would weigh against a change in the cut.
pub const YIELD_NOISE_POINTS: f64 = 0.1;

/// Changes of a pattern figure up to this many points in its own display unit read
/// "about the same". The center light-mix reading supplies the largest applicable P95.
pub const PATTERN_NOISE_POINTS: f64 = 29.1;

/// How many rounded points a pattern row of the Optimize result (Contrast, the viewer's
/// reflection, the static area, the light mix) may move and still read "same".
pub const OPTIMIZE_PATTERN_ROW_NOISE_POINTS: f64 = 30.0;

/// Changes of a proportion (depth, table width, crown height) up to this many points read
/// "about the same".
///
/// A proportion is measured on the solid itself, so no ray grid enters it. The two-tenths
/// tolerance applies to the reported proportion of the stone's dimensions.
pub const SHAPE_NOISE_POINTS: f64 = 0.2;

/// The band of Fire when the "before" figure is `before`: [`FIRE_NOISE_RELATIVE`] of
/// it, at least [`FIRE_NOISE_FLOOR`].
#[must_use]
pub const fn fire_band(before: f64) -> f64 {
    let relative = FIRE_NOISE_RELATIVE * before;
    if relative > FIRE_NOISE_FLOOR {
        relative
    } else {
        FIRE_NOISE_FLOOR
    }
}

/// The tooltip of a figure that changed inside its noise band.
pub const SAME_TOOLTIP: &str = "Within the noise threshold, about the same.";

/// `value` with an explicit sign and `decimals` decimals, a true minus sign (U+2212) for a
/// negative one; a value that rounds to zero carries no sign.
#[must_use]
pub fn signed(value: f64, decimals: usize) -> String {
    let magnitude = format!("{:.decimals$}", value.abs());
    if magnitude.chars().all(|c| c == '0' || c == '.') {
        magnitude
    } else if value < 0.0 {
        format!("\u{2212}{magnitude}")
    } else {
        format!("+{magnitude}")
    }
}
