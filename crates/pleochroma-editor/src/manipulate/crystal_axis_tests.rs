//! Tests of the Crystal Axis overlay: the views, the lines, the handle hit test and the drag.

use super::{
    HandleKind,
    crystal_axis::{
        AXIS_DRAG_COALESCE_KEY, AXIS_HANDLE_HINT, AxisHandle, AxisLines, AxisView,
        MIN_COPIED_TURN_DEG, PlacedLine, SECOND_HANDLE_HINT, axis_lines, begin, depth_sign_of,
        direction_at, handle_at, handle_grab_allowed, handle_is_near, handle_radius, place_line,
        second_turn_deg, traced_length, traced_view, upper_end, view_of,
    },
    drag_coalesce_key,
    projection::{ScreenSize, project},
    zoomed_hit_radius,
};
use crate::crystal_axis::{EffectiveAxes, effective_axes, set_for_this_stone, with_second_axis};
use glam::Vec3;
use pleochroma::optics::{
    birefringence::alpha_axis_from_turn,
    materials::{GemMaterial, OpticalCharacter},
    raytracer::{Camera, DEFAULT_FOV_DEG},
};
use pleochroma_cut_core::StoneRenderEffects;
use pleochroma_solid::preview::{CameraPose, FrameGeometry};
use std::{sync::Arc, time::Duration};

fn material(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("a built-in material")
}

/// A gesture turned the stone only when its axis lines differ.
/// Writing down the axis the material already has, and coming back to the start, are no turn;
/// a tilt of 30 degrees is. Fails when `turned` compares the effects instead of the lines.
#[test]
fn a_gesture_turns_the_stone_only_when_the_axis_lines_move() {
    let sapphire = material("Sapphire");
    let center = (200.0, 200.0);
    let view = AxisView::Profile {
        center,
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let start = StoneRenderEffects::default();
    let shown = effective_axes(&start, &sapphire)
        .expect("sapphire has an axis")
        .gamma;
    let tip = profile_tip(center, 100.0, 1.0, shown);
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &sapphire,
        &view,
        1.0,
        tip,
        Duration::ZERO,
    )
    .expect("the drag starts");
    let seeded = drag.seeded(&sapphire).expect("from As Material");
    assert_ne!(seeded, start);
    assert!(!drag.turned(&sapphire, &start));
    assert!(!drag.turned(&sapphire, &seeded));
    let mut leaned = seeded;
    leaned.c_axis_tilt_deg += 30.0;
    assert!(drag.turned(&sapphire, &leaned));
}

/// The profile panel draws the handle of `direction` at `radius`; the pixel it lands on.
fn profile_tip(center: (f32, f32), scale: f32, radius: f32, direction: Vec3) -> (f32, f32) {
    let tip = upper_end(direction) * radius;
    // The production mapping rounds the product and the sum separately (no fused multiply-add),
    // so the pixel it lands on is reproduced the same way.
    let (dx, dy) = (tip.x * scale, tip.y * scale);
    (center.0 + dx, center.1 - dy)
}

/// Lines whose Crystal Axis handle sits at `(100, 100)` and whose Second Axis handle, when
/// given, sits at `second_tip`.
fn lines_with(second_tip: Option<(f32, f32)>) -> AxisLines {
    AxisLines {
        axis: PlacedLine {
            from: (100.0, 130.0),
            to: (100.0, 100.0),
            tip: (100.0, 100.0),
        },
        second: second_tip.map(|tip| PlacedLine {
            from: (100.0, 100.0),
            to: tip,
            tip,
        }),
        third: Vec::new(),
        optic: Vec::new(),
        silk: Vec::new(),
    }
}

/// A square picture of the same size as its view: the view is the camera's own frame.
fn traced_at(camera: Camera) -> AxisView {
    traced_view(camera, (600.0, 600.0), (600.0, 600.0)).expect("a view")
}

