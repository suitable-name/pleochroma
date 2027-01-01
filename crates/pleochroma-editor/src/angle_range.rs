//! The default angle span an editor range control starts with.
//!
//! Both Optimize's angle ranges and the Sweep dialog's range begin five degrees either
//! side of the tier's current angle, kept between half a degree and 89.5 degrees from
//! flat and never losing the current angle. One rule serves both so the two controls agree
//! on every angle.

use pleochroma_cut_core::design::snap_noise;

/// How far either side of its current angle a range starts out, in degrees.
pub const DEFAULT_HALF_SPAN_DEG: f64 = 5.0;

/// The flattest magnitude a default span reaches unless the current angle lies below it,
/// in degrees from flat.
const FLATTEST_SPAN_DEG: f64 = 0.5;

/// The steepest magnitude a default span reaches, in degrees from flat: the 89.5 degrees
/// the optimizer never passes.
const STEEPEST_SPAN_DEG: f64 = 89.5;

/// The default span for a tier at `angle_deg`, as `(low, high)` magnitudes, flattest
/// first.
///
/// Five degrees either side of the current magnitude, kept between 0.5 and 89.5 degrees
/// from flat, always holding the current magnitude, with float noise snapped off. The side
/// of the girdle comes from the tier, not from the sign, so `-41` and `41` both give
/// `(36, 46)`.
#[must_use]
pub fn default_angle_span(angle_deg: f64) -> (f64, f64) {
    let magnitude = angle_deg.abs();
    let low = magnitude.min(snap_noise(
        (magnitude - DEFAULT_HALF_SPAN_DEG).max(FLATTEST_SPAN_DEG),
    ));
    let high = magnitude.max(snap_noise(
        (magnitude + DEFAULT_HALF_SPAN_DEG).min(STEEPEST_SPAN_DEG),
    ));
    (low, high)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_span_snaps_float_noise() {
        // An angle one representable step above 40.3 is float noise: the span snaps to the
        // 1e-9 grid.
        let noisy = 40.3_f64.next_up();
        assert_ne!(noisy, 40.3);
        assert_eq!(default_angle_span(noisy), (35.3, 45.3));
        // A value within the 1e-12 snap tolerance of the grid snaps too.
        assert_eq!(default_angle_span(41.000_000_000_000_5), (36.0, 46.0));
    }

    #[test]
    fn one_span_rule_serves_optimize_and_the_sweep() {
        for angle in [-88.0, -41.0, 0.2, 2.0, 34.5, 41.0, 87.0] {
            let span = default_angle_span(angle);
            assert_eq!(crate::sweep::default_range(angle), span, "{angle}");
            let (min, max) = crate::optimize_view::default_range(angle);
            let low = min.abs().min(max.abs());
            let high = min.abs().max(max.abs());
            assert_eq!((low, high), span, "{angle}");
        }
    }
}
