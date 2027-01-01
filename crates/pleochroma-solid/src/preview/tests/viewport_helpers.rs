//! Viewport helpers: camera steps, raster sizes, the contain fit, panel toggles and the
//! selection and replan helpers. Tests of what a frame carries are in `frame_geometry`.

use super::*;

#[test]
fn shared_outlines_are_stamped_onto_any_style_and_absent_ones_change_nothing() {
    use crate::preview::{Outlines, SharedOutlines};
    use std::sync::Mutex;

    let plain = WorkerMemory::default();
    let untouched = plain.display_style(false);
    assert!(
        untouched.provisional.is_empty(),
        "no shared handle: the request's own style"
    );

    let shared: SharedOutlines = Arc::new(Mutex::new(Outlines::default()));
    let memory = WorkerMemory::with_shared(Some(Arc::clone(&shared)), None);
    // A style a `Planned` request built from scratch: empty outlines.
    let empty = memory.display_style(false);
    assert!(empty.provisional.is_empty() && empty.moved.is_empty());

    *shared.lock().expect("lock") = Outlines {
        provisional: vec![3, 4],
        moved: vec![9],
        numbering: None,
    };
    let stamped = memory.display_style(false);
    assert_eq!(stamped.provisional, vec![3, 4]);
    assert_eq!(stamped.moved, vec![9]);
    // Cleared by the app: the very next draw drops them, whatever request it serves.
    *shared.lock().expect("lock") = Outlines::default();
    let cleared = memory.display_style(false);
    assert!(cleared.provisional.is_empty() && cleared.moved.is_empty());
}

/// The display scale factor the app publishes reaches the style of every frame; an unusable
/// one is not published and leaves the style's own.
///
/// Fails when the memory does not stamp the shared factor (the text would stay at scale 1 on a
/// high-density display) or stamps a zero or NaN.
#[test]
fn the_published_display_scale_is_stamped_onto_the_style() {
    use crate::preview::publish_display_scale;
    use std::sync::atomic::AtomicU32;

    let handle = Arc::new(AtomicU32::new(0));
    let memory = WorkerMemory::default().with_display_scale(Arc::clone(&handle));
    assert!(
        (memory.display_style(false).display_scale - 1.0).abs() < 1e-6,
        "nothing published: the style's own factor"
    );
    publish_display_scale(&handle, 1.5);
    assert!((memory.display_style(false).display_scale - 1.5).abs() < 1e-6);
    publish_display_scale(&handle, f32::NAN);
    publish_display_scale(&handle, 0.0);
    assert!(
        (memory.display_style(false).display_scale - 1.5).abs() < 1e-6,
        "an unusable factor is not published"
    );
    publish_display_scale(&handle, 2.0);
    assert!((memory.display_style(true).display_scale - 2.0).abs() < 1e-6);
    let plain = WorkerMemory::default();
    assert!((plain.display_style(false).display_scale - 1.0).abs() < 1e-6);
}

#[test]
fn orbit_step_uses_the_desktop_signs_factor_and_wrap() {
    let pose = CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw: 1.0,
        pitch: 0.5,
        distance: 3.0,
    };
    let moved = camera::orbit_step(pose, 10.0, -5.0);
    assert!((moved.yaw - 0.92).abs() < 1e-6);
    assert!((moved.pitch - 0.46).abs() < 1e-6);
    assert_eq!(moved.distance, 3.0);
    let over_the_pole = camera::orbit_step(CameraPose { pitch: 3.1, ..pose }, 0.0, 10.0);
    assert!(over_the_pole.pitch < 0.0, "pitch wraps into [-pi, pi)");
}