/// A solid frame of `size` pixels at a fixed pose.
fn frame_geometry(size: (u32, u32)) -> FrameGeometry {
    FrameGeometry {
        corner_points: Arc::new(Vec::new()),
        corner_facets: Arc::new(Vec::new()),
        facet_centroids: Arc::new(Vec::new()),
        bounding_radius: 1.0,
        camera: CameraPose {
            yaw: 0.4,
            pitch: 0.3,
            roll: 0.0,
            distance: 6.0,
            pan: [0.0, 0.0],
        },
        size,
        diagram: None,
        visible_tiers: None,
    }
}

#[test]
fn the_profile_view_puts_up_above_the_centre() {
    let view = AxisView::Profile {
        center: (100.0, 80.0),
        scale: 10.0,
        offset: (0.0, 0.0),
    };
    assert_eq!(view.project(Vec3::new(1.0, 2.0, 5.0)), Some((110.0, 60.0)));
    assert_eq!(view.project(Vec3::ZERO), Some((100.0, 80.0)));
}

/// The turn a pointer direction asks for.
///
/// It is the right-handed turn about the Crystal Axis from the material's completion, and
/// `alpha_axis_from_turn` puts the Second Axis back on it.
#[test]
fn the_second_turn_of_a_direction_is_the_turn_that_reaches_it() {
    for gamma in [
        Vec3::Y,
        Vec3::new(0.3, 0.8, -0.2).normalize(),
        Vec3::new(1.0, 0.1, 0.0).normalize(),
    ] {
        let reference = alpha_axis_from_turn(gamma, 0.0);
        assert!(
            second_turn_deg(gamma, reference).is_some_and(|turn| turn.abs() < 1e-2),
            "{gamma:?}"
        );
        for turn in [10.0_f32, 40.0, 90.0, 150.0] {
            let wanted = alpha_axis_from_turn(gamma, turn);
            let found = second_turn_deg(gamma, wanted).expect("a direction in the plane");
            assert!((found - turn).abs() < 1e-2, "{gamma:?}: {turn} vs {found}");
            // The Second Axis is a line: the other end of it asks for the same turn.
            let flipped = second_turn_deg(gamma, -wanted).expect("a direction in the plane");
            assert!(
                (flipped - turn).abs() < 1e-2,
                "{gamma:?}: {turn} vs {flipped}"
            );
        }
        // A pointer along the Crystal Axis names no direction in the plane.
        assert_eq!(second_turn_deg(gamma, gamma), None);
    }
}

/// Pressing either handle without moving asks for the direction it already has.
///
/// This holds on both axes and for either sign of depth (the handle is drawn at 80 percent of
/// the length, so it is dragged on that sphere, and the depth side is the displayed handle's,
/// not the Crystal Axis's).
#[test]
fn a_press_without_motion_keeps_the_profile_direction_of_either_handle() {
    let (center, scale, length) = ((200.0, 150.0), 40.0, 2.0);
    let view = AxisView::Profile {
        center,
        scale,
        offset: (0.0, 0.0),
    };
    for handle in [AxisHandle::Axis, AxisHandle::Second] {
        for direction in [
            Vec3::new(0.3, 0.5, 0.6).normalize(),
            Vec3::new(0.3, 0.5, -0.6).normalize(),
            // A line given by its lower end: the handle is its upper end.
            Vec3::new(-0.2, -0.7, 0.4).normalize(),
        ] {
            let radius = handle_radius(handle, length);
            let pointer = profile_tip(center, scale, radius, direction);
            let found = direction_at(&view, radius, true, depth_sign_of(direction), pointer)
                .expect("a direction");
            let expected = upper_end(direction);
            assert!(
                (found - expected).length() < 1e-4,
                "{handle:?}, {direction:?}: {found:?} vs {expected:?}"
            );
        }
    }
}

