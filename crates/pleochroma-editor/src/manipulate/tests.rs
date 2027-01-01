//! Tests for the GUI-free direct-manipulation math.
//!
//! They cover projection round trips, the facet
//! frame's bit-exact normals, handle layout and hit-testing, drag values and snapping,
//! and slice planes.

use super::{
    test_support::{solved, tier},
    *,
};
use glam::Vec3;
use pleochroma::{
    geometry::{cuts::StandardGemCuts, meet_solver::MeetConstraint},
    optics::raytracer::Camera,
};
use pleochroma_cut_core::{Design, PreformSpec};

const SIZE: ScreenSize = ScreenSize::new(800.0, 600.0);

fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

/// The unit normals the plane builder (`StandardGemCuts::from_asc_schedule`, which the
/// facet map takes its planes from through `Design::planes_with_provenance`) gives a
/// one-tier design at `angle_deg` that lists `indices` on a `teeth` gear with gear index
/// `offset`, in index order. The handle frame mirrors this builder.
pub(super) fn drawn_normals(angle_deg: f64, indices: &[f64], offset: f64, teeth: u32) -> Vec<Vec3> {
    let gear = i32::try_from(teeth).expect("a gear count fits an i32");
    let sides = usize::try_from(teeth).expect("a gear count fits a usize");
    let mut design = Design::fresh(PreformSpec::cylinder(sides, 1.5, 1.0, 1.5), gear, 8, 1.54);
    design.tiers = vec![tier(
        "X",
        angle_deg,
        indices,
        MeetConstraint::ScaleReference(0.5),
    )];
    design.meta.gear_index_offset = offset;
    let schedule = design.to_asc_schedule_from_solved(&[solved(0.5)]);
    StandardGemCuts::from_asc_schedule(&schedule)
        .into_iter()
        .map(|plane| Vec3::from_array(plane.normal))
        .collect()
}

// --- projection ---

#[test]
fn project_then_unproject_round_trips_a_world_point() {
    let point = Vec3::new(0.3, 0.2, -0.1);
    // The last pose has pitch 1.9 rad, past the pole at pi / 2.
    for (yaw, pitch) in [(0.0_f32, 0.0_f32), (0.6, 0.4), (0.3, 1.9)] {
        let camera = Camera::new(yaw, pitch, 3.0, 42.0).expect("a fixed pose is a valid camera");
        let screen = project(&camera, point, SIZE).expect("the point is in front of the camera");
        let ray = unproject(&camera, screen, SIZE);
        let miss = (point - ray.origin).cross(ray.dir).length();
        assert!(miss < 1e-4, "pose ({yaw}, {pitch}): ray misses by {miss}");
    }
}

#[test]
fn project_rejects_points_behind_the_camera_and_empty_frames() {
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    assert!(project(&camera, Vec3::new(0.0, 0.0, 10.0), SIZE).is_none());
    assert!(project(&camera, Vec3::ZERO, ScreenSize::new(0.0, 600.0)).is_none());
    let centre = project(&camera, Vec3::ZERO, SIZE).expect("origin is in view");
    assert!((centre.x - 400.0).abs() < 1e-3 && (centre.y - 300.0).abs() < 1e-3);
}

// --- facet frame ---

/// The frame's normal is bit for bit the one the plane builder
/// (`StandardGemCuts::from_asc_schedule`) builds from the same tier.
#[test]
fn facet_frame_normal_is_bit_identical_to_the_facet_map_construction() {
    for (angle, is_crown) in [(34.5, true), (-41.0, false)] {
        let t = tier("X", angle, &[0.0, 24.0], MeetConstraint::MeetExisting);
        let drawn = drawn_normals(angle, &[0.0, 24.0], 0.0, 96);
        for (idx, expected) in [0.0, 24.0].into_iter().zip(drawn) {
            let frame = FacetFrame::from_tier(&t, idx, 96, Vec3::ZERO);
            assert_eq!(
                bits(frame.normal),
                bits(expected),
                "angle {angle} idx {idx}"
            );
            assert_eq!(frame.is_crown(), is_crown);
        }
    }
}

