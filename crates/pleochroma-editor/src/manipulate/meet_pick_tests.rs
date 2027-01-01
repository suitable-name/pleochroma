//! Tests for the pick-mode ring layout, hit test, keyboard order and wording.

use super::{
    meet_pick::{
        PickRing, PickRingKind, RING_HIT_RADIUS_PX, accessible_ring, blocked_text, hint_armed,
        hint_none_visible, hint_ring, hit_ring, join_names, pick_rings, plate_detail, step_ring,
        toast_cleared, toast_picked,
    },
    pick_mode::{PickChoice, PickMode, PickWorld},
    projection::{ScreenPoint, ScreenSize, project},
    target::camera_for_pose,
};
use glam::{DVec3, Vec3};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, MeetPickBlock, PickCorner, PickedFacet, PreformSpec,
    ScheduleMeta, TierId, TierMeetPick,
};
use pleochroma_solid::preview::{CameraPose, FrameGeometry, PickBuffer};
use std::sync::Arc;

const SIZE: u32 = 200;

fn pose() -> CameraPose {
    CameraPose {
        yaw: 0.0,
        pitch: 0.0,
        roll: 0.0,
        distance: 4.0,
        pan: [0.0, 0.0],
    }
}

fn frame(corners: &[(Vec3, &[u32])]) -> FrameGeometry {
    let (points, facets) = corners.iter().map(|&(p, ids)| (p, ids.to_vec())).unzip();
    FrameGeometry {
        corner_points: Arc::new(points),
        corner_facets: Arc::new(facets),
        facet_centroids: Arc::new(vec![Some(Vec3::ZERO); 5]),
        bounding_radius: 1.0,
        camera: pose(),
        size: (SIZE, SIZE),
        diagram: None,
        visible_tiers: None,
    }
}

fn pixel_of(p: Vec3) -> ScreenPoint {
    let size = ScreenSize::new(200.0, 200.0);
    let camera = camera_for_pose(pose()).expect("the test pose is a valid camera");
    project(&camera, p, size).expect("point is in front of the camera")
}

/// A pick buffer that holds `facet_id` in a 5 x 5 patch around each given pixel.
fn buffer_with(patches: &[(ScreenPoint, u32)]) -> PickBuffer {
    let mut pick = vec![0_u32; (SIZE * SIZE) as usize];
    for &(at, id) in patches {
        let (cx, cy) = (
            i64::from(pleochroma::cast::f32_to_i32(at.x.round())),
            i64::from(pleochroma::cast::f32_to_i32(at.y.round())),
        );
        for dy in -2..=2 {
            for dx in -2..=2 {
                let (x, y) = (cx + dx, cy + dy);
                if (0..i64::from(SIZE)).contains(&x) && (0..i64::from(SIZE)).contains(&y) {
                    let cell = usize::try_from(y * i64::from(SIZE) + x).expect("inside the frame");
                    pick[cell] = id + 1;
                }
            }
        }
    }
    PickBuffer::new(SIZE, SIZE, pick).expect("the buffer is SIZE x SIZE long")
}

fn facet(tier: u64, index: f64) -> PickedFacet {
    PickedFacet {
        tier: TierId(tier),
        index,
    }
}

fn corner(point: Vec3, tiers: &[usize], unnamed: Option<usize>) -> PickCorner {
    PickCorner {
        point: DVec3::new(f64::from(point.x), f64::from(point.y), f64::from(point.z)),
        tiers: tiers.to_vec(),
        pick: TierMeetPick {
            facets: [facet(1, 0.0), facet(2, 0.0), facet(3, 0.0)],
        },
        mast: 1.0,
        unnamed_tier: unnamed,
    }
}

fn names() -> Vec<String> {
    ["G1", "P1", "P2", "P3"].map(str::to_owned).to_vec()
}

/// Facets 1 and 4 are two different cuts of P1.
fn tier_of(id: u32) -> Option<usize> {
    [0, 1, 2, 3, 1].get(id as usize).copied()
}