/// In a 3D view the pointer on the displayed Second Axis handle gives the axis direction back,
/// not the one a sphere of the full length would.
#[test]
fn a_press_on_the_second_handle_in_a_3d_view_keeps_its_direction() {
    let size = ScreenSize::new(800.0, 600.0);
    let camera = Camera::new(0.4, 0.3, 6.0, DEFAULT_FOV_DEG).expect("a camera");
    let view = AxisView::Camera {
        camera,
        size,
        offset: (0.0, 0.0),
    };
    let length = 1.5;
    for direction in [
        Vec3::new(0.3, 0.6, 0.5).normalize(),
        Vec3::new(-0.4, 0.5, -0.7).normalize(),
    ] {
        let radius = handle_radius(AxisHandle::Second, length);
        let tip = direction * radius;
        let near = handle_is_near(&view, tip);
        let pixel = project(
            match &view {
                AxisView::Camera { camera, .. } => camera,
                AxisView::Profile { .. } => unreachable!(),
            },
            tip,
            size,
        )
        .expect("on screen");
        let found =
            direction_at(&view, radius, near, 1.0, (pixel.x, pixel.y)).expect("a direction");
        assert!(
            (found - direction).length() < 1e-3,
            "{direction:?}: {found:?}"
        );
    }
}

/// The Crystal Axis handle wins a tie and the Second Axis answers only while it is shown; the
/// radius handed in is the zoom-corrected one.
#[test]
fn the_hit_radius_decides_which_handle_is_grabbed() {
    let both = lines_with(Some((130.0, 100.0)));
    assert_eq!(
        handle_at(&both, (110.0, 100.0), 12.0),
        Some(AxisHandle::Axis)
    );
    assert_eq!(
        handle_at(&both, (140.0, 100.0), 12.0),
        Some(AxisHandle::Second)
    );
    // The same pointer misses once the radius is the zoomed-in (smaller) one.
    let zoomed = zoomed_hit_radius(12.0, 2.0);
    assert!(zoomed < 12.0);
    assert_eq!(handle_at(&both, (110.0, 100.0), zoomed), None);
    assert_eq!(handle_at(&lines_with(None), (130.0, 100.0), 12.0), None);
}

/// A press on a handle may grab it only while the guide's design-settings lock is open and
/// the picture follows the design: a locked lesson and an unlinked Render picture both refuse
/// the grab, so the press then orbits as before.
#[test]
fn a_handle_grab_needs_the_design_settings_lock_open_and_a_linked_picture() {
    assert!(handle_grab_allowed(true, true));
    assert!(!handle_grab_allowed(false, true));
    assert!(!handle_grab_allowed(true, false));
    assert!(!handle_grab_allowed(false, false));
}

#[test]
fn the_axis_line_is_folded_to_the_upper_end() {
    // Either sign of the direction gives the same handle: the upper end.
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 1.0,
        offset: (0.0, 0.0),
    };
    let up = Vec3::Y;
    let line = place_line(&view, 2.0, up, 1.0).expect("a line");
    let flipped = place_line(&view, 2.0, -up, 1.0).expect("a line");
    assert_eq!(flipped, line);
    assert_eq!(line.from, (0.0, 2.0));
    assert_eq!(line.to, (0.0, -2.0));
    assert_eq!(line.tip, (0.0, -2.0));
}

#[test]
fn the_handle_hints_tell_how_to_turn_each_axis_and_put_it_back() {
    assert_eq!(
        AXIS_HANDLE_HINT,
        "Drag to turn the crystal axis. Escape puts it back."
    );
    assert_eq!(
        SECOND_HANDLE_HINT,
        "Drag to turn the Second Axis around the crystal axis. Escape puts it back."
    );
}

#[test]
fn traced_marker_stays_inside_the_letterboxed_image_and_survives_end_on_projection() {
    let camera =
        Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let view = traced_view(camera, (900.0, 700.0), (1600.0, 900.0)).expect("a view");
    match &view {
        AxisView::Camera { size, offset, .. } => {
            assert_eq!((size.width, size.height), (900.0, 506.25));
            assert_eq!(*offset, (0.0, 96.875));
        }
        AxisView::Profile { .. } => panic!("a fitted picture is a camera view"),
    }
    let placed = place_line(&view, 0.5, Vec3::Z, 1.0)
        .expect("an axis along the view remains a visible labeled dot");
    assert_eq!(placed.from, (450.0, 350.0));
    assert_eq!(placed.to, (450.0, 350.0));
    assert_eq!(placed.tip, (450.0, 350.0));
}

