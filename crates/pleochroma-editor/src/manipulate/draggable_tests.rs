//! Which handles a view lets the cutter drag, at the limit of the foreshortening rule.
//!
//! The depth handle's screen length is the facet normal's share across the line of sight, so
//! it is draggable while the normal is more than `asin(0.3)` (17.46 degrees) off that line.

use super::{
    FacetFrame, HandleAvailability, HandleKind, HandleLayout, ScreenPoint, ScreenSize,
    handle_layout, hit_test,
    target::{draggable_handles, hit_kind},
};
use glam::Vec3;
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::Camera};
use pleochroma_cut_core::ConstraintTier;

/// The layout of a crown facet on the camera's axis whose normal is `off_deg` degrees off the
/// line of sight. The levers are short against the camera distance, so perspective moves the
/// lengths by about a hundredth only.
fn facet_seen_off_axis(off_deg: f64) -> HandleLayout {
    let camera = Camera::new(0.0, 0.0, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let tier = ConstraintTier {
        angle_deg: 90.0 - off_deg,
        name: "C1".to_owned(),
        indices: vec![24.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let frame = FacetFrame::from_tier(&tier, 24.0, 96, Vec3::new(0.0, 0.0, 0.5));
    let cos = pleochroma::cast::f64_to_f32(off_deg.to_radians().cos());
    assert!(
        (frame.normal.z - cos).abs() < 1e-4,
        "the facet faces the camera: {:?}",
        frame.normal
    );
    handle_layout(&frame, &camera, ScreenSize::new(4000.0, 3000.0), 0.02).expect("in view")
}

#[test]
fn the_depth_handle_is_draggable_just_past_the_limit_and_not_just_short_of_it() {
    let past = facet_seen_off_axis(18.5);
    assert_eq!(past.draggable(), HandleAvailability::ALL);
    assert_eq!(
        hit_test(&past, past.depth_tip, 1.0),
        Some(HandleKind::Depth)
    );

    let short = facet_seen_off_axis(16.5);
    let without_depth = HandleAvailability {
        depth: false,
        ..HandleAvailability::ALL
    };
    assert_eq!(short.draggable(), without_depth);
    assert_eq!(hit_test(&short, short.depth_tip, 1.0), None);
    // A drag under way keeps its handle.
    assert_eq!(
        without_depth.including(Some(HandleKind::Depth)),
        HandleAvailability::ALL
    );
}

#[test]
fn a_tier_without_index_positions_or_a_free_angle_loses_those_handles_only() {
    let layout = facet_seen_off_axis(40.0);
    let shown = draggable_handles(&layout, true, false);
    assert_eq!(
        shown,
        HandleAvailability {
            angle: false,
            depth: true,
            index: false,
        }
    );
    assert_eq!(hit_kind(&layout, true, layout.index_tip, 1.0), None);
}

/// A Diagram panel's levers have fixed pixel lengths, so a lever clipped short beside a long
/// one is still draggable. Fails when the 3D foreshortening rule judges a panel layout: the
/// angle handle the panel draws is then dead.
#[test]
fn a_short_lever_on_a_diagram_panel_stays_draggable() {
    let mut layout = facet_seen_off_axis(40.0);
    layout.anchor = ScreenPoint::new(100.0, 100.0);
    layout.angle_tip = ScreenPoint::new(126.0, 100.0);
    layout.depth_tip = ScreenPoint::new(300.0, 100.0);
    layout.index_tip = ScreenPoint::new(100.0, 196.0);
    assert!(!layout.usable(HandleKind::Angle), "too short in a 3D view");
    layout.fitted = true;
    assert_eq!(layout.draggable(), HandleAvailability::ALL);
}