fn ring(at: (f32, f32), depth: f32) -> PickRing {
    PickRing {
        corner: 0,
        at: ScreenPoint::new(at.0, at.1),
        depth,
        kind: PickRingKind::Valid,
        tiers: vec![0, 1, 2],
        names: vec!["G1".into(), "P1".into(), "P2".into()],
        unnamed_tier: None,
        facets: Vec::new(),
    }
}

#[test]
fn rings_sit_on_the_projected_corner_and_follow_the_screen_angle_order() {
    let a = Vec3::new(0.5, 0.0, 0.0); // right of centre
    let b = Vec3::new(-0.5, 0.0, 0.0); // left of centre
    let c = Vec3::new(0.0, -0.5, 0.0); // below centre
    let corners = [
        corner(a, &[0, 1, 2], None),
        corner(b, &[1, 2, 3], None),
        corner(c, &[0, 2, 3], None),
    ];
    let pick = buffer_with(&[(pixel_of(a), 1), (pixel_of(b), 2), (pixel_of(c), 3)]);
    let shown = frame(&[(a, &[0, 1, 2]), (b, &[1, 2, 3]), (c, &[0, 2, 3])]);
    let rings = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings.len(), 3);
    // Angle runs from the left (-pi) through the bottom (+pi/2 with y down) to the right.
    let order: Vec<usize> = rings.iter().map(|r| r.corner).collect();
    let expected = {
        let mut v = vec![0_usize, 1, 2];
        let centre = pixel_of(Vec3::ZERO);
        v.sort_by(|&i, &j| {
            let at = |k: usize| pixel_of([a, b, c][k]);
            let ang = |k: usize| {
                let (dx, dy) = centre.delta_to(at(k));
                dy.atan2(dx)
            };
            ang(i).total_cmp(&ang(j))
        });
        v
    };
    assert_eq!(order, expected);
    for r in &rings {
        let want = pixel_of([a, b, c][r.corner]);
        assert!(r.at.distance(want) < 1e-3);
        assert!(r.depth > 0.0);
    }
    // Repeated calls give the same order.
    let again = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings, again);
}

#[test]
fn a_corner_the_pick_buffer_does_not_show_is_dropped() {
    let a = Vec3::new(0.4, 0.1, 0.0);
    let b = Vec3::new(-0.4, 0.1, 0.0);
    let corners = [corner(a, &[0, 1, 2], None), corner(b, &[0, 1, 2], None)];
    // Only `a` has a facet of its tiers beside it; `b` shows a facet of tier 3.
    let pick = buffer_with(&[(pixel_of(a), 1), (pixel_of(b), 3)]);
    let shown = frame(&[(a, &[0, 1, 2]), (b, &[0, 2, 4])]);
    let rings = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].corner, 0);
    assert_eq!(rings[0].facets, vec![1]);
}

#[test]
fn a_ring_carries_the_facet_ids_of_its_tiers_at_the_corner() {
    let a = Vec3::new(0.5, 0.0, 0.0);
    let b = Vec3::new(-0.5, 0.0, 0.0);
    // Facet 1 (tier 1) lies at `a`, facet 2 (tier 2) at `b`.
    let pick = buffer_with(&[(pixel_of(a), 1), (pixel_of(b), 2)]);
    let corners = [corner(a, &[1, 2], None), corner(b, &[1, 2], None)];
    let shown = frame(&[(a, &[1, 2]), (b, &[2, 4])]);
    let rings = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings.len(), 2);
    let facets_of = |corner: usize| {
        rings
            .iter()
            .find(|ring| ring.corner == corner)
            .map(|ring| ring.facets.clone())
    };
    assert_eq!(facets_of(0), Some(vec![1]));
    assert_eq!(facets_of(1), Some(vec![2]));
    // A facet of a tier that is not at the corner does not count.
    let pick = buffer_with(&[(pixel_of(a), 3)]);
    let rings = pick_rings(
        &[corner(a, &[1, 2], None)],
        &frame(&[(a, &[1, 2, 3])]),
        &pick,
        &names(),
        tier_of,
        None,
        96,
    );
    assert!(rings.is_empty(), "tier 3 is not a tier of the corner");
}