/// A design with a gear index offset puts its facets at the azimuth the plane builder
/// computes for the index and the offset; the frame the 3D handles use must agree to the
/// bit, or they sit on another azimuth than the facet they edit. The offsets are `f64` as
/// the design stores them (2.3 and -0.7 are not exact in `f32`), and the sum also passes a
/// full turn (index 95 plus an offset of 1.5).
#[test]
fn facet_frame_with_an_index_offset_is_bit_identical_to_the_facet_map_construction() {
    for reference in [0.0_f64, 1.5, 3.0, -6.0, 2.3, -0.7] {
        for angle in [34.5_f64, -41.0] {
            let t = tier("X", angle, &[0.0, 12.0, 95.0], MeetConstraint::MeetExisting);
            let drawn = drawn_normals(angle, &[0.0, 12.0, 95.0], reference, 96);
            for (idx, expected) in [0.0, 12.0, 95.0].into_iter().zip(drawn) {
                let frame = FacetFrame::from_tier_with_offset(&t, idx, reference, 96, Vec3::ZERO);
                assert_eq!(
                    bits(frame.normal),
                    bits(expected),
                    "reference {reference} angle {angle} idx {idx}"
                );
            }
        }
    }
}

/// A fractional wheel position and a gear index offset go to the azimuth as the design
/// stores them, through the `StandardGemCuts::schedule_index_to_azimuth` call the plane
/// builder makes: the frame's normal is bit for bit the plane builder's for every index
/// and offset pair.
#[test]
fn facet_frame_normal_is_bit_identical_to_the_plane_builder_for_a_fractional_index_and_an_offset() {
    let indices = [0.0, 12.5, 37.3];
    for offset in [0.0_f64, 0.37] {
        for angle in [34.5_f64, -41.0] {
            let t = tier("X", angle, &indices, MeetConstraint::MeetExisting);
            let drawn = drawn_normals(angle, &indices, offset, 96);
            assert_eq!(drawn.len(), indices.len(), "one plane per index");
            for (idx, expected) in indices.into_iter().zip(drawn) {
                let frame = FacetFrame::from_tier_with_offset(&t, idx, offset, 96, Vec3::ZERO);
                assert_eq!(
                    bits(frame.normal),
                    bits(expected),
                    "offset {offset} angle {angle} idx {idx}"
                );
            }
        }
    }
}

/// The plain index builder ignores the index offset, so with a non-zero offset it lands
/// on a different azimuth, by exactly the offset's share of a turn.
#[test]
fn facet_frame_from_the_plain_index_misses_a_facet_by_the_index_offset() {
    let t = tier("X", 34.5, &[12.0], MeetConstraint::MeetExisting);
    let plain = FacetFrame::from_tier(&t, 12.0, 96, Vec3::ZERO);
    let shifted = FacetFrame::from_tier_with_offset(&t, 12.0, 3.0, 96, Vec3::ZERO);
    assert_ne!(bits(plain.normal), bits(shifted.normal));
    // Three of 96 teeth is 1/32 of a turn: 11.25 degrees around the stone.
    let azimuth = |v: Vec3| v.z.atan2(v.x).to_degrees();
    let turned = azimuth(shifted.normal) - azimuth(plain.normal);
    assert!((turned - 11.25).abs() < 1e-3, "turned by {turned} degrees");
    // Offset zero is the plain builder.
    let zero = FacetFrame::from_tier_with_offset(&t, 12.0, 0.0, 96, Vec3::ZERO);
    assert_eq!(bits(zero.normal), bits(plain.normal));
}

/// The tangents follow the same azimuth as the normal, so a drag along the index handle
/// still turns the normal the way the screen shows.
#[test]
fn facet_frame_tangents_follow_the_index_offset_too() {
    for reference in [0.0_f64, 1.5, 3.0] {
        let t = tier("X", 34.5, &[12.0], MeetConstraint::MeetExisting);
        let frame = FacetFrame::from_tier_with_offset(&t, 12.0, reference, 96, Vec3::ZERO);
        for tangent in [frame.tangent_theta(), frame.tangent_phi()] {
            assert!((tangent.length() - 1.0).abs() < 1e-5);
            assert!(
                tangent.dot(frame.normal).abs() < 1e-5,
                "reference {reference}"
            );
        }
    }
}

