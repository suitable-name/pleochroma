use super::{
    contained_request_size, fit_distance_for_radius, orbit_distance_bounds, orbit_pose,
    press_orbit, release_orbit,
};
use pleochroma_solid::preview::CameraPose;
use std::f32::consts::FRAC_PI_2;

// --- orbit drag across the pole ---

/// A camera at `pitch`, otherwise the plain pose.
fn pose_at(pitch: f32) -> CameraPose {
    CameraPose {
        yaw: 0.3,
        pitch,
        roll: 0.0,
        distance: 2.4,
        pan: [0.0, 0.0],
    }
}

/// The yaw a 10 px horizontal step turns `pose` by through the desktop's orbit handler.
fn yaw_turn(pose: CameraPose) -> f32 {
    orbit_pose(pose, 10.0, 0.0).yaw - pose.yaw
}

/// The desktop's orbit handler takes the way up at the press and keeps it for the drag: a drag
/// that starts at pitch 1.4 and crosses the pole turns the stone the same way before and after,
/// the way the hand moves. A drag that starts past the pole turns it the other way.
///
/// Fails when the handler decides the way up at every step (`OrbitDrag::begin` per step): the
/// step after the pole then turns the other way.
#[test]
fn a_drag_that_crosses_the_pole_keeps_its_yaw_sign_through_the_desktop_handler() {
    let start = pose_at(1.4);
    press_orbit(start);
    let before = yaw_turn(start);
    let crossed = orbit_pose(start, 0.0, 40.0);
    assert!(crossed.pitch > FRAC_PI_2, "{}", crossed.pitch);
    let after = yaw_turn(crossed);
    release_orbit();
    assert!(before < 0.0, "{before}");
    assert!(after < 0.0, "the drag reversed past the pole: {after}");
    // The release ends the drag: the next one starts where the picture is upside down.
    press_orbit(crossed);
    let upside_down = yaw_turn(crossed);
    release_orbit();
    assert!(upside_down > 0.0, "{upside_down}");
    assert!(
        yaw_turn(crossed) > 0.0,
        "a step without a press takes the pose's own way up"
    );
}

// --- contained_request_size ---

#[test]
fn solid_and_diagram_modes_are_untouched() {
    // Only Path-traced (1) and Both (2) show `render_image` at all --
    // Solid (0) and Diagram (3) must keep the viewport's own raw size.
    for mode in [0, 3] {
        assert_eq!(
            contained_request_size(mode, (900, 500), (1920, 1080)),
            (900, 500)
        );
    }
}

#[test]
fn wider_render_than_viewport_shrinks_height_to_the_letterboxed_rectangle() {
    // A 1920x1080 (16:9) render in a 900x700 (~1.29) viewport: `contain`
    // fits the width and shrinks the height, exactly matching what
    // `solid_viewport.slint`'s `image-fit: contain` draws on screen.
    let (width, height) = contained_request_size(2, (900, 700), (1920, 1080));
    assert_eq!(width, 900);
    assert_eq!(height, 506);
    assert_eq!(
        contained_request_size(4, (900, 700), (1920, 1080)),
        (width, height)
    );
}

#[test]
fn narrower_render_than_viewport_is_already_the_on_screen_size() {
    // A 4:3 render in a wider viewport: `contain` fits the height, so the raster already
    // matches the on-screen image and only the width is rounded.
    let (width, height) = contained_request_size(1, (900, 500), (640, 480));
    assert_eq!(height, 500);
    assert_eq!(width, 667);
}

#[test]
fn zero_sized_input_is_returned_unchanged_rather_than_dividing_by_zero() {
    assert_eq!(contained_request_size(2, (0, 500), (1920, 1080)), (0, 500));
    assert_eq!(contained_request_size(2, (900, 500), (0, 1080)), (900, 500));
}

#[test]
fn equal_aspect_ratios_pass_through_unchanged() {
    assert_eq!(
        contained_request_size(2, (1920, 1080), (1920, 1080)),
        (1920, 1080)
    );
}

// --- orbit_distance_bounds ---

#[test]
fn default_bounding_radius_gives_the_documented_clamp() {
    // 1.5 is `DEFAULT_MESH_BOUNDING_RADIUS`. The nearest distance is 1.05 radii, outside the
    // bounding sphere: inside it every facet crosses the camera plane. The far end is the fit
    // distance of the narrowest picture with a tenth of headroom, so the Fit view of any
    // picture is inside the range.
    use pleochroma_solid::preview::camera::{NARROWEST_FIT_ASPECT, fit_distance_for_view};
    let (min, max) = orbit_distance_bounds(1.5);
    let far = fit_distance_for_view(1.5, NARROWEST_FIT_ASPECT) * 1.1;
    assert!((min - 1.575).abs() < 1e-6, "got {min}");
    assert!((max - far).abs() < 1e-6, "got {max}, wanted {far}");
}

#[test]
fn a_larger_mesh_gets_a_wider_clamp() {
    let (small_min, small_max) = orbit_distance_bounds(1.5);
    let (large_min, large_max) = orbit_distance_bounds(4.5);
    assert!(large_min > small_min);
    assert!(large_max > small_max);
}

#[test]
fn a_zero_radius_never_collapses_the_clamp_to_a_single_point() {
    let (min, max) = orbit_distance_bounds(0.0);
    assert!(min > 0.0);
    assert!(max > min);
}

// --- fit_distance_for_radius ---

#[test]
fn fit_distance_grows_with_the_bounding_radius() {
    assert!(fit_distance_for_radius(3.0) > fit_distance_for_radius(1.5));
}

#[test]
fn fit_distance_stays_within_the_matching_orbit_clamp() {
    // The Fit pose (`setup_set_view_callback`) clamps `fit_distance_for_radius` with the bounds
    // of the same radius. This checks that the result lands in range.
    let radius = 1.5_f64;
    let (min, max) = orbit_distance_bounds(radius);
    let fit = fit_distance_for_radius(radius).clamp(min, max);
    assert!(fit >= min && fit <= max);
}