#[test]
fn marker_projection_turns_with_the_image_plane() {
    let original =
        Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let rolled = Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
        .with_roll(std::f32::consts::FRAC_PI_2);
    let upright = place_line(&traced_at(original), 0.5, Vec3::Y, 1.0).expect("a line");
    let turned = place_line(&traced_at(rolled), 0.5, Vec3::Y, 1.0).expect("a line");
    assert_eq!(upright.from.0, upright.to.0);
    assert!((turned.from.1 - turned.to.1).abs() < 1e-3);
    assert!(turned.to.0 > turned.from.0);
}

#[test]
fn marker_projection_follows_the_pan() {
    // Half a picture height to the right and a quarter up: the stone's centre, and the
    // vertical axis line through it, move to (450, 225) in a 600x600 picture.
    let panned = Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera")
        .with_pan([0.5, 0.25]);
    let placed = place_line(&traced_at(panned), 0.5, Vec3::Y, 1.0).expect("a line");
    assert!((placed.from.0 - 450.0).abs() < 1e-2 && (placed.to.0 - 450.0).abs() < 1e-2);
    assert!((f32::midpoint(placed.from.1, placed.to.1) - 225.0).abs() < 1e-2);
}

#[test]
fn traced_view_refuses_an_empty_viewport_or_image() {
    let camera = || Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG).expect("a valid camera");
    assert!(traced_view(camera(), (0.0, 700.0), (1600.0, 900.0)).is_none());
    assert!(traced_view(camera(), (900.0, -1.0), (1600.0, 900.0)).is_none());
    assert!(traced_view(camera(), (900.0, 700.0), (0.0, 900.0)).is_none());
    assert!(traced_view(camera(), (900.0, 700.0), (1600.0, 0.0)).is_none());
}

#[test]
fn traced_length_prefers_the_shown_radius_and_caps_it_by_the_camera_distance() {
    assert_eq!(traced_length(Some(0.4), 2.4), 0.4);
    assert!((traced_length(Some(0.9), 2.4) - 0.6).abs() < 1e-6);
    assert!((traced_length(None, 2.4) - 0.36).abs() < 1e-6);
}

#[test]
fn axis_lines_places_the_axis_second_middle_optic_and_silk_lines() {
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 10.0,
        offset: (0.0, 0.0),
    };
    let axes = EffectiveAxes {
        gamma: Vec3::Y,
        alpha: Some(Vec3::new(0.6, 0.0, 0.8)),
        optic_half_angle: Some(0.3_f32),
    };
    let lines = axis_lines(&view, 2.0, &axes, &[Vec3::X], 1.0).expect("the axis places");
    assert_eq!(lines.axis.from, (0.0, 20.0));
    assert_eq!(lines.axis.to, (0.0, -20.0));
    assert_eq!(lines.axis.tip, lines.axis.to);
    let close = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
    // The Second Axis reaches 2.0 * 0.8 model units of the (0.6, 0, 0.8) direction.
    let second = lines.second.expect("the Second Axis places");
    assert!(close(second.from, (-9.6, 0.0)), "{second:?}");
    assert!(close(second.to, (9.6, 0.0)), "{second:?}");
    assert_eq!(second.tip, second.to);
    // The middle direction (gamma x alpha) reaches 2.0 * 0.65 model units.
    assert_eq!(lines.third.len(), 1);
    let middle = lines.third[0];
    assert!(close(middle.from, (-10.4, 0.0)), "{middle:?}");
    assert!(close(middle.to, (10.4, 0.0)), "{middle:?}");
    // Two optic axes: each is (0.6 sin V, cos V, +-0.8 sin V) with V = 0.3 rad and reaches
    // 2.0 * 0.9 model units; the profile panel projects x and y at 10 pixels per model unit.
    // cos(0.3) = 0.95534 and sin(0.3) = 0.29552 give x = +-10.8 sin(0.3) = +-3.1916 and
    // y = -+18 cos(0.3) = -+17.1961, a projected reach of 34.9795 (not the model length 36).
    assert_eq!(lines.optic.len(), 2);
    let optic_from = [(-3.1916_f32, 17.1961_f32), (3.1916_f32, 17.1961_f32)];
    let optic_to = [(3.1916_f32, -17.1961_f32), (-3.1916_f32, -17.1961_f32)];
    for (index, line) in lines.optic.iter().enumerate() {
        assert!(close(line.from, optic_from[index]), "{line:?}");
        assert!(close(line.to, optic_to[index]), "{line:?}");
        assert_eq!(line.tip, line.to);
    }
    let reach = (lines.optic[0].to.0 - lines.optic[0].from.0)
        .hypot(lines.optic[0].to.1 - lines.optic[0].from.1);
    assert!((reach - 34.9795).abs() < 1e-2, "{reach}");
    // Each silk direction line reaches 2.0 * 0.7 model units.
    assert_eq!(lines.silk.len(), 1);
    let silk = lines.silk[0];
    assert!(close(silk.from, (-14.0, 0.0)), "{silk:?}");
    assert!(close(silk.to, (14.0, 0.0)), "{silk:?}");
}