/// A tier with no index-wheel positions is placed by the facet map without the wheel at
/// all, so an index offset does not move it.
#[test]
fn facet_frame_of_an_indexless_tier_ignores_the_index_offset() {
    let t = tier("X", 34.5, &[], MeetConstraint::MeetExisting);
    let plain = FacetFrame::from_tier(&t, 0.0, 96, Vec3::ZERO);
    let with_reference = FacetFrame::from_tier_with_offset(&t, 0.0, 3.0, 96, Vec3::ZERO);
    assert_eq!(bits(with_reference.normal), bits(plain.normal));
    assert!(with_reference.is_indexless());
}

/// The plane builder (`raw_asc_planes`) places a tier with NO index-wheel positions at
/// `(0, +-cos t, sin t)` -- an exact zero `x`, not `cos(pi/2)`'s residue -- and the facet
/// map reports no wheel position for it; the frame must reproduce that normal, not the
/// index-0 normal.
#[test]
fn facet_frame_of_an_indexless_tier_matches_the_facet_map_special_case() {
    for (angle, sign) in [(34.5_f64, 1.0_f32), (-41.0, -1.0)] {
        let t = tier("X", angle, &[], MeetConstraint::MeetExisting);
        let frame = FacetFrame::from_tier(&t, 0.0, 96, Vec3::ZERO);
        let drawn = drawn_normals(angle, &[], 0.0, 96);
        assert_eq!(drawn.len(), 1, "angle {angle}: one plane without indices");
        assert_eq!(bits(frame.normal), bits(drawn[0]), "angle {angle}");
        let theta = pleochroma::cast::f64_to_f32(angle.abs()).to_radians();
        let expected = Vec3::new(0.0, sign * theta.cos(), theta.sin()).normalize();
        assert_eq!(bits(frame.normal), bits(expected), "angle {angle}");
        assert!(frame.is_indexless());
        assert!(frame.tangent_theta().dot(frame.normal).abs() < 1e-5);
        assert_eq!(bits(frame.tangent_phi()), bits(Vec3::new(-1.0, 0.0, 0.0)));
    }
    let t = tier("X", 34.5, &[0.0], MeetConstraint::MeetExisting);
    assert!(!FacetFrame::from_tier(&t, 0.0, 96, Vec3::ZERO).is_indexless());
}

#[test]
fn facet_frame_tangents_are_unit_and_orthogonal_to_the_normal() {
    for angle in [34.5, -41.0] {
        let t = tier("X", angle, &[6.0], MeetConstraint::MeetExisting);
        let frame = FacetFrame::from_tier(&t, 6.0, 96, Vec3::ZERO);
        for tangent in [frame.tangent_theta(), frame.tangent_phi()] {
            assert!((tangent.length() - 1.0).abs() < 1e-5);
            assert!(tangent.dot(frame.normal).abs() < 1e-5, "angle {angle}");
        }
        // The angle tangent really is d normal / d theta: a small step along it agrees
        // with the normal of a slightly steeper facet.
        let steeper = angle + 0.01_f64.copysign(angle);
        let stepped = drawn_normals(steeper, &[6.0], 0.0, 96);
        assert_eq!(stepped.len(), 1, "angle {angle}");
        let predicted = frame.normal + frame.tangent_theta() * 0.01_f32.to_radians();
        assert!((stepped[0] - predicted).length() < 1e-5, "angle {angle}");
    }
}

// --- handles ---

fn facing_x_frame() -> FacetFrame {
    // A vertical facet (90 deg) at index 0: its normal is +X.
    let t = tier("G1", 90.0, &[0.0], MeetConstraint::MeetExisting);
    FacetFrame::from_tier(&t, 0.0, 96, Vec3::new(0.5, 0.0, 0.0))
}

#[test]
fn handle_layout_points_the_depth_handle_screen_right_for_an_x_facing_facet() {
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let layout = handle_layout(&facing_x_frame(), &camera, SIZE, 0.3).expect("in view");
    assert!(
        layout.depth_dir.0 > 0.99,
        "depth_dir {:?}",
        layout.depth_dir
    );
    assert!(layout.depth_tip.x > layout.anchor.x);
    // The angle tangent of a vertical crown facet is straight down (-Y), and screen y
    // grows downward.
    assert!(
        layout.angle_dir.1 > 0.99,
        "angle_dir {:?}",
        layout.angle_dir
    );
    assert!(layout.pixels_per_mast_unit > 0.0);
    assert!(layout.pixels_per_degree > 0.0);
    assert!(layout.pixels_per_tooth > 0.0);
    for dir in [layout.angle_dir, layout.depth_dir, layout.index_dir] {
        assert!((dir.0.hypot(dir.1) - 1.0).abs() < 1e-4);
    }
}