/// One horizontal run centered on the projection of the origin.
fn centre_row(ids: &[u32]) -> PickBuffer {
    let mut pixels = vec![0; (SIZE * SIZE) as usize];
    let centre = (SIZE / 2 * SIZE + SIZE / 2) as usize;
    for (offset, &id) in ids.iter().enumerate() {
        pixels[centre - ids.len() / 2 + offset] = id + 1;
    }
    PickBuffer::new(SIZE, SIZE, pixels).expect("one full frame")
}

fn armed_table() -> PickMode {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design
        .apply_edit(Edit::SetConstraint {
            index: 0,
            constraint: MeetConstraint::MeetExisting,
        })
        .expect("the table can meet an existing corner");
    PickMode::arm(&design, 0, 1, 0, -1).expect("the table can be armed")
}

/// The world of `mode` as it was at arming.
fn unmoved(mode: &PickMode) -> PickWorld {
    let armed = mode.armed();
    armed.world(
        false,
        Some(armed.tier),
        armed.generation,
        armed.epoch,
        armed.parked,
    )
}

#[test]
fn a_same_tier_occluder_cannot_offer_a_pick_or_outline() {
    // The rear corner meets facet 4 of P1. Facet 1 of P1 belongs to the front corner.
    let rear = Vec3::ZERO;
    let front = Vec3::new(0.0, 0.0, 0.5);
    let at = ScreenPoint::new(100.0, 100.0);
    let shown = frame(&[(front, &[0, 1, 2]), (rear, &[0, 2, 4])]);
    let corners = [corner(rear, &[0, 1, 2], None)];
    let rings_for = |id| {
        let pick = centre_row(&[id]);
        pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96)
    };
    let mut mode = armed_table();
    assert_eq!(tier_of(1), Some(1));
    assert_eq!(tier_of(4), Some(1));

    assert!(mode.set_rings(rings_for(1), corners.len()));
    assert!(mode.rings().is_empty(), "P1 facet 1 hides the rear corner");
    assert_eq!(hit_ring(mode.rings(), at, RING_HIT_RADIUS_PX), None);
    assert!(!mode.step(1));
    assert_eq!(mode.choose(0, &unmoved(&mode)), PickChoice::Nothing);
    assert_eq!(mode.outline(), [] as [u32; 0]);

    // Change only the facet ID of the very same pixel.
    assert!(!mode.set_rings(rings_for(4), corners.len()));
    assert_eq!(mode.rings().len(), 1);
    let visible = &mode.rings()[0];
    assert_eq!(visible.corner, 0);
    assert_eq!(visible.at, at);
    assert_eq!(visible.kind, PickRingKind::Valid);
    assert_eq!(visible.facets, [4]);
    let hit = hit_ring(mode.rings(), at, RING_HIT_RADIUS_PX);
    assert_eq!(hit, Some(0));
    assert!(mode.light(hit));
    assert!(matches!(
        mode.choose(0, &unmoved(&mode)),
        PickChoice::Cut { corner: 0, .. }
    ));
    assert_eq!(mode.outline(), [4]);

    // The lit corner must lose its outline if the next frame hides it again.
    assert!(!mode.set_rings(rings_for(1), corners.len()));
    assert_eq!(mode.lit(), None);
    assert_eq!(mode.outline(), [] as [u32; 0]);
}

#[test]
fn mixed_hits_outline_only_visible_incident_facets_in_scan_order() {
    let shown = frame(&[(Vec3::ZERO, &[0, 2, 4])]);
    let corners = [corner(Vec3::ZERO, &[0, 1, 2], None)];
    // 1 shares a tier with 4, 3 is unrelated, 2 repeats and 0 has no visible pixel.
    let pick = centre_row(&[4, 1, 2, 2, 3]);
    let rings = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].facets, [4, 2]);
    let mut mode = armed_table();
    assert!(mode.set_rings(rings, corners.len()));
    assert!(mode.step(1));
    assert_eq!(mode.outline(), [4, 2]);
}