#[test]
fn view_of_uses_the_frames_camera_and_refuses_a_frame_wider_than_u16() {
    let (view, length) = view_of(&frame_geometry((800, 600))).expect("a frame gives a view");
    assert_eq!(length, 0.6);
    match &view {
        AxisView::Camera {
            camera,
            size,
            offset,
        } => {
            assert_eq!((size.width, size.height), (800.0, 600.0));
            assert_eq!(*offset, (0.0, 0.0));
            let pose = CameraPose {
                yaw: 0.4,
                pitch: 0.3,
                roll: 0.0,
                distance: 6.0,
                pan: [0.0, 0.0],
            };
            let expected = Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
                .expect("a camera");
            assert_eq!(
                camera.origin.to_array().map(f32::to_bits),
                expected.origin.to_array().map(f32::to_bits),
                "origin"
            );
            assert_eq!(
                camera.forward.to_array().map(f32::to_bits),
                expected.forward.to_array().map(f32::to_bits),
                "forward"
            );
            assert_eq!(
                camera.fov_tan.to_bits(),
                expected.fov_tan.to_bits(),
                "field of view"
            );
        }
        AxisView::Profile { .. } => panic!("a solid frame gives a camera view"),
    }
    let centre = view.project(Vec3::ZERO).expect("the centre is in view");
    assert!(
        (centre.0 - 400.0).abs() < 1e-3 && (centre.1 - 300.0).abs() < 1e-3,
        "{centre:?}"
    );
    let too_wide = u32::from(u16::MAX) + 1;
    assert!(view_of(&frame_geometry((too_wide, 600))).is_none());
    assert!(view_of(&frame_geometry((800, too_wide))).is_none());
    let widest = u32::from(u16::MAX);
    assert!(view_of(&frame_geometry((widest, widest))).is_some());
}

/// Sapphire as the material shows it.
///
/// A drag that moves the pointer off the line lights "Set for This Stone" and tilts the axis;
/// Escape puts the start back.
#[test]
fn a_drag_ends_on_set_for_this_stone_with_the_pointer_direction() {
    let sapphire = material("Sapphire");
    let start = StoneRenderEffects::default();
    let view = AxisView::Profile {
        center: (200.0, 150.0),
        scale: 40.0,
        offset: (0.0, 0.0),
    };
    let (length, press) = (1.0, (200.0, 110.0));
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &sapphire,
        &view,
        length,
        press,
        Duration::ZERO,
    )
    .expect("the axis handle is on screen");
    assert!(
        drag.near,
        "the profile panel is flat: the handle is always near"
    );
    assert_eq!(drag.handle, AxisHandle::Axis);
    assert_eq!(drag.gesture_now, Duration::ZERO);
    // A pointer off the line tilts the axis off the table normal.
    let next = drag
        .effects_at(&sapphire, &view, length, (220.0, 110.0))
        .expect("a direction");
    assert!(next.c_axis_override_enabled);
    assert!(next.c_axis_tilt_deg > 0.0, "{next:?}");
    assert_eq!(next.c_axis_second_azimuth_deg, None);
    assert_eq!(drag.cancelled(), start);
}