#[test]
fn zoom_step_moves_closer_on_scroll_up_and_clamps_to_the_mesh() {
    // A step is a fraction of the current distance: 100 px is 4 % of it.
    assert!(
        ((-2.4_f32).mul_add(
            0.96,
            camera::zoom_step(2.4, 100.0, 1.5, camera::FreeBand::FULL)
        ))
        .abs()
            < 1e-6
    );
    assert!(
        ((-2.4_f32).mul_add(
            1.04,
            camera::zoom_step(2.4, -100.0, 1.5, camera::FreeBand::FULL)
        ))
        .abs()
            < 1e-6
    );
    // The nearest allowed distance keeps the camera outside the bounding sphere.
    let (nearest, farthest) = camera::orbit_distance_bounds(1.5);
    let full = camera::FreeBand::FULL;
    assert!((camera::zoom_step(1.3, 1000.0, 1.5, full) - nearest).abs() < 1e-6);
    assert!(nearest > 1.5);
    assert!((camera::zoom_step(farthest - 0.1, -1000.0, 1.5, full) - farthest).abs() < 1e-5);
}

/// Every pose pill sets exactly its own pose, from a pose that has a roll, a pan and a tilt:
/// the five canonical angles keep the distance and clear roll and pan; Fit keeps the angle
/// and the roll, clears the pan and sets the fitted distance; Turn 90 turns the yaw a
/// quarter and keeps the rest but the roll.
///
/// Fails when a view sets another angle, keeps a pan or roll it should clear, or Fit moves
/// the angle.
#[test]
fn every_standard_view_sets_its_own_pose() {
    use std::f32::consts::FRAC_PI_2;
    let pose = CameraPose {
        roll: 0.3,
        pan: [0.2, -0.1],
        yaw: 0.6,
        pitch: 0.45,
        distance: 2.4,
    };
    let radius = 1.5;
    let view = |index: i32| camera::StandardView::from_index(index).expect("a known view");
    for (index, yaw, pitch) in [
        (0, 0.0, 0.0),
        (1, 0.0, FRAC_PI_2),
        (2, 0.0, -FRAC_PI_2),
        (3, -FRAC_PI_2, 0.0),
        (4, FRAC_PI_2, 0.0),
    ] {
        assert_eq!(
            camera::standard_view(view(index), pose, radius, camera::FreeBand::FULL).pose,
            CameraPose {
                roll: 0.0,
                pan: [0.0, 0.0],
                yaw,
                pitch,
                distance: 2.4,
            },
            "view {index}"
        );
    }

    let (min, max) = camera::orbit_distance_bounds(radius);
    let fit = camera::standard_view(view(5), pose, radius, camera::FreeBand::FULL).pose;
    assert_eq!(
        (fit.yaw, fit.pitch, fit.roll, fit.pan),
        (pose.yaw, pose.pitch, pose.roll, [0.0, 0.0]),
        "Fit keeps the angle and clears the pan"
    );
    assert!(fit.distance >= min && fit.distance <= max);
    assert!(
        (fit.distance - camera::fit_distance_for_view(radius, 1.0)).abs() < 1e-6,
        "Fit is the distance a sphere of the radius needs"
    );

    let turned = camera::standard_view(view(6), pose, radius, camera::FreeBand::FULL).pose;
    assert_eq!(
        (turned.pitch, turned.distance, turned.pan, turned.roll),
        (pose.pitch, pose.distance, pose.pan, 0.0)
    );
    // `wrap_angle` is `(yaw + pi).rem_euclid(tau) - pi`: three f32 roundings of values below
    // 8, each at most 2^-22 = 2 * EPSILON, so the result is within 6 * EPSILON of the plain
    // sum; 8 * EPSILON leaves room for the rounding of `FRAC_PI_2` itself.
    assert!((turned.yaw - (pose.yaw + FRAC_PI_2)).abs() <= 8.0 * f32::EPSILON);

    assert_eq!(
        camera::StandardView::from_index(99),
        None,
        "no view, not Front"
    );
    assert_eq!(camera::StandardView::from_index(-1), None);
}

