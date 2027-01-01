//! The camera's distance math for a bounding radius that is zero, negative or NaN.

use super::{
    FreeBand, RESET_POSE, StandardView, fit_distance_for_radius, fit_distance_for_view,
    framed_view, orbit_distance_bounds, orbit_distance_bounds_in, standard_view, zoom_step,
};

/// The smallest radius the distance math works with: the floor every degenerate radius
/// is clamped to (`camera.rs`, `.max(0.01)`).
const FLOOR: f64 = 0.01;

/// The radii that carry no size: zero, negative and not a number.
fn degenerate_radii() -> [f64; 3] {
    [0.0, -3.0, f64::NAN]
}

/// A bounding radius of zero, a negative one or NaN is clamped to the `0.01` floor, so
/// the zoom range and both fit distances are exactly those of the floor radius: finite,
/// positive, and a near end below the far end. Nothing is refused and nothing is NaN.
///
/// Fails when a degenerate radius gives a NaN, zero or infinite distance, or any answer that
/// differs from the floor radius's.
#[test]
fn a_zero_negative_or_nan_radius_is_clamped_to_the_floor_radius() {
    let (floor_near, floor_far) = orbit_distance_bounds(FLOOR);
    assert!(floor_near.is_finite() && floor_near > 0.0 && floor_near < floor_far);
    for radius in degenerate_radii() {
        let (near, far) = orbit_distance_bounds(radius);
        assert_eq!(near.to_bits(), floor_near.to_bits(), "near end of {radius}");
        assert_eq!(far.to_bits(), floor_far.to_bits(), "far end of {radius}");
        assert_eq!(
            fit_distance_for_radius(radius).to_bits(),
            fit_distance_for_radius(FLOOR).to_bits(),
            "fit distance of {radius}"
        );
        for aspect in [0.5, 1.0, 2.0] {
            let fit = fit_distance_for_view(radius, aspect);
            assert!(
                fit.is_finite() && fit > 0.0,
                "fit of {radius} at {aspect}: {fit}"
            );
            assert_eq!(
                fit.to_bits(),
                fit_distance_for_view(FLOOR, aspect).to_bits(),
                "fit of {radius} at {aspect}"
            );
        }
    }
}

/// The band-aware range, the framing, the Fit pose and the wheel step stay finite and
/// inside the zoom range for a degenerate radius, so a camera never goes to NaN or zero
/// distance.
///
/// Fails when any of them returns a NaN or non-positive distance, or a zoom outside the range.
#[test]
fn the_framing_fit_and_zoom_of_a_degenerate_radius_stay_finite_and_in_range() {
    let band = FreeBand::new(800.0, 600.0, 40.0, 60.0);
    for radius in degenerate_radii() {
        for band in [FreeBand::FULL, band] {
            let (near, far) = orbit_distance_bounds_in(radius, band);
            assert!(near.is_finite() && far.is_finite() && 0.0 < near && near < far);
            let fit = standard_view(StandardView::Fit, RESET_POSE, radius, band);
            assert!(fit.pose.distance.is_finite() && fit.pose.distance >= near);
            assert!(fit.shift.is_some_and(f32::is_finite));
            for delta in [-1.0e6, 0.0, 1.0e6] {
                let zoomed = zoom_step(RESET_POSE.distance, delta, radius, band);
                assert!(
                    (near..=far).contains(&zoomed),
                    "zoom {delta} of radius {radius} gave {zoomed} outside {near}..={far}"
                );
            }
        }
        let (distance, shift) = framed_view(radius, 800.0, 600.0, 40.0, 60.0);
        assert!(distance.is_finite() && distance > 0.0 && shift.is_finite());
    }
}
