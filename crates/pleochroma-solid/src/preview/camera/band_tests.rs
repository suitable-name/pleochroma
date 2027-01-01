//! The band-aware camera: the pose pills, the zoom range and the Fit framing.

use super::{
    CameraPose, FRAC_PI_2, Framing, FreeBand, StandardView, fit_distance_for_view, framed_view,
    orbit_distance_bounds, orbit_distance_bounds_in, standard_view, zoom_step,
};

/// The stone's outline as `(top, bottom)` pixels from the picture's top, for the camera at
/// `distance` with the stone `shift` half-heights below the centre.
fn outline_rows(radius: f32, distance: f32, shift: f32, height: f32) -> (f32, f32) {
    let tan_half = (pleochroma::optics::raytracer::DEFAULT_FOV_DEG.to_radians() * 0.5).tan();
    // A sphere at `distance` spans `r / sqrt(d^2 - r^2)` of the view's tangent.
    let outline = radius / distance.mul_add(distance, -radius * radius).sqrt();
    let half = outline / tan_half * height * 0.5;
    let centre = (height * 0.5) * (1.0 + shift);
    (centre - half, centre + half)
}

const POSE: CameraPose = CameraPose {
    roll: 0.3,
    pan: [0.2, -0.1],
    yaw: 0.6,
    pitch: 0.45,
    distance: 2.4,
};

/// Every kind the desktop's pose pills send (0..=6) gives its own pose through the one
/// function, and any other index names no view.
///
/// Fails when a kind sets another angle, keeps a roll or pan it should clear, or an unknown
/// index maps to a view (the old desktop fell back to Front).
#[test]
fn standard_views_match_the_desktop_pose_pills() {
    let radius = 1.5;
    let full = FreeBand::FULL;
    let pose_of = |index: i32| {
        let view = StandardView::from_index(index).expect("a known view");
        standard_view(view, POSE, radius, full)
    };
    let cleared = |yaw: f32, pitch: f32| CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw,
        pitch,
        distance: POSE.distance,
    };
    for (index, yaw, pitch) in [
        (0, 0.0, 0.0),
        (1, 0.0, FRAC_PI_2),
        (2, 0.0, -FRAC_PI_2),
        (3, -FRAC_PI_2, 0.0),
        (4, FRAC_PI_2, 0.0),
    ] {
        let result = pose_of(index);
        assert_eq!(result.pose, cleared(yaw, pitch), "kind {index}");
        assert_eq!(result.shift, None, "kind {index} has no framing shift");
    }
    // Fit: the angle and the roll stay, the pan clears, the distance is the framed one.
    let fit = pose_of(5);
    let framing = Framing::of(radius, full);
    assert_eq!(
        fit.pose,
        CameraPose {
            pan: [0.0, 0.0],
            distance: framing.distance,
            ..POSE
        }
    );
    assert_eq!(fit.shift, Some(framing.shift));
    // Turn 90: the yaw turns a quarter, the roll clears, the rest stays.
    let turned = pose_of(6);
    assert_eq!(turned.shift, None);
    assert_eq!(
        (
            turned.pose.pitch,
            turned.pose.distance,
            turned.pose.pan,
            turned.pose.roll
        ),
        (POSE.pitch, POSE.distance, POSE.pan, 0.0)
    );
    assert!((turned.pose.yaw - (POSE.yaw + FRAC_PI_2)).abs() <= 8.0 * f32::EPSILON);
    // No other index names a view.
    assert_eq!(StandardView::from_index(7), None);
    assert_eq!(StandardView::from_index(-1), None);
}

/// A full-picture band gives exactly the plain zoom range.
///
/// Fails when the band-aware range moves either end for a picture nothing covers.
#[test]
fn a_full_band_gives_exactly_the_plain_bounds() {
    for radius in [0.4, 1.5, 6.0] {
        assert_eq!(
            orbit_distance_bounds_in(radius, FreeBand::FULL),
            orbit_distance_bounds(radius)
        );
    }
}

/// The wheel reaches the banded Fit at its far end, and past it by the plain range's headroom.
///
/// Fails when the band's fit lies beyond the wheel's far end (the first tick would snap the
/// stone closer) or the range stops being the plain one for a wide uncovered picture.
#[test]
fn the_wheel_reaches_the_banded_fit_and_zooms_past_it() {
    let radius = 1.5;
    let (min, max) = orbit_distance_bounds(radius);
    // Nothing over a wide picture: the plain range.
    let (plain_min, plain_max) =
        orbit_distance_bounds_in(radius, FreeBand::new(1000.0, 650.0, 0.0, 0.0));
    assert!((plain_min - min).abs() < 1e-6 && (plain_max - max).abs() < 1e-4);
    // A banner, the figures card and the scrubber leave a band of 0.45: Fit lies past the
    // plain far end, and the wheel's far end lies past Fit by the plain range's headroom.
    let band = FreeBand::new(1000.0, 650.0, 300.0, 57.0);
    let (fit, _) = framed_view(radius, band.width, band.height, band.top, band.bottom);
    assert!(
        fit > max,
        "the band's fit is past the plain range: {fit} vs {max}"
    );
    let (banded_min, far) = orbit_distance_bounds_in(radius, band);
    assert!((banded_min - min).abs() < 1e-6);
    let headroom = max / fit_distance_for_view(radius, 1.0);
    assert!(
        fit.mul_add(-headroom, far).abs() < 1e-4,
        "{far} vs {fit} * {headroom}"
    );
    // The zoom itself reaches exactly both ends.
    assert!((zoom_step(1.0, 1.0e6, radius, band) - banded_min).abs() < 1e-6);
    assert!((zoom_step(far - 0.1, -1.0e6, radius, band) - far).abs() < 1e-5);
}