/// The angle gain is the tip's travel per degree divided by the handle length.
///
/// It is the same pixels per degree for a short and a long handle, while the tip
/// distance doubles.
#[test]
fn the_angle_gain_is_independent_of_the_handle_length() {
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let frame = facing_x_frame();
    let short = handle_layout(&frame, &camera, SIZE, 0.3).expect("in view");
    let long = handle_layout(&frame, &camera, SIZE, 0.6).expect("in view");
    assert_eq!(short.anchor, long.anchor);
    let short_tip = short.anchor.distance(short.angle_tip);
    let long_tip = long.anchor.distance(long.angle_tip);
    assert!(
        (-2.0_f32).mul_add(short_tip, long_tip).abs() < 1e-3 * long_tip,
        "tip distance {long_tip} is not twice {short_tip}"
    );
    let relative =
        (short.pixels_per_degree - long.pixels_per_degree).abs() / long.pixels_per_degree;
    assert!(
        relative < 1e-3,
        "gain {} against {}",
        short.pixels_per_degree,
        long.pixels_per_degree
    );
}

#[test]
fn handle_layout_is_none_for_a_facet_behind_the_camera_or_a_bad_length() {
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let t = tier("G1", 90.0, &[0.0], MeetConstraint::MeetExisting);
    let behind = FacetFrame::from_tier(&t, 0.0, 96, Vec3::new(0.0, 0.0, 10.0));
    assert!(handle_layout(&behind, &camera, SIZE, 0.3).is_none());
    assert!(handle_layout(&facing_x_frame(), &camera, SIZE, 0.0).is_none());
    assert!(handle_layout(&facing_x_frame(), &camera, SIZE, f32::NAN).is_none());
}

#[test]
fn hit_test_picks_the_nearest_tip_inside_the_radius() {
    let camera = Camera::new(0.0, 0.0, 4.0, 42.0).expect("a fixed pose is a valid camera");
    let layout = handle_layout(&facing_x_frame(), &camera, SIZE, 0.3).expect("in view");
    let near_depth = ScreenPoint::new(layout.depth_tip.x + 3.0, layout.depth_tip.y);
    assert_eq!(
        hit_test(&layout, near_depth, HANDLE_HIT_RADIUS_PX),
        Some(HandleKind::Depth)
    );
    let near_angle = ScreenPoint::new(layout.angle_tip.x, layout.angle_tip.y - 4.0);
    assert_eq!(
        hit_test(&layout, near_angle, HANDLE_HIT_RADIUS_PX),
        Some(HandleKind::Angle)
    );
    let far = ScreenPoint::new(5.0, 5.0);
    assert_eq!(hit_test(&layout, far, HANDLE_HIT_RADIUS_PX), None);
}