#[test]
fn nearby_corners_do_not_share_incidence_within_the_match_tolerance() {
    let a = Vec3::ZERO;
    let b = Vec3::new(0.0, 0.0, 5.0e-5);
    let corners = [corner(a, &[0, 1, 2], None), corner(b, &[0, 1, 2], None)];
    // Both points are within 1e-4 of each candidate and project to the same pixel.
    // Reverse the mesh order relative to the candidates to expose positional joins.
    let shown = frame(&[(b, &[0, 1, 2]), (a, &[0, 2, 4])]);
    for (id, expected_corner) in [(1, 1), (4, 0)] {
        let pick = centre_row(&[id]);
        let rings = pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96);
        assert_eq!(rings.len(), 1, "facet {id} belongs to just one corner");
        assert_eq!(rings[0].corner, expected_corner);
        assert_eq!(rings[0].facets, [id]);
    }

    // Small position discrepancies are allowed, but a missing row at the nearest
    // vertex must never make the farther vertex eligible.
    let near_a = [corner(b * 0.25, &[0, 1, 2], None)];
    let pick = centre_row(&[1, 4]);
    let rings = pick_rings(&near_a, &shown, &pick, &names(), tier_of, None, 96);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].facets, [4]);
    let missing = frame(&[(b, &[0, 1, 2]), (a, &[])]);
    assert_eq!(
        pick_rings(&near_a, &missing, &pick, &names(), tier_of, None, 96),
        [] as [PickRing; 0]
    );

    let midway = [corner(b * 0.5, &[0, 1, 2], None)];
    assert_eq!(
        pick_rings(&midway, &shown, &pick, &names(), tier_of, None, 96),
        [] as [PickRing; 0]
    );
}

#[test]
fn incomplete_or_misaligned_frame_data_cannot_offer_a_ring() {
    let corners = [corner(Vec3::ZERO, &[0, 1, 2], None)];
    let pick = centre_row(&[4]);
    let rings =
        |shown: &FrameGeometry| pick_rings(&corners, shown, &pick, &names(), tier_of, None, 96);
    let mut shown = frame(&[(Vec3::ZERO, &[0, 2, 4])]);
    assert_eq!(rings(&shown).len(), 1);
    assert_eq!(
        pick_rings(&corners, &shown, &pick, &names(), |_| None, None, 96),
        [] as [PickRing; 0]
    );
    assert_eq!(
        pick_rings(&corners, &shown, &pick, &names(), |_| Some(3), None, 96),
        [] as [PickRing; 0]
    );
    shown.corner_facets = Arc::new(vec![]);
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
    shown.corner_facets = Arc::new(vec![vec![]]);
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
    shown.corner_facets = Arc::new(vec![vec![0, 2, 4], vec![1]]);
    assert_eq!(rings(&shown), [] as [PickRing; 0]);

    let mut shown = frame(&[(Vec3::ZERO, &[0, 2, 4])]);
    shown.size.0 += 1;
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
    shown.size.0 = SIZE;
    shown.visible_tiers = Some(Arc::new(vec![true, false, true, true]));
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
    shown.visible_tiers = None;
    shown.facet_centroids = Arc::new(vec![None; 5]);
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
    shown.facet_centroids = Arc::new(vec![Some(Vec3::ZERO); 4]);
    assert_eq!(rings(&shown), [] as [PickRing; 0]);
}

#[test]
fn visibility_radius_uses_the_unrounded_projection() {
    let point = Vec3::new(0.001, 0.0, 0.0);
    let at = pixel_of(point);
    assert!(at.x > 100.0 && at.x < 100.5);
    assert!((at.y - 100.0).abs() < 1e-3);
    let shown = frame(&[(point, &[0, 2, 4])]);
    let corners = [corner(point, &[0, 1, 2], None)];
    let rings_at = |x| {
        let pick = buffer_with(&[(ScreenPoint::new(x, 100.0), 4)]);
        pick_rings(&corners, &shown, &pick, &names(), tier_of, None, 96)
    };
    // Each patch reaches exactly three pixels from the rounded centre. Only the
    // right patch (nearest x = 103) lies within three pixels of the projection.
    assert!(rings_at(95.0).is_empty(), "x = 97 is outside the disk");
    let rings = rings_at(105.0);
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].facets, [4]);
}