/// A wrapped pitch lies in `[-pi, pi)`, a non-finite one stays as it is.
///
/// Fails when the wrap is half-open the other way (`pi` must become `-pi`) or turns NaN into
/// a number.
#[test]
fn wrap_pitch_wraps_into_the_half_open_range_and_leaves_non_finite_values() {
    use std::f32::consts::PI;
    assert_eq!(camera::wrap_pitch(PI), -PI);
    assert_eq!(camera::wrap_pitch(-PI), -PI);
    // 3.2 is past the pole by 3.2 - 2 pi; each of the three roundings is at most 2^-22.
    let wrapped = camera::wrap_pitch(3.2);
    assert!((wrapped - (3.2 - std::f32::consts::TAU)).abs() <= 8.0 * f32::EPSILON);
    assert!((camera::wrap_pitch(0.5) - 0.5).abs() <= 8.0 * f32::EPSILON);
    assert!(camera::wrap_pitch(f32::NAN).is_nan());
    assert_eq!(camera::wrap_pitch(f32::INFINITY), f32::INFINITY);
}

/// A radius of 0 or NaN is read as the smallest stone the range is built for, and a picture
/// that is not a positive finite aspect is read as square.
///
/// Fails when a degenerate radius gives a zero or NaN distance (a camera at the centre) or a
/// bad aspect changes the fit.
#[test]
fn degenerate_radii_and_aspects_fall_back_to_a_usable_distance() {
    let smallest = camera::fit_distance_for_radius(0.01).to_bits();
    for radius in [0.0, f64::NAN, -3.0] {
        assert_eq!(camera::fit_distance_for_radius(radius).to_bits(), smallest);
        let (min, max) = camera::orbit_distance_bounds(radius);
        assert!(min.is_finite() && min > 0.0 && max > min, "radius {radius}");
    }
    let square = camera::fit_distance_for_view(1.5, 1.0);
    for aspect in [f32::NAN, 0.0, -1.0, f32::INFINITY, 2.0] {
        assert_eq!(
            camera::fit_distance_for_view(1.5, aspect).to_bits(),
            square.to_bits(),
            "aspect {aspect}"
        );
    }
    assert!(
        camera::fit_distance_for_view(1.5, 0.5) > square,
        "a narrow picture needs more distance"
    );
}

const LIMITS: RasterLimits = RasterLimits {
    max_device_pixel_ratio: 1.5,
    min_edge: 64,
    max_edge: 960,
};

#[test]
fn raster_size_keeps_the_aspect_and_caps_the_longer_edge() {
    assert_eq!(
        view::raster_size_for_view(800.0, 600.0, 1.0, LIMITS),
        Some((800, 600))
    );
    assert_eq!(
        view::raster_size_for_view(400.0, 300.0, 2.0, LIMITS),
        Some((600, 450))
    );
    assert_eq!(
        view::raster_size_for_view(1600.0, 800.0, 1.0, LIMITS),
        Some((960, 480))
    );
    assert_eq!(
        view::raster_size_for_view(0.0, 0.0, 1.0, LIMITS),
        Some((64, 64))
    );
    assert_eq!(
        view::raster_size_for_view(300.0, 200.0, 0.5, LIMITS),
        Some((300, 200))
    );
}

#[test]
fn a_narrow_solid_view_is_drawn_at_the_minimum_aspect_and_a_wide_one_is_left_alone() {
    let four_thirds = 4.0 / 3.0;
    // 560 x 520 is narrower than 4:3: the height drops to 420 (560 / 4:3).
    assert_eq!(
        view::with_min_aspect((560, 520), four_thirds, 64),
        (560, 420)
    );
    // Tall: same width, a much shorter raster.
    assert_eq!(
        view::with_min_aspect((400, 800), four_thirds, 64),
        (400, 300)
    );
    // Already 4:3 or wider: untouched.
    assert_eq!(
        view::with_min_aspect((800, 600), four_thirds, 64),
        (800, 600)
    );
    assert_eq!(
        view::with_min_aspect((1000, 500), four_thirds, 64),
        (1000, 500)
    );
    // The minimum edge holds, and the height never grows: a minimum edge above the height
    // leaves the height as it is.
    assert_eq!(view::with_min_aspect((64, 900), four_thirds, 64), (64, 64));
    assert_eq!(
        view::with_min_aspect((100, 200), four_thirds, 300),
        (100, 200)
    );
    assert_eq!(view::with_min_aspect((100, 60), 0.0, 64), (100, 60));
}