/// A facet seen almost end on cannot be aimed: its depth handle is a few pixels long, so a
/// few pixels of travel would move the whole stone. Such a handle is not usable, not hit
/// and keeps the start value, while the angle handle of the same facet is still offered.
#[test]
fn a_handle_seen_nearly_end_on_is_not_usable_and_drags_nothing() {
    let camera = Camera::new(0.0, 0.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
    // A crown facet at 87 degrees on the tooth facing the camera: its normal is 3 degrees
    // off the eye line, so the depth handle lies almost along the view axis.
    let t = tier("C1", 87.0, &[24.0], MeetConstraint::MeetExisting);
    let frame = FacetFrame::from_tier(&t, 24.0, 96, Vec3::new(0.0, 0.0, 0.5));
    let layout =
        handle_layout(&frame, &camera, ScreenSize::new(640.0, 480.0), 0.35).expect("in view");
    assert!(!layout.usable(HandleKind::Depth));
    assert_ne!(
        hit_test(&layout, layout.depth_tip, HANDLE_HIT_RADIUS_PX),
        Some(HandleKind::Depth)
    );
    let start_mast = 0.6;
    let s = DragStart {
        kind: HandleKind::Depth,
        start_angle_deg: 87.0,
        start_mast,
        pointer: layout.depth_tip,
        layout,
        dead_zone_px: 0.0,
    };
    let moved = ScreenPoint::new(
        14.0_f32.mul_add(layout.depth_dir.0, layout.depth_tip.x),
        14.0_f32.mul_add(layout.depth_dir.1, layout.depth_tip.y),
    );
    assert_eq!(
        drag_value(&s, moved, SnapMode::Coarse),
        DragValue::Mast(start_mast)
    );
    assert!(layout.usable(HandleKind::Angle));
}

// --- drag values ---

fn synthetic_layout() -> HandleLayout {
    HandleLayout {
        anchor: ScreenPoint::new(100.0, 100.0),
        angle_tip: ScreenPoint::new(140.0, 100.0),
        depth_tip: ScreenPoint::new(100.0, 60.0),
        index_tip: ScreenPoint::new(140.0, 100.0),
        angle_dir: (1.0, 0.0),
        depth_dir: (0.0, -1.0),
        index_dir: (1.0, 0.0),
        pixels_per_degree: 10.0,
        pixels_per_mast_unit: 100.0,
        pixels_per_tooth: 20.0,
        index_turns: true,
        fitted: false,
    }
}

fn start(kind: HandleKind, angle_deg: f64, mast: f64) -> DragStart {
    DragStart {
        kind,
        start_angle_deg: angle_deg,
        start_mast: mast,
        pointer: ScreenPoint::new(100.0, 100.0),
        layout: synthetic_layout(),
        dead_zone_px: 0.0,
    }
}

fn at(dx: f32, dy: f32) -> ScreenPoint {
    ScreenPoint::new(100.0 + dx, 100.0 + dy)
}

fn angle_of(value: DragValue) -> f64 {
    match value {
        DragValue::AngleDeg(a) => a,
        other => panic!("expected an angle, got {other:?}"),
    }
}

fn mast_of(value: DragValue) -> f64 {
    match value {
        DragValue::Mast(m) => m,
        other => panic!("expected a mast, got {other:?}"),
    }
}

#[test]
fn a_non_finite_pointer_keeps_the_start_value() {
    for mode in [SnapMode::Coarse, SnapMode::Fine, SnapMode::Off] {
        for bad in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for pointer in [ScreenPoint::new(bad, 0.0), ScreenPoint::new(0.0, bad)] {
                let s = start(HandleKind::Angle, -40.0, 0.5);
                assert_eq!(drag_value(&s, pointer, mode), DragValue::AngleDeg(-40.0));
                let depth = start(HandleKind::Depth, 40.0, -0.512_345);
                assert_eq!(
                    drag_value(&depth, pointer, mode),
                    DragValue::Mast(-0.512_345)
                );
                let index = start(HandleKind::Index, 40.0, 0.5);
                assert_eq!(drag_value(&index, pointer, mode), DragValue::IndexTeeth(0));
            }
        }
    }
}

#[test]
fn invalid_axes_and_overflowing_travel_never_snap_the_start_angle() {
    for mode in [SnapMode::Coarse, SnapMode::Fine, SnapMode::Off] {
        let s = start(HandleKind::Angle, -40.123, 0.5);
        let expected = DragValue::AngleDeg(-40.123);
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut axis = s;
            axis.layout.angle_dir = (bad, 0.0);
            assert_eq!(drag_value(&axis, at(20.0, 0.0), mode), expected);
            let mut scale = s;
            scale.layout.pixels_per_degree = bad;
            assert_eq!(drag_value(&scale, at(20.0, 0.0), mode), expected);
            let mut origin = s;
            origin.pointer.y = bad;
            assert_eq!(drag_value(&origin, at(20.0, 0.0), mode), expected);
        }
        let mut overflow = s;
        overflow.layout.pixels_per_degree = 0.25;
        let far = ScreenPoint::new(f32::MAX, 0.0);
        assert_eq!(drag_value(&overflow, far, mode), expected);
        overflow.pointer.x = -f32::MAX;
        assert_eq!(drag_value(&overflow, far, mode), expected);
    }
}

#[test]
fn a_drag_can_return_from_either_vertical_limit() {
    for sign in [1.0, -1.0] {
        let s = start(HandleKind::Angle, 89.5 * sign, 0.5);
        for mode in [SnapMode::Coarse, SnapMode::Fine, SnapMode::Off] {
            assert_eq!(
                drag_value(&s, at(10.0, 0.0), mode),
                DragValue::AngleDeg(90.0 * sign)
            );
            assert_eq!(
                drag_value(&s, at(-5.0, 0.0), mode),
                DragValue::AngleDeg(89.0 * sign)
            );
        }
    }
}