#[test]
fn a_facet_just_outside_the_visibility_radius_does_not_count() {
    let a = Vec3::new(0.0, 0.0, 0.0);
    let at = pixel_of(a);
    let far = ScreenPoint::new(at.x + 9.0, at.y);
    let pick = buffer_with(&[(far, 1)]);
    let rings = pick_rings(
        &[corner(a, &[1], None)],
        &frame(&[(a, &[1])]),
        &pick,
        &names(),
        tier_of,
        None,
        96,
    );
    assert_eq!(rings, [] as [PickRing; 0]);
}

#[test]
fn a_corner_that_is_not_a_corner_of_the_shown_mesh_is_dropped() {
    let a = Vec3::new(0.4, 0.1, 0.0);
    let pick = buffer_with(&[(pixel_of(a), 1)]);
    let elsewhere = Vec3::new(0.4, 0.1, 0.01);
    let rings = pick_rings(
        &[corner(a, &[1], None)],
        &frame(&[(elsewhere, &[1])]),
        &pick,
        &names(),
        tier_of,
        None,
        96,
    );
    assert_eq!(rings, [] as [PickRing; 0]);
}

#[test]
fn a_corner_behind_the_camera_is_dropped() {
    let behind = Vec3::new(0.0, 0.0, 10.0);
    let pick = centre_row(&[1]);
    let rings = pick_rings(
        &[corner(behind, &[1], None)],
        &frame(&[(behind, &[1])]),
        &pick,
        &names(),
        tier_of,
        None,
        96,
    );
    assert_eq!(rings, [] as [PickRing; 0]);
}

#[test]
fn unnamed_and_current_corners_get_their_own_kind() {
    let a = Vec3::new(0.4, 0.0, 0.0);
    let b = Vec3::new(-0.4, 0.0, 0.0);
    let mut unnamed = corner(a, &[1, 2, 3], Some(3));
    unnamed.pick.facets[0] = facet(4, 0.0);
    let picked = corner(b, &[0, 1, 2], None);
    let current = picked.pick;
    let pick = buffer_with(&[(pixel_of(a), 1), (pixel_of(b), 1)]);
    let rings = pick_rings(
        &[unnamed, picked],
        &frame(&[(a, &[1, 2, 3]), (b, &[0, 1, 2])]),
        &pick,
        &names(),
        tier_of,
        Some(&current),
        96,
    );
    let kind_of = |corner: usize| rings.iter().find(|r| r.corner == corner).unwrap().kind;
    assert_eq!(kind_of(0), PickRingKind::Unnamed);
    assert_eq!(kind_of(1), PickRingKind::Current);
    assert!(!rings.iter().find(|r| r.corner == 0).unwrap().pickable());
    assert_eq!(PickRingKind::Unnamed.code(), 1);
    assert_eq!(PickRingKind::Current.code(), 2);
    assert_eq!(PickRingKind::Valid.code(), 0);
}

fn ring_with_stored_pick(c: &PickCorner, stored: &TierMeetPick, gear: u32) -> PickRing {
    let mut rings = pick_rings(
        std::slice::from_ref(c),
        &frame(&[(Vec3::ZERO, &[1])]),
        &centre_row(&[1]),
        &names(),
        tier_of,
        Some(stored),
        gear,
    );
    assert_eq!(rings.len(), 1);
    rings.remove(0)
}

#[test]
fn a_stored_pick_at_a_full_turn_still_lights_its_corner_as_current() {
    let offered = corner(Vec3::ZERO, &[0, 1, 2], None);
    let mut stored = offered.pick;
    stored.facets.swap(0, 2);
    stored.facets[0].index = 96.0;
    assert_eq!(
        ring_with_stored_pick(&offered, &stored, 96).kind,
        PickRingKind::Current
    );
    assert_eq!(
        ring_with_stored_pick(&offered, &stored, 64).kind,
        PickRingKind::Valid
    );
    stored.facets[0].index = 1.0;
    assert_eq!(
        ring_with_stored_pick(&offered, &stored, 96).kind,
        PickRingKind::Valid
    );
    stored.facets[0] = stored.facets[1];
    assert_eq!(
        ring_with_stored_pick(&offered, &stored, 96).kind,
        PickRingKind::Valid
    );
}