#[test]
fn diagram_raster_grows_a_small_view_to_the_minimum_width_and_keeps_the_aspect() {
    let limits = RasterLimits {
        max_edge: 1600,
        ..LIMITS
    };
    // Already wide enough: exactly `raster_size_for_view`.
    assert_eq!(
        view::diagram_raster_size(1300.0, 700.0, 1.0, limits, 1200),
        view::raster_size_for_view(1300.0, 700.0, 1.0, limits)
    );
    // A narrow view is drawn 1200 wide, same aspect.
    assert_eq!(
        view::diagram_raster_size(600.0, 400.0, 1.0, limits, 1200),
        Some((1200, 800))
    );
    // A tall view hits the long-edge cap first: uniformly scaled down, aspect kept.
    let (w, h) = view::diagram_raster_size(390.0, 700.0, 1.0, limits, 1200).expect("sized");
    assert_eq!(h, 1600);
    assert!(
        (w as f32 / h as f32 - 390.0 / 700.0).abs() < 0.01,
        "{w}x{h}"
    );
    // A zero-size view still gets a valid (positive) raster.
    let (w, h) = view::diagram_raster_size(0.0, 0.0, 1.0, limits, 1200).expect("sized");
    assert!(w >= limits.min_edge && h >= limits.min_edge);
}

#[test]
fn contain_pixel_maps_through_the_letterbox() {
    // A 100x50 image in a 200x200 view: scale 2, drawn at y 50..150.
    assert_eq!(
        view::contain_pixel(0.0, 50.0, 200.0, 200.0, 100, 50),
        Some((0, 0))
    );
    assert_eq!(
        view::contain_pixel(199.0, 149.0, 200.0, 200.0, 100, 50),
        Some((99, 49))
    );
    assert_eq!(
        view::contain_pixel(100.0, 20.0, 200.0, 200.0, 100, 50),
        None
    );
    assert_eq!(
        view::contain_pixel(100.0, 150.0, 200.0, 200.0, 100, 50),
        None
    );
    assert_eq!(view::contain_pixel(10.0, 10.0, 0.0, 200.0, 100, 50), None);
    // Same aspect: a plain scale.
    assert_eq!(
        view::contain_pixel(30.0, 20.0, 400.0, 300.0, 800, 600),
        Some((60, 40))
    );
}

/// The web's pointer -> pick-frame conversion: the fractional, unclamped image position
/// under a logical pointer, through the same letterboxing `contain_pixel` uses.
#[test]
fn contain_fit_converts_the_pointer_to_the_pick_frame_through_the_letterbox() {
    // A 100x50 raster in a 200x200 view: scale 2, bars above and below (drawn y 50..150).
    let fit = view::contain_fit(200.0, 200.0, 100, 50).expect("a real view");
    assert_eq!((fit.offset_x, fit.offset_y, fit.scale), (0.0, 50.0, 2.0));
    assert_eq!(fit.to_image(0.0, 50.0), (0.0, 0.0));
    assert_eq!(fit.to_image(100.0, 100.0), (50.0, 25.0));
    assert_eq!(fit.to_image(200.0, 150.0), (100.0, 50.0));
    assert_eq!(fit.to_view(50.0, 25.0), (100.0, 100.0));
    // Fractional pixels survive (a handle drag is measured in sub-pixels).
    assert_eq!(fit.to_image(101.0, 101.0), (50.5, 25.5));
    // A pointer in a bar maps outside the raster instead of being clamped, so a drag
    // that leaves the image keeps its travel.
    assert_eq!(fit.to_image(100.0, 20.0), (50.0, -15.0));
    assert_eq!(fit.to_image(100.0, 190.0), (50.0, 70.0));
    // Empty views and images have no placement.
    assert_eq!(view::contain_fit(0.0, 200.0, 100, 50), None);
    assert_eq!(view::contain_fit(200.0, 200.0, 0, 50), None);
}