#[test]
fn drag_angle_snaps_to_a_tenth_coarse_a_hundredth_fine_and_not_at_all_off() {
    let s = start(HandleKind::Angle, 40.0, 0.5);
    // 30.4 px at 10 px/deg is 3.04 degrees.
    let pointer = at(30.4, 0.0);
    assert_eq!(angle_of(drag_value(&s, pointer, SnapMode::Coarse)), 43.0);
    assert_eq!(angle_of(drag_value(&s, pointer, SnapMode::Fine)), 43.04);
    // A free angle still holds to 0.01 deg, so it equals the fine-snapped value here.
    assert_eq!(angle_of(drag_value(&s, pointer, SnapMode::Off)), 43.04);
}

#[test]
fn drag_angle_off_commits_an_exact_multiple_of_a_hundredth() {
    let s = start(HandleKind::Angle, 40.0, 0.5);
    for dx in [3.37_f32, 30.41, 12.349, -7.771, 0.004] {
        let off = angle_of(drag_value(&s, at(dx, 0.0), SnapMode::Off));
        let hundredths = (off * 100.0).round();
        assert!(
            (off - hundredths / 100.0).abs() < 1e-9,
            "{dx} px gave {off}, not a multiple of 0.01"
        );
    }
}

#[test]
fn drag_angle_clamps_at_zero_on_the_tiers_own_side() {
    let crown = start(HandleKind::Angle, 1.0, 0.5);
    let past = angle_of(drag_value(&crown, at(-50.0, 0.0), SnapMode::Coarse));
    assert!(
        past == 0.0 && past.is_sign_positive(),
        "crown clamps at +0.0: {past}"
    );

    // The angle handle points toward a steeper facet: on the pavilion that is a MORE
    // negative angle, so dragging against it heads for the culet.
    let pavilion = start(HandleKind::Angle, -1.0, 0.5);
    let past = angle_of(drag_value(&pavilion, at(-50.0, 0.0), SnapMode::Coarse));
    assert!(
        past == 0.0 && past.is_sign_negative(),
        "pavilion clamps at -0.0: {past}"
    );
    let steeper = angle_of(drag_value(&pavilion, at(50.0, 0.0), SnapMode::Coarse));
    assert_eq!(steeper, -6.0);
    let vertical = angle_of(drag_value(&crown, at(5000.0, 0.0), SnapMode::Off));
    assert_eq!(vertical, 90.0, "a facet is never steeper than vertical");
}

#[test]
fn drag_mast_grows_along_depth_dir_keeps_its_sign_and_never_goes_below_zero() {
    let out = start(HandleKind::Depth, 40.0, 0.5);
    assert_eq!(
        mast_of(drag_value(&out, at(0.0, -50.0), SnapMode::Coarse)),
        1.0
    );
    let negative = start(HandleKind::Depth, 40.0, -0.5);
    assert_eq!(
        mast_of(drag_value(&negative, at(0.0, -50.0), SnapMode::Coarse)),
        -1.0
    );
    let inward = mast_of(drag_value(&out, at(0.0, 200.0), SnapMode::Coarse));
    assert!(
        inward == 0.0 && inward.is_sign_positive(),
        "clamped at +0.0: {inward}"
    );
}

#[test]
fn drag_mast_snaps_to_a_hundredth_coarse_a_thousandth_fine() {
    let s = start(HandleKind::Depth, 40.0, 0.5);
    let pointer = at(0.0, -12.34);
    assert_eq!(mast_of(drag_value(&s, pointer, SnapMode::Coarse)), 0.62);
    assert_eq!(mast_of(drag_value(&s, pointer, SnapMode::Fine)), 0.623);
    let off = mast_of(drag_value(&s, pointer, SnapMode::Off));
    assert!((off - 0.6234).abs() < 1e-5, "unsnapped: {off}");
}