#[test]
fn the_current_corner_stays_current_when_a_tier_there_loses_its_name() {
    let offered = corner(Vec3::ZERO, &[1, 2, 3], Some(3));
    let current = ring_with_stored_pick(&offered, &offered.pick, 96);
    assert_eq!(current.kind, PickRingKind::Current);
    assert_eq!(current.unnamed_tier, Some(3));
    assert!(!current.pickable());
    assert_eq!(
        hint_ring(&current, "C2", &names()),
        "C2 already meets the corner of P1, P2 and P3. Esc leaves pick mode."
    );
}

#[test]
fn a_current_ring_says_it_is_met_and_is_not_pickable() {
    let mut current = ring((0.0, 0.0), 1.0);
    current.kind = PickRingKind::Current;
    current.facets = vec![1];
    assert!(!current.pickable());
    assert_eq!(plate_detail(&current, "P3"), "P3 meets here");
    assert_eq!(
        hint_ring(&current, "P3", &names()),
        "P3 already meets the corner of G1, P1 and P2. Esc leaves pick mode."
    );
    let mut mode = armed_table();
    assert!(mode.set_rings(vec![current], 1));
    assert!(mode.light(Some(0)));
    assert_eq!(mode.outline(), [] as [u32; 0]);
    assert_eq!(
        mode.choose(0, &unmoved(&mode)),
        PickChoice::Leave(super::pick_mode::PickExit::Cancel)
    );
}

#[test]
fn pick_and_clear_tooltips_name_the_tier_and_explain_the_action() {
    assert_eq!(
        super::meet_pick::pick_button_tooltip("P3"),
        "Show the stone as it is before P3 is cut and click the corner P3 should meet. Shortcut: M."
    );
    assert_eq!(
        super::meet_pick::clear_button_tooltip("P3"),
        "Forget the picked corner. P3 keeps its named facets and meets their shallowest point."
    );
}

#[test]
fn a_current_pick_matches_in_any_facet_order() {
    let a = Vec3::new(0.3, 0.0, 0.0);
    let c = corner(a, &[0, 1, 2], None);
    let shuffled = TierMeetPick {
        facets: [c.pick.facets[2], c.pick.facets[0], c.pick.facets[1]],
    };
    let pick = buffer_with(&[(pixel_of(a), 1)]);
    let rings = pick_rings(
        &[c],
        &frame(&[(a, &[1])]),
        &pick,
        &names(),
        tier_of,
        Some(&shuffled),
        96,
    );
    assert_eq!(rings[0].kind, PickRingKind::Current);
}

#[test]
fn hit_ring_respects_the_radius() {
    let rings = [ring((100.0, 100.0), 4.0)];
    assert_eq!(
        hit_ring(&rings, ScreenPoint::new(108.0, 100.0), 12.0),
        Some(0)
    );
    assert_eq!(hit_ring(&rings, ScreenPoint::new(113.0, 100.0), 12.0), None);
    assert_eq!(hit_ring(&[], ScreenPoint::new(0.0, 0.0), 12.0), None);
}

#[test]
fn hit_ring_prefers_the_ring_nearest_the_camera_then_the_pointer() {
    let rings = [
        ring((100.0, 100.0), 5.0),
        ring((104.0, 100.0), 3.0),
        ring((101.0, 100.0), 3.0),
    ];
    // Rings 1 and 2 are nearer the camera than ring 0; ring 2 is nearer the pointer.
    assert_eq!(
        hit_ring(&rings, ScreenPoint::new(100.0, 100.0), 12.0),
        Some(2)
    );
    // A radius that reaches only ring 0 picks it whatever the depth.
    assert_eq!(
        hit_ring(&rings, ScreenPoint::new(89.0, 100.0), 11.5),
        Some(0)
    );
}