/// An axis already set for this stone without a Second Axis stays without one.
///
/// Dragging the Crystal Axis handle never invents a turn from the old completion.
#[test]
fn an_axis_set_for_the_stone_keeps_its_unset_second_axis_through_a_drag() {
    let tanzanite = material("Tanzanite");
    let start = set_for_this_stone(&StoneRenderEffects::default(), &tanzanite)
        .expect("Tanzanite has an axis");
    assert_eq!(start.c_axis_second_azimuth_deg, None);
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &tanzanite,
        &view,
        length,
        (0.0, -100.0),
        Duration::ZERO,
    )
    .expect("the axis handle is on screen");
    // A pointer off the table-normal line tilts the axis.
    let next = drag
        .effects_at(&tanzanite, &view, length, (60.0, -80.0))
        .expect("a direction");
    assert!(next.c_axis_tilt_deg > 0.0, "{next:?}");
    assert_eq!(next.c_axis_second_azimuth_deg, None);
}

/// A second biaxial material with its own alpha direction, which is not the completion the
/// turn-zero frame would give: gamma along X, alpha along Z.
fn skewed_biaxial() -> GemMaterial {
    let mut skewed = GemMaterial::new_custom("Skewed", 1.7, 0.02, 0.008, [0.0; 3]);
    skewed.c_axis = Vec3::X;
    skewed.alpha_axis = Some(Vec3::Z);
    skewed.biaxial_delta_beta_alpha = Some(0.002);
    skewed.optical_character = OpticalCharacter::BiaxialPositive;
    skewed
}

/// Dragging the Crystal Axis handle from As Material copies a material's own Second Axis.
///
/// The material's turn is copied when it is above the copying threshold.
#[test]
fn an_axis_drag_from_as_material_copies_a_material_second_axis() {
    let skewed = skewed_biaxial();
    let start = StoneRenderEffects::default();
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let shown = effective_axes(&start, &skewed).expect("the material has an axis");
    let tip = profile_tip(
        (0.0, 0.0),
        100.0,
        handle_radius(AxisHandle::Axis, length),
        shown.gamma,
    );
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &skewed,
        &view,
        length,
        tip,
        Duration::ZERO,
    )
    .expect("the axis handle is on screen");
    let next = drag
        .effects_at(&skewed, &view, length, tip)
        .expect("a direction");
    assert!(next.c_axis_override_enabled);
    let turn = next
        .c_axis_second_azimuth_deg
        .expect("the material's Second Axis is copied");
    assert!(turn > f64::from(MIN_COPIED_TURN_DEG), "{turn}");
    assert!((turn - 90.0).abs() < 0.01, "{turn}");
    let after = effective_axes(&next, &skewed).expect("an axis");
    let alpha = after.alpha.expect("a biaxial stone");
    assert!(
        alpha.dot(Vec3::Z).abs() > 0.999,
        "the shown alpha stays at the material's Z: {alpha:?}"
    );
    // A pointer away from the tip moves the axis, and the copied turn is the material's: it
    // is worked out once from the shown (start) axis and stays fixed while the axis turns.
    let off_tip = drag
        .effects_at(&skewed, &view, length, (60.0, -60.0))
        .expect("a direction");
    assert!(off_tip.c_axis_override_enabled);
    assert!(
        (off_tip.c_axis_tilt_deg - next.c_axis_tilt_deg).abs() > 1.0,
        "the pointer moved the axis: {off_tip:?}"
    );
    let fixed = second_turn_deg(upper_end(shown.gamma), Vec3::Z).expect("a turn");
    let off_turn = off_tip
        .c_axis_second_azimuth_deg
        .expect("the copied turn stays set");
    assert!(
        (off_turn - f64::from(fixed)).abs() < 1e-6,
        "the turn is the start's, not the pointer's: {off_turn} vs {fixed}"
    );
    assert_eq!(
        off_tip.c_axis_second_azimuth_deg,
        next.c_axis_second_azimuth_deg
    );
    // The fixed turn is applied to the new axis: the shown alpha is the completion of the new
    // axis turned by it.
    let off_axes = effective_axes(&off_tip, &skewed).expect("an axis");
    let wanted_alpha = alpha_axis_from_turn(off_axes.gamma, fixed);
    let moved_alpha = off_axes.alpha.expect("a biaxial stone");
    assert!(
        moved_alpha.dot(wanted_alpha).abs() > 0.999,
        "{moved_alpha:?} vs {wanted_alpha:?}"
    );
}