/// A grab radius in logical units is the same length in image pixels whatever the raster's
/// scale: a power-of-two scale divides exactly, and a length is the distance of two points.
///
/// Fails when `length_to_image` multiplies by the scale or ignores it.
#[test]
fn length_to_image_divides_by_the_scale() {
    let fit = view::contain_fit(200.0, 200.0, 100, 50).expect("a real view");
    assert_eq!(fit.scale, 2.0);
    assert_eq!(fit.length_to_image(10.0), 5.0);
    assert_eq!(fit.length_to_image(0.0), 0.0);
    let (ax, _) = fit.to_image(40.0, 100.0);
    let (bx, _) = fit.to_image(70.0, 100.0);
    assert_eq!(bx - ax, fit.length_to_image(30.0));
}

/// The conversion agrees with `contain_pixel`, and the two directions are exact inverses
/// within what f32 allows, for the awkward aspects a rounded raster gives.
///
/// The agreement is checked against placements the test makes itself: the centre of every
/// corner and middle pixel, placed in the view by `to_view`, resolves to that pixel, and a
/// point in a letterbox bar resolves to none. The round trip `to_image` then `to_view` does
/// one subtraction, one division and one fused multiply-add (three roundings of a value of at
/// most the view's longer edge `M`, each at most `M * EPSILON / 2`), so it is within
/// `2 * EPSILON * M`.
#[test]
fn contain_fit_agrees_with_contain_pixel_and_round_trips() {
    // (view size, raster size): a 1.5x display, an odd width, a capped long edge, and two
    // views with bars (beside a square raster, above and below a wide one).
    let cases = [
        ((811.3_f32, 519.7_f32), (1217_u32, 780_u32)),
        ((640.0, 360.0), (960, 540)),
        ((333.3, 900.1), (500, 1350)),
        ((1200.0, 500.0), (960, 400)),
        ((800.0, 400.0), (100, 100)),
        ((300.0, 500.0), (200, 50)),
    ];
    for ((view_w, view_h), (image_w, image_h)) in cases {
        let fit = view::contain_fit(view_w, view_h, image_w, image_h).expect("a real view");
        let tolerance = 2.0 * f32::EPSILON * view_w.max(view_h);
        for step_x in 0..=20 {
            for step_y in 0..=20 {
                let x = view_w * step_x as f32 / 20.0;
                let y = view_h * step_y as f32 / 20.0;
                let (px, py) = fit.to_image(x, y);
                let (back_x, back_y) = fit.to_view(px, py);
                assert!(
                    (back_x - x).abs() <= tolerance && (back_y - y).abs() <= tolerance,
                    "({x}, {y}) came back as ({back_x}, {back_y})"
                );
            }
        }
        for col in [0, image_w / 2, image_w - 1] {
            for row in [0, image_h / 2, image_h - 1] {
                let (x, y) = fit.to_view(col as f32 + 0.5, row as f32 + 0.5);
                assert_eq!(
                    view::contain_pixel(x, y, view_w, view_h, image_w, image_h),
                    Some((col, row)),
                    "the centre of pixel ({col}, {row}) in {view_w}x{view_h} for {image_w}x{image_h}"
                );
            }
        }
        if fit.offset_y > 1.0 {
            assert_eq!(
                view::contain_pixel(
                    view_w / 2.0,
                    fit.offset_y / 2.0,
                    view_w,
                    view_h,
                    image_w,
                    image_h
                ),
                None,
                "the bar above the image"
            );
        }
        if fit.offset_x > 1.0 {
            assert_eq!(
                view::contain_pixel(
                    fit.offset_x / 2.0,
                    view_h / 2.0,
                    view_w,
                    view_h,
                    image_w,
                    image_h
                ),
                None,
                "the bar beside the image"
            );
        }
    }
}