#[test]
fn step_ring_wraps_in_both_directions() {
    let rings = [
        ring((0.0, 0.0), 1.0),
        ring((1.0, 0.0), 1.0),
        ring((2.0, 0.0), 1.0),
    ];
    assert_eq!(step_ring(&rings, None, 1), Some(0));
    assert_eq!(step_ring(&rings, None, -1), Some(2));
    assert_eq!(step_ring(&rings, Some(0), 1), Some(1));
    assert_eq!(step_ring(&rings, Some(2), 1), Some(0));
    assert_eq!(step_ring(&rings, Some(0), -1), Some(2));
    assert_eq!(step_ring(&rings, Some(1), -1), Some(0));
    assert_eq!(step_ring(&rings, Some(9), 1), Some(0));
    assert_eq!(step_ring(&rings, None, 0), None);
    assert_eq!(step_ring(&[], None, 1), None);
}

#[test]
fn names_join_for_sentences() {
    let n = |s: &[&str]| s.iter().map(|x| (*x).to_owned()).collect::<Vec<_>>();
    assert_eq!(join_names(&n(&[])), "");
    assert_eq!(join_names(&n(&["P1"])), "P1");
    assert_eq!(join_names(&n(&["P1", "P2"])), "P1 and P2");
    assert_eq!(join_names(&n(&["P1", "P2", "G1"])), "P1, P2 and G1");
    assert_eq!(join_names(&n(&["A", "B", "C", "D"])), "A, B, C and D");
    let rings = pick_rings(
        &[corner(Vec3::ZERO, &[0, 1, 2], None)],
        &frame(&[(Vec3::ZERO, &[0])]),
        &centre_row(&[0]),
        &n(&["Girdle", "P1"]),
        tier_of,
        None,
        96,
    );
    assert_eq!(rings.len(), 1);
    assert_eq!(rings[0].names, ["Girdle", "P1", "#3"]);
}

/// Project one actual girdle/main corner with a visible facet of the girdle.
fn light_girdle_corner(mode: &mut PickMode, corner: &PickCorner) {
    let point = corner.point.as_vec3();
    let mut shown = frame(&[(point, &[0])]);
    shown.camera.distance = 12.0;
    let camera = camera_for_pose(shown.camera).expect("a valid camera");
    let at = project(&camera, point, ScreenSize::new(200.0, 200.0)).expect("in front");
    let rings = pick_rings(
        std::slice::from_ref(corner),
        &shown,
        &buffer_with(&[(at, 0)]),
        mode.names(),
        |_| Some(4),
        None,
        96,
    );
    assert_eq!(rings.len(), 1);
    assert!(mode.set_rings(rings, 1));
    assert!(mode.light(Some(0)));
}

#[test]
fn pick_mode_names_a_legacy_tier_like_the_meet_point_row() {
    let mut session = crate::test_support::brilliant_session();
    "1".clone_into(&mut session.design.tiers[5].name);
    "2".clone_into(&mut session.design.tiers[6].name);
    let corner = crate::test_support::girdle_main_corner(&session);
    let (mut mode, count) = crate::tier_label::probe::count_computations(|| {
        PickMode::arm(&session.design, 6, 1, 0, -1).expect("arm the lower girdle")
    });
    assert_eq!(count, 1);
    assert_eq!(mode.label(), "P2");
    light_girdle_corner(&mut mode, &corner);
    let ring = &mode.rings()[0];
    assert_eq!(ring.names, ["Girdle", "P1"]);
    assert_eq!(ring.plate_title(), "Girdle · P1");
    assert_eq!(
        plate_detail(ring, mode.label()),
        "Click to cut P2 to this corner"
    );
    assert_eq!(
        mode.hint(),
        "Corner of Girdle and P1. Click to cut P2 to it. Corner 1 of 1: Girdle and P1."
    );
    assert_eq!(
        mode.choose(0, &unmoved(&mode)),
        PickChoice::Cut {
            corner: 0,
            toast: "P2 now meets the corner of Girdle and P1.".to_owned(),
        }
    );

    assert!(
        session
            .pick_meet_corner(6, &corner)
            .expect("a named corner")
            .is_some()
    );
    let stored = MeetConstraint::MeetNamed(vec!["Girdle".to_owned(), "1".to_owned()]);
    assert_eq!(session.design.tiers[6].constraint, stored);
    let solved = session.design.solve().expect("the picked brilliant solves");
    let row = crate::view_model::meet_pick_row::meet_pick_row(&session.design, &solved, 6);
    assert!(
        matches!(row.chip.as_str(), "Girdle · P1" | "P1 · Girdle"),
        "{row:?}"
    );
    let mut again = PickMode::arm(&session.design, 6, 2, 0, -1).expect("arm the picked tier");
    assert!(again.set_rings(Vec::new(), 2));
    assert_eq!(
        again.note(),
        "Click a ringed corner in the view. Girdle and P1 meet in 2 corners; the pick says which one."
    );
    assert!(session.clear_meet_pick(6).unwrap().is_some());
    assert_eq!(session.design.tiers[6].constraint, stored);
    assert_eq!(
        toast_cleared(again.label()),
        "P2 no longer has a picked corner."
    );
}

