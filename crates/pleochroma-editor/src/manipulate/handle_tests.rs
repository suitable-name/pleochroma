//! Tests for which handles a facet offers and which facet of a tier carries them.

use super::*;
use crate::test_support::tier_with_indices as tier;
use glam::Vec3;
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::Camera};

/// A table that lists an index has no index handle: turning a facet on the axis changes
/// nothing. A facet whose centroid lies closer to the axis than a tenth of the handle
/// length offers none either, since the turn has no usable gain; a crown main still does.
#[test]
fn a_table_that_lists_an_index_offers_no_index_handle() {
    let camera = Camera::new(0.5, 0.4, 2.4, 42.0).expect("a fixed pose is a valid camera");
    let size = ScreenSize::new(640.0, 480.0);
    let table = tier("T", 0.0, &[96.0], MeetConstraint::ScaleReference(0.3));
    let frame = FacetFrame::from_tier(&table, 96.0, 96, Vec3::new(0.0, 0.3, 0.0));
    let layout = handle_layout(&frame, &camera, size, 0.35).expect("in view");
    assert!(!layout.usable(HandleKind::Index));
    assert_ne!(
        hit_test(&layout, layout.index_tip, HANDLE_HIT_RADIUS_PX),
        Some(HandleKind::Index)
    );
    assert_eq!(layout.pixels_per_tooth.to_bits(), 0.0_f32.to_bits());
    let s = DragStart {
        kind: HandleKind::Index,
        start_angle_deg: 0.0,
        start_mast: 0.3,
        pointer: layout.anchor,
        layout,
        dead_zone_px: 0.0,
    };
    let moved = ScreenPoint::new(
        50.0_f32.mul_add(layout.index_dir.0, layout.anchor.x),
        50.0_f32.mul_add(layout.index_dir.1, layout.anchor.y),
    );
    assert_eq!(
        drag_value(&s, moved, SnapMode::Coarse),
        DragValue::IndexTeeth(0)
    );

    // A facet close to the axis: its wheel radius 0.02 is below a tenth of the handle
    // length (0.035), so the index turn has no usable gain.
    let crown = tier("C1", 34.5, &[24.0], MeetConstraint::ScaleReference(0.5));
    let frame = FacetFrame::from_tier(&crown, 24.0, 96, Vec3::new(0.02, 0.4, 0.0));
    let layout = handle_layout(&frame, &camera, size, 0.35).expect("in view");
    assert!(!layout.usable(HandleKind::Index));
    assert_eq!(layout.pixels_per_tooth.to_bits(), 0.0_f32.to_bits());

    // A crown main well away from the axis keeps its index handle.
    let frame = FacetFrame::from_tier(&crown, 24.0, 96, Vec3::new(0.5, 0.4, 0.0));
    let layout = handle_layout(&frame, &camera, size, 0.35).expect("in view");
    assert!(layout.usable(HandleKind::Index));
    assert!(layout.pixels_per_tooth > 0.0);
}

#[test]
fn pick_facet_prefers_the_remembered_facet_then_the_nearest_usable_one() {
    let candidates = [
        (4_u32, ScreenPoint::new(100.0, 100.0)),
        (7, ScreenPoint::new(300.0, 100.0)),
        (9, ScreenPoint::new(150.0, 100.0)),
    ];
    let tier_of = |id: u32| match id {
        4 | 5 | 7 | 9 => Some(2),
        _ => None,
    };
    let near = ScreenPoint::new(90.0, 100.0);
    // The remembered facet wins when it is a usable candidate, even when farther away.
    assert_eq!(
        target::pick_facet(Some(7), 2, &candidates, tier_of, near),
        Some(7)
    );
    // A remembered facet that is not usable (hidden or off screen), or belongs to another
    // tier, gives way to the nearest candidate.
    assert_eq!(
        target::pick_facet(Some(5), 2, &candidates, tier_of, near),
        Some(4)
    );
    assert_eq!(
        target::pick_facet(Some(7), 1, &candidates, tier_of, near),
        Some(4)
    );
    // Nothing remembered: nearest to the frame centre.
    assert_eq!(
        target::pick_facet(None, 2, &candidates, tier_of, near),
        Some(4)
    );
    // The nearest one wins, also when it is not the first of the list.
    assert_eq!(
        target::pick_facet(None, 2, &candidates, tier_of, ScreenPoint::new(290.0, 100.0)),
        Some(7)
    );
    // Ties go to the lower facet id.
    let tied = ScreenPoint::new(125.0, 100.0);
    assert_eq!(
        target::pick_facet(None, 2, &candidates, tier_of, tied),
        Some(4)
    );
    // No usable facet of the tier: nothing to anchor on.
    assert_eq!(target::pick_facet(Some(7), 2, &[], tier_of, near), None);
}