#[test]
fn a_double_click_enlarges_the_panel_under_the_pointer_and_toggles_back() {
    assert_eq!(
        view::toggle_enlarged_panel(None, Some(PanelKind::Pavilion)),
        Some(PanelKind::Pavilion)
    );
    assert_eq!(view::toggle_enlarged_panel(None, None), None);
    assert_eq!(
        view::toggle_enlarged_panel(Some(PanelKind::Pavilion), Some(PanelKind::Pavilion)),
        None
    );
    assert_eq!(
        view::toggle_enlarged_panel(Some(PanelKind::Profile), None),
        None
    );
    assert_eq!(view::panel_index_or_none(None), -1);
    assert_eq!(view::panel_index_or_none(Some(PanelKind::Pavilion)), 1);
    for panel in [PanelKind::Crown, PanelKind::Pavilion, PanelKind::Profile] {
        assert_eq!(panel_kind_from_index(view::panel_index(panel)), Some(panel));
    }
}

#[test]
fn step_selection_follows_the_desktop_rule() {
    assert_eq!(view::step_selection(None, 1, 5), Some(0));
    assert_eq!(view::step_selection(None, -1, 5), Some(4));
    assert_eq!(view::step_selection(Some(3), 10, 5), Some(4));
    assert_eq!(view::step_selection(Some(3), -10, 5), Some(0));
    assert_eq!(view::step_selection(Some(2), 1, 5), Some(3));
    assert_eq!(view::step_selection(Some(2), 1, 0), Some(2));
}

/// A selection past the end of a shortened list is first brought onto the last tier, then
/// moved: the list lost tiers since it was selected.
///
/// Fails when a stale index steps from beyond the list (the result would be out of range).
#[test]
fn step_selection_starts_from_the_last_tier_when_the_selection_is_past_the_end() {
    assert_eq!(view::step_selection(Some(9), 0, 5), Some(4));
    assert_eq!(view::step_selection(Some(9), 1, 5), Some(4));
    assert_eq!(view::step_selection(Some(9), -1, 5), Some(3));
    assert_eq!(view::step_selection(Some(usize::MAX), -2, 5), Some(2));
}

#[test]
fn facets_of_tiers_collects_every_facet_of_the_multi_selection() {
    let mut tables = crate::preview::FacetTables::default();
    tables.facet_tier = vec![None, Some(0), Some(1), Some(0), Some(2)];
    tables.facet_concave_tier = vec![None; 5];
    assert_eq!(
        view::facets_of_tiers(&tables, 3, &BTreeSet::from([0, 2])),
        vec![1, 3, 4]
    );
    assert_eq!(
        view::facets_of_tiers(&tables, 3, &BTreeSet::new()),
        Vec::<u32>::new()
    );
}

#[test]
fn dirty_tiers_names_edited_tiers_and_refuses_structural_edits() {
    let before = pin_design();
    let mut after = before.clone();
    after.tiers[2].angle_deg += 0.5;
    after.tiers[5].name = "Renamed".to_string();
    assert_eq!(
        view::dirty_tiers(&before, &after),
        Some(BTreeSet::from([2, 5]))
    );
    assert_eq!(view::dirty_tiers(&before, &before), Some(BTreeSet::new()));

    let mut added = before.clone();
    added.tiers.push(rbc_tier("Extra", 20.0, &[], 0.5));
    assert_eq!(view::dirty_tiers(&before, &added), None);
    let mut regeared = before.clone();
    regeared.meta.gear_teeth = 80;
    assert_eq!(view::dirty_tiers(&before, &regeared), None);
}