#[test]
fn a_blank_tiers_display_code_does_not_make_its_corner_pickable() {
    let mut session = crate::test_support::brilliant_session();
    session.design.tiers[5].name.clear();
    let corner = crate::test_support::girdle_main_corner(&session);
    assert_eq!(corner.unnamed_tier, Some(5));
    let mut mode = PickMode::arm(&session.design, 6, 1, 0, -1).expect("arm the lower girdle");
    assert_eq!(mode.label(), "Lower Girdle");
    light_girdle_corner(&mut mode, &corner);
    let ring = &mode.rings()[0];
    assert_eq!(ring.plate_title(), "Girdle · P1");
    assert_eq!(ring.kind, PickRingKind::Unnamed);
    assert!(!ring.pickable());
    assert_eq!(
        mode.hint(),
        "P1 has no name. Name it to pick this corner. Corner 1 of 1: Girdle and P1."
    );
    assert_eq!(mode.choose(0, &unmoved(&mode)), PickChoice::Nothing);
    assert_eq!(mode.outline(), [] as [u32; 0]);
    assert!(session.pick_meet_corner(6, &corner).is_err());
    assert!(session.design.tier_meet_pick(6).is_none());
}

#[test]
fn texts_match_the_contract() {
    let mut r = ring((0.0, 0.0), 1.0);
    r.names = vec!["P1".into(), "P2".into(), "G1".into()];
    assert_eq!(r.plate_title(), "P1 \u{b7} P2 \u{b7} G1");
    assert_eq!(
        hint_ring(&r, "P3", &names()),
        "Corner of P1, P2 and G1. Click to cut P3 to it."
    );
    assert_eq!(plate_detail(&r, "P3"), "Click to cut P3 to this corner");
    r.kind = PickRingKind::Current;
    assert_eq!(plate_detail(&r, "P3"), "P3 meets here");
    r.kind = PickRingKind::Unnamed;
    r.unnamed_tier = Some(4);
    assert_eq!(
        hint_ring(&r, "P3", &names()),
        "#5 has no name. Name it to pick this corner."
    );
    assert_eq!(
        hint_armed("P3"),
        "Pick the corner P3 is cut to: click a ringed corner. The stone is shown as it is \
         before P3 is cut. Esc cancels."
    );
    assert_eq!(
        hint_none_visible("P3"),
        "No corner P3 can meet is on this side. Orbit the stone, or press Esc."
    );
    assert_eq!(
        toast_picked("P3", &["P1".into(), "P2".into(), "G1".into()]),
        "P3 now meets the corner of P1, P2 and G1."
    );
    assert_eq!(toast_cleared("P3"), "P3 no longer has a picked corner.");
    assert_eq!(accessible_ring(2, 9, &r), "Corner 3 of 9: P1, P2 and G1.");
    assert_eq!(
        blocked_text(MeetPickBlock::NothingCutBefore, "P1", "crown"),
        "Nothing is cut before P1, so there is no corner to pick."
    );
    assert_eq!(
        blocked_text(MeetPickBlock::SoleBlockAnchor, "P1", "crown"),
        "P1 is the only tier that sets the size of the crown. Give another crown tier an \
         exact scale value first."
    );
    assert_eq!(
        blocked_text(MeetPickBlock::SizingTier, "P1", "crown"),
        "P1 sets the stone's size and cannot meet a corner."
    );
}