#[test]
fn place_line_carries_the_view_offset_as_the_letterbox_margin() {
    // The profile panel: a nonzero offset is added before the scale divides, as the desktop's
    // pick_pixels_to_logical does with (point + margin) / scale.
    let profile = AxisView::Profile {
        center: (100.0, 80.0),
        scale: 10.0,
        offset: (12.0, 30.0),
    };
    assert_eq!(profile.project(Vec3::Y * 2.0), Some((112.0, 90.0)));
    let line = place_line(&profile, 2.0, Vec3::Y, 2.0).expect("a line");
    assert_eq!(line.from, (56.0, 65.0));
    assert_eq!(line.to, (56.0, 45.0));
    assert_eq!(line.tip, (56.0, 45.0));
    // The camera: the same offset and scale map a projected pick pixel `p` to
    // `(p + (12, 30)) / 2`.
    let size = ScreenSize::new(600.0, 600.0);
    let camera = Camera::new(0.0, 0.0, 2.4, DEFAULT_FOV_DEG).expect("a valid camera");
    let upper = project(&camera, Vec3::Y * 0.5, size).expect("on screen");
    let lower = project(&camera, Vec3::NEG_Y * 0.5, size).expect("on screen");
    let view = AxisView::Camera {
        camera,
        size,
        offset: (12.0, 30.0),
    };
    let placed = place_line(&view, 0.5, Vec3::Y, 2.0).expect("a line");
    let expected_to = (f32::midpoint(upper.x, 12.0), f32::midpoint(upper.y, 30.0));
    let expected_from = (f32::midpoint(lower.x, 12.0), f32::midpoint(lower.y, 30.0));
    assert!((placed.to.0 - expected_to.0).abs() < 1e-4, "{placed:?}");
    assert!((placed.to.1 - expected_to.1).abs() < 1e-4, "{placed:?}");
    assert!((placed.from.0 - expected_from.0).abs() < 1e-4, "{placed:?}");
    assert!((placed.from.1 - expected_from.1).abs() < 1e-4, "{placed:?}");
}

/// Dragging the Second Axis handle turns only the Second Axis.
///
/// The Crystal Axis angles stay and the turn changes.
#[test]
fn a_second_handle_drag_turns_only_the_second_axis() {
    let tanzanite = material("Tanzanite");
    let set = set_for_this_stone(&StoneRenderEffects::default(), &tanzanite)
        .expect("Tanzanite has an axis");
    let start = with_second_axis(&set, &tanzanite, Some(30.0)).expect("Tanzanite is biaxial");
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let drag = begin(
        AxisHandle::Second,
        &start,
        &tanzanite,
        &view,
        length,
        (0.0, -80.0),
        Duration::ZERO,
    )
    .expect("the Second Axis handle is on screen");
    let next = drag
        .effects_at(&tanzanite, &view, length, (40.0, -40.0))
        .expect("a turn");
    assert_eq!(next.c_axis_tilt_deg, start.c_axis_tilt_deg);
    assert_eq!(next.c_axis_azimuth_deg, start.c_axis_azimuth_deg);
    assert!(next.c_axis_override_enabled);
    let turn = next.c_axis_second_azimuth_deg.expect("a turn is set");
    assert!(
        (turn - 30.0).abs() > 1.0,
        "the turn moved from 30 to {turn}"
    );
    assert_eq!(drag.cancelled(), start);
}