/// Every setting of the wheel forces a full solve, down to the sign of a zero reference
/// angle, and the sign of a zero tier angle (table against culet) is an edit of that tier.
///
/// Fails when a gear, index-offset, symmetry or mirror edit is read as a tier edit (the
/// masts would be chained over the wrong wheel), or a signed zero is not seen.
#[test]
fn dirty_tiers_sees_the_wheel_settings_and_a_signed_zero() {
    let before = pin_design();
    let full_solve_after = |edit: &dyn Fn(&mut Design)| {
        let mut after = before.clone();
        edit(&mut after);
        view::dirty_tiers(&before, &after)
    };
    assert_eq!(full_solve_after(&|d| d.meta.gear_index_offset = 0.25), None);
    assert_eq!(
        full_solve_after(&|d| d.meta.gear_index_offset = -0.0),
        None,
        "0.0 and -0.0 are different bits"
    );
    assert_eq!(full_solve_after(&|d| d.meta.symmetry_order = 4), None);
    assert_eq!(full_solve_after(&|d| d.meta.mirror = false), None);
    assert_eq!(full_solve_after(&|d| d.meta.gear_teeth = -96), None);
    let culet = before.tiers.len() - 1;
    assert!(before.tiers[culet].angle_deg.is_sign_negative());
    assert_eq!(
        full_solve_after(&|d| d.tiers[culet].angle_deg = 0.0),
        Some(BTreeSet::from([culet])),
        "the culet becoming a table is an edit of that tier"
    );
}

#[test]
fn a_pinned_design_plans_without_the_solver_and_a_free_tier_does_not() {
    let mut design = pin_design();
    assert!(view::plans_without_solver(&design));
    design.tiers[3].constraint = MeetConstraint::MeetExisting;
    assert!(!view::plans_without_solver(&design));

    // A tier target keeps the tier at its `ScaleReference(0.0)` placeholder: it needs a solve.
    let mut targeted = pin_design();
    let id = targeted.tier_id_at(2).expect("tier 2 exists");
    targeted.tiers[2].constraint = MeetConstraint::ScaleReference(0.0);
    targeted
        .tier_targets
        .insert(id, pleochroma_cut_core::design::TierTarget::DepthMm(2.2));
    assert!(!view::plans_without_solver(&targeted));
    targeted.tier_targets.clear();
    assert!(view::plans_without_solver(&targeted));
}

#[test]
fn replan_basis_prefers_the_current_solve_then_the_cached_masts() {
    let design = pin_design();
    let solved = design.solve().expect("pinned");
    let masts = |basis: &ReplanBasis| match basis {
        ReplanBasis::Current { masts } => Some((
            masts.iter().map(|t| t.mast).collect::<Vec<_>>(),
            BTreeSet::new(),
        )),
        ReplanBasis::Chain { last_solved, dirty } => Some((
            last_solved.iter().map(|t| t.mast).collect::<Vec<_>>(),
            dirty.clone(),
        )),
        ReplanBasis::FullSolve => None,
    };
    let expected: Vec<f64> = solved.iter().map(|t| t.mast).collect();
    assert_eq!(
        masts(&view::replan_basis(&design, Some(&solved), None)),
        Some((expected.clone(), BTreeSet::new()))
    );
    let mut edited = design.clone();
    edited.tiers[1].angle_deg += 1.0;
    assert_eq!(
        masts(&view::replan_basis(&edited, None, Some((&design, &solved)))),
        Some((expected, BTreeSet::from([1])))
    );
    let mut shorter = design.clone();
    shorter.tiers.pop();
    assert!(
        matches!(
            view::replan_basis(&shorter, Some(&solved), Some((&design, &solved))),
            ReplanBasis::FullSolve
        ),
        "misaligned masts never chain"
    );
}