/// Fit with a band is the old desktop framing: the distance and shift the formula gave.
///
/// Fails when `standard_view` Fit stops using the band's fit distance, keeps the pan or drops
/// the shift.
#[test]
fn fit_with_a_band_equals_the_old_framing() {
    let radius = 1.5;
    let (width, height, top, bottom) = (1000.0_f32, 650.0_f32, 262.0_f32, 54.0_f32);
    let (min, _) = orbit_distance_bounds(radius);
    // The old `Framing::of`: the band's aspect, floored at the near end, shifted by the cover
    // difference.
    let band_height = height - top - bottom;
    let old_distance = fit_distance_for_view(radius, width.min(band_height) / height).max(min);
    let old_shift = (top - bottom) / height;
    let fit = standard_view(
        StandardView::Fit,
        POSE,
        radius,
        FreeBand::new(width, height, top, bottom),
    );
    assert!((fit.pose.distance - old_distance).abs() < 1e-6);
    assert!((fit.shift.expect("Fit frames") - old_shift).abs() < 1e-6);
    assert_eq!(fit.pose.pan, [0.0, 0.0]);
    assert_eq!(
        (fit.pose.yaw, fit.pose.pitch, fit.pose.roll),
        (POSE.yaw, POSE.pitch, POSE.roll)
    );
}

#[test]
fn the_stone_is_framed_in_the_band_the_overlays_leave_free() {
    let (width, height) = (1000.0, 650.0);
    let radius = 1.5_f32;
    let wide = f64::from(radius);
    let (min, _) = orbit_distance_bounds(wide);
    // Nothing over the picture: the whole-picture distance, centred.
    let (whole, centred) = framed_view(wide, width, height, 0.0, 0.0);
    assert!(
        (whole - fit_distance_for_view(wide, width / height).max(min)).abs() < 1e-6,
        "no covers keep the old distance"
    );
    assert!(centred.abs() < 1e-9);
    // A banner and a figures bar over the top, the scrubber under: the stone moves back and
    // down, and its whole outline lies in the free band.
    let (top, bottom) = (262.0, 54.0);
    let (distance, shift) = framed_view(wide, width, height, top, bottom);
    assert!(distance > whole, "the band is smaller than the picture");
    assert!((shift - (top - bottom) / height).abs() < 1e-6);
    assert!(shift > 0.0, "the stone moves down");
    let (first, last) = outline_rows(radius, distance, shift, height);
    assert!(
        first >= top - 0.5,
        "the stone's top clears the covers: {first}"
    );
    assert!(
        last <= height - bottom + 0.5,
        "the stone's bottom clears the scrubber: {last}"
    );
    // A top cover alone moves the stone down and back by its own share.
    let (top_only, top_shift) = framed_view(wide, width, height, top, 0.0);
    assert!(top_only > whole);
    assert!((top_shift - top / height).abs() < 1e-6);
    let (first, last) = outline_rows(radius, top_only, top_shift, height);
    assert!(first >= top - 0.5 && last <= height + 0.5);
}

#[test]
fn a_tiny_band_frames_the_whole_picture() {
    let (radius, width, height) = (1.5, 800.0, 600.0);
    let whole = framed_view(radius, width, height, 0.0, 0.0);
    // Covers that leave under 40 % of the height free.
    assert_eq!(framed_view(radius, width, height, 300.0, 100.0), whole);
    // Covers that exceed the picture, and inputs that are not numbers.
    assert_eq!(framed_view(radius, width, height, 900.0, 900.0), whole);
    assert_eq!(framed_view(radius, width, height, f32::NAN, 0.0), whole);
    assert_eq!(
        framed_view(radius, width, height, 0.0, f32::INFINITY),
        whole
    );
    // An unsized picture counts as square, centred.
    let (distance, shift) = framed_view(radius, 0.0, 0.0, 10.0, 10.0);
    assert!((distance - fit_distance_for_view(radius, 1.0)).abs() < 1e-6);
    assert!(shift.abs() < 1e-9);
}