/// The Second Axis follows the pointer where the slider vector points to the lower end
/// of the canonical line (tilt 90, azimuth 200). Measuring the turn about the slider vector
/// mirrors it, so the shown Second Axis leaves the pointer.
#[test]
fn a_second_handle_drag_follows_the_pointer_on_a_flat_axis_past_half_a_turn() {
    let tanzanite = material("Tanzanite");
    // The canonical line of (90, 200) is azimuth 20: gamma = (cos 20, 0, sin 20). Directions in
    // the plane across it: cos(a) Y + sin(a) (-sin 20, 0, cos 20).
    let (sin, cos) = 20.0_f32.to_radians().sin_cos();
    let across = |angle: f32| {
        let (s, c) = angle.to_radians().sin_cos();
        Vec3::Y * c + Vec3::new(-sin, 0.0, cos) * s
    };
    let gamma = Vec3::new(cos, 0.0, sin);
    let turn = second_turn_deg(gamma, across(60.0)).expect("a direction across gamma");
    let set = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 90.0,
        c_axis_azimuth_deg: 200.0,
        ..StoneRenderEffects::default()
    };
    let start = with_second_axis(&set, &tanzanite, Some(f64::from(turn))).expect("biaxial");
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let drag = begin(
        AxisHandle::Second,
        &start,
        &tanzanite,
        &view,
        1.0,
        (0.0, 0.0),
        Duration::ZERO,
    )
    .expect("the Second Axis handle is on screen");
    let wanted = across(40.0);
    let pointer = profile_tip(
        (0.0, 0.0),
        100.0,
        handle_radius(AxisHandle::Second, 1.0),
        wanted,
    );
    let next = drag
        .effects_at(&tanzanite, &view, 1.0, pointer)
        .expect("a turn");
    let alpha = effective_axes(&next, &tanzanite)
        .and_then(|axes| axes.alpha)
        .expect("a biaxial stone");
    assert!(alpha.dot(wanted).abs() > 0.999, "{alpha:?} vs {wanted:?}");
    assert_eq!(next.c_axis_azimuth_deg, 200.0);
}

/// A press from As Material switches the axis on from what is shown and copies a
/// material's own Second Axis; an axis already set for this stone is left alone by a press.
#[test]
fn a_press_seeds_set_for_this_stone_only_from_as_material() {
    let skewed = skewed_biaxial();
    let view = AxisView::Profile {
        center: (0.0, 0.0),
        scale: 100.0,
        offset: (0.0, 0.0),
    };
    let press = |start: &StoneRenderEffects| {
        begin(
            AxisHandle::Axis,
            start,
            &skewed,
            &view,
            1.0,
            (0.0, 0.0),
            Duration::ZERO,
        )
        .expect("the axis handle is on screen")
        .seeded(&skewed)
    };
    let seeded = press(&StoneRenderEffects::default()).expect("a press switches the axis on");
    // gamma = X: tilt 90, azimuth 0; alpha = Z is a quarter turn from the completion.
    assert!(seeded.c_axis_override_enabled);
    assert_eq!(seeded.c_axis_tilt_deg, 90.0);
    assert_eq!(seeded.c_axis_azimuth_deg, 0.0);
    let turn = seeded
        .c_axis_second_azimuth_deg
        .expect("the material's turn");
    assert!((turn - 90.0).abs() < 0.01, "{turn}");
    assert_eq!(press(&seeded), None);
}

#[test]
fn the_axis_drag_key_is_no_tier_drag_key() {
    let kinds = [HandleKind::Angle, HandleKind::Depth, HandleKind::Index];
    for tier in 0..4096 {
        for kind in kinds {
            assert_ne!(
                drag_coalesce_key(tier, kind),
                AXIS_DRAG_COALESCE_KEY,
                "tier {tier}, {kind:?}"
            );
        }
    }
    let key = AXIS_DRAG_COALESCE_KEY;
    assert_eq!(
        key & 0b11,
        0b11,
        "a tier key's handle-kind bits hold 0, 1 or 2"
    );
}