/// The numbers the hint of the snap switch states.
#[test]
fn the_snap_hint_states_the_steps() {
    assert_eq!(SnapMode::Coarse.angle_step_deg(), Some(0.1));
    assert_eq!(SnapMode::Coarse.mast_step(), Some(0.01));
    assert_eq!(SnapMode::Fine.angle_step_deg(), Some(0.01));
    assert_eq!(SnapMode::Fine.mast_step(), Some(0.001));
    assert_eq!(SnapMode::Off.angle_step_deg(), None);
    assert_eq!(SnapMode::Off.mast_step(), None);
}

#[test]
fn drag_index_rounds_to_whole_teeth_in_every_mode() {
    let s = start(HandleKind::Index, 40.0, 0.5);
    for snap in [SnapMode::Coarse, SnapMode::Fine, SnapMode::Off] {
        assert_eq!(
            drag_value(&s, at(47.0, 0.0), snap),
            DragValue::IndexTeeth(2)
        );
        assert_eq!(
            drag_value(&s, at(-47.0, 0.0), snap),
            DragValue::IndexTeeth(-2)
        );
        assert_eq!(drag_value(&s, at(3.0, 0.0), snap), DragValue::IndexTeeth(0));
    }
}

#[test]
fn a_press_that_wobbles_inside_the_dead_zone_keeps_the_exact_start_value() {
    let mut depth = start(HandleKind::Depth, 40.0, 0.673_421);
    depth.dead_zone_px = 3.0;
    assert_eq!(
        drag_value(&depth, at(1.0, -1.0), SnapMode::Coarse),
        DragValue::Mast(0.673_421)
    );
    let mut angle = start(HandleKind::Angle, 34.57, 0.5);
    angle.dead_zone_px = 3.0;
    assert_eq!(
        drag_value(&angle, at(1.0, -1.0), SnapMode::Coarse),
        DragValue::AngleDeg(34.57)
    );
    // Outside the zone the pointer moves the handle and snaps as before.
    assert_eq!(
        mast_of(drag_value(&depth, at(0.0, -12.34), SnapMode::Coarse)),
        0.8
    );
}

#[test]
fn an_edge_on_handle_keeps_its_start_value() {
    let mut s = start(HandleKind::Angle, 40.0, 0.5);
    // A degenerate layout whose angle tip sits on the anchor: the handle has no length.
    s.layout.angle_tip = s.layout.anchor;
    assert!(!s.layout.usable(HandleKind::Angle));
    assert_eq!(
        angle_of(drag_value(&s, at(80.0, 0.0), SnapMode::Coarse)),
        40.0
    );
}

#[test]
fn drag_coalesce_keys_separate_tiers_and_handles() {
    let a = drag_coalesce_key(3, HandleKind::Angle);
    assert_eq!(a, drag_coalesce_key(3, HandleKind::Angle));
    assert_ne!(a, drag_coalesce_key(4, HandleKind::Angle));
    assert_ne!(a, drag_coalesce_key(3, HandleKind::Depth));
    assert_ne!(
        drag_coalesce_key(3, HandleKind::Depth),
        drag_coalesce_key(3, HandleKind::Index)
    );
}

// --- slicing ---

#[test]
fn slice_normal_of_a_horizontal_line_is_vertical_and_left_negates_right() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let a = ScreenPoint::new(200.0, 300.0);
    let b = ScreenPoint::new(600.0, 300.0);
    let right = slice_normal(&camera, a, b, SIZE, SliceSide::Right).expect("a real line");
    assert!(
        (right - Vec3::NEG_Y).length() < 1e-3,
        "dragging left to right cuts away what is below: {right:?}"
    );
    let left = slice_normal(&camera, a, b, SIZE, SliceSide::Left).expect("a real line");
    assert_eq!(left, -right);
    assert_eq!(SliceSide::Right.flipped(), SliceSide::Left);
}

#[test]
fn slice_normal_needs_at_least_four_pixels_of_drag() {
    let camera = Camera::new(0.0, 0.0, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let a = ScreenPoint::new(200.0, 300.0);
    assert!(
        slice_normal(
            &camera,
            a,
            ScreenPoint::new(203.0, 300.0),
            SIZE,
            SliceSide::Right
        )
        .is_none()
    );
    assert!(slice_normal(&camera, a, a, SIZE, SliceSide::Right).is_none());
    assert!(
        slice_normal(
            &camera,
            a,
            ScreenPoint::new(204.5, 300.0),
            SIZE,
            SliceSide::Right
        )
        .is_some()
    );
}
