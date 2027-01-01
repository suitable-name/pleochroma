//! Tests for the Slice tool's snapped facet, its tangency mast and the provisional tier it
//! becomes and names before insertion, on a wheel with and without a gear index offset.

use super::*;
use crate::test_support::tier_with_indices as tier;
use glam::Vec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, PreformSpec, ScheduleMeta, expected_orbit};

fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

#[test]
fn snap_to_gear_finds_the_nearest_tooth_and_angle_step() {
    // 41 degrees crown, 0.7 degrees of azimuth off tooth 24 (a tooth is 3.75 degrees).
    let theta = 41.0_f32.to_radians();
    let phi = 90.7_f32.to_radians();
    let n = Vec3::new(
        theta.sin() * phi.cos(),
        theta.cos(),
        theta.sin() * phi.sin(),
    );
    let snapped = snap_to_gear(n, 96, 0.0, 0.1);
    assert_eq!(snapped.index, 24.0);
    assert_eq!(snapped.angle_deg, 41.0);
    let expected = super::tests::drawn_normals(41.0, &[24.0], 0.0, 96);
    assert_eq!(expected.len(), 1, "one plane at angle 41");
    assert_eq!(bits(snapped.normal(96, 0.0)), bits(expected[0]));

    let theta = 41.34_f32.to_radians();
    let n = Vec3::new(theta.sin(), theta.cos(), 0.0);
    assert!((snap_to_gear(n, 96, 0.0, 0.1).angle_deg - 41.3).abs() < 1e-9);
    assert!((snap_to_gear(n, 96, 0.0, 0.5).angle_deg - 41.5).abs() < 1e-9);
}

#[test]
fn snap_to_gear_wraps_the_index_and_signs_the_angle_by_hemisphere() {
    let theta = 40.0_f32.to_radians();
    let phi = (-3.75_f32).to_radians();
    let n = Vec3::new(
        theta.sin() * phi.cos(),
        -theta.cos(),
        theta.sin() * phi.sin(),
    );
    let pavilion = snap_to_gear(n, 96, 0.0, 0.1);
    assert_eq!(pavilion.index, 95.0);
    assert_eq!(pavilion.angle_deg, -40.0);

    let culet = snap_to_gear(Vec3::new(1e-4, -1.0, 0.0).normalize(), 96, 0.0, 0.1);
    assert!(culet.angle_deg == 0.0 && culet.angle_deg.is_sign_negative());
    let table = snap_to_gear(Vec3::new(1e-4, 1.0, 0.0).normalize(), 96, 0.0, 0.1);
    assert!(table.angle_deg == 0.0 && table.angle_deg.is_sign_positive());
    assert!(table.index.is_sign_positive());
}

#[test]
fn a_slice_on_a_wheel_with_an_index_offset_lands_on_the_dragged_azimuth() {
    // Index 24 on a wheel offset by 3 teeth is drawn three teeth round the wheel, at tooth
    // 27; snapping the drawn normal must give back the stored tooth 24 and the same plane.
    let facet = tier("X", 41.0, &[24.0], MeetConstraint::MeetExisting);
    let n = FacetFrame::from_tier_with_offset(&facet, 24.0, 3.0, 96, Vec3::ZERO).normal;
    let snapped = snap_to_gear(n, 96, 3.0, 0.1);
    assert_eq!(snapped.index, 24.0);
    assert_eq!(snapped.angle_deg, 41.0);
    assert_eq!(bits(snapped.normal(96, 3.0)), bits(n));
}

#[test]
fn a_planned_slice_on_an_offset_wheel_starts_at_zero_depth() {
    let corners = gesture_tests::corners();
    let mut design = Design::fresh(PreformSpec::cylinder(96, 1.5, 1.0, 1.5), 96, 8, 1.54);
    design.tiers = vec![tier(
        "P1",
        -41.0,
        &[0.0, 12.0, 24.0, 36.0],
        MeetConstraint::ScaleReference(0.7),
    )];
    design.meta.gear_index_offset = 3.0;
    let plan = provisional::plan_slice(
        &gesture_tests::slice_line(),
        SliceSide::Right,
        &corners,
        &design,
        true,
    )
    .expect("a long line has a plane");
    let gear = design.meta.gear_teeth_abs();
    let offset = design.meta.gear_index_offset;
    let normal = plan.snapped.normal(gear, offset);
    // The rebuilt normal is the plane the tier will have on the design's own wheel.
    let wheel =
        FacetFrame::from_tier_with_offset(&plan.tier, plan.snapped.index, offset, gear, Vec3::ZERO);
    assert_eq!(bits(normal), bits(wheel.normal));
    let without_offset = FacetFrame::from_tier(&plan.tier, plan.snapped.index, gear, Vec3::ZERO);
    assert_ne!(
        bits(normal),
        bits(without_offset.normal),
        "the gear index offset turns the facet round the stone"
    );
    let MeetConstraint::ScaleReference(mast) = plan.tier.constraint else {
        panic!("a sliced tier is pinned by a scale reference");
    };
    assert_eq!(mast.to_bits(), tangency_mast(normal, &corners).to_bits());
}

#[test]
fn tangency_mast_is_the_farthest_corner_along_the_normal() {
    let mut corners = Vec::new();
    for x in [-0.5_f32, 0.5] {
        for y in [-0.5_f32, 0.5] {
            for z in [-0.5_f32, 0.5] {
                corners.push(Vec3::new(x, y, z));
            }
        }
    }
    assert_eq!(tangency_mast(Vec3::X, &corners), 0.5);
    assert_eq!(tangency_mast(Vec3::X, &[]), 1.0);
}

#[test]
fn slice_tier_expands_the_symmetric_orbit_or_keeps_one_index() {
    let meta = ScheduleMeta::standard_round_brilliant();
    let snapped = SnappedFacet {
        angle_deg: 41.0,
        index: 6.0,
    };
    let existing = vec!["C1".to_string()];

    let symmetric = slice_tier(&snapped, 0.8, &meta, true, &existing);
    assert_eq!(symmetric.indices, expected_orbit(6.0, 8, true, 96));
    assert!(symmetric.indices.len() > 1);
    assert_eq!(symmetric.name, "C2");
    assert_eq!(symmetric.angle_deg, 41.0);
    assert_eq!(symmetric.constraint, MeetConstraint::ScaleReference(0.8));
    assert!(symmetric.imported_meet.is_none() && symmetric.original_notes.is_none());
    assert_eq!(symmetric.detached, Vec::<f64>::new());

    let single = slice_tier(&snapped, 0.8, &meta, false, &existing);
    assert_eq!(single.indices, vec![6.0]);
}

#[test]
fn a_slice_at_zero_degrees_is_one_plane_whatever_the_symmetric_switch() {
    let meta = ScheduleMeta::standard_round_brilliant();
    for angle_deg in [0.0_f64, -0.0] {
        for symmetric in [true, false] {
            let snapped = SnappedFacet {
                angle_deg,
                index: 6.0,
            };
            let tier = slice_tier(&snapped, 0.8, &meta, symmetric, &[]);
            assert!(
                tier.indices.is_empty(),
                "angle {angle_deg}, symmetric {symmetric}: {:?}",
                tier.indices
            );
            assert_eq!(tier.angle_deg.to_bits(), angle_deg.to_bits());
        }
    }
}

#[test]
fn the_snapped_normal_follows_a_turned_index() {
    let committed = gesture_tests::committed_design();
    let mut slice = gesture_tests::build(&committed);
    let angle = slice.snapped.angle_deg;
    let index = slice.snapped.index;
    let gear = slice.design.meta.gear_teeth_abs();
    assert_eq!(gear, 96);
    assert!(slice.apply_step(Step::Teeth(2)).is_some());
    let turned = (index + 2.0).rem_euclid(f64::from(gear));
    assert_eq!(slice.snapped.index, turned);
    let expected = super::tests::drawn_normals(angle, &[turned], 0.0, gear);
    assert_eq!(expected.len(), 1, "one plane at the turned index");
    assert_eq!(bits(slice.snapped.normal(gear, 0.0)), bits(expected[0]));
}

#[test]
fn an_appended_slice_tier_takes_its_code_in_place() {
    let mut design = gesture_tests::committed_design();
    design.tiers[0].name = "Pavilion Main".to_owned();
    let plan = provisional::plan_slice(
        &gesture_tests::slice_line(),
        SliceSide::Right,
        &gesture_tests::corners(),
        &design,
        true,
    )
    .expect("a long line has a plane");
    // P1 is available as a name, but the committed pavilion main is cut first.
    assert_eq!(plan.tier.name, "P2");
    let (provisional, index) = provisional::with_provisional_tier(&design, plan.tier.clone())
        .expect("the slice tier appends");
    assert_eq!(provisional.tier_codes().flat[index].code, "P2");
    assert_eq!(provisional.tiers[index], plan.tier);
    assert_eq!(provisional.tiers.len(), design.tiers.len() + 1);
}

#[test]
fn an_authored_slice_keeps_a_free_block_name_that_differs_from_its_code() {
    let mut design = gesture_tests::committed_design();
    design.tiers[0].name = "Pavilion Main".into();
    design.ensure_tier_ids();
    let before = design.clone();
    let mut authored = provisional::plan_slice(
        &gesture_tests::slice_line(),
        SliceSide::Right,
        &gesture_tests::corners(),
        &design,
        true,
    )
    .unwrap()
    .tier;
    assert_eq!(authored.name, "P2");
    authored.name = "P1".into();
    let (appended, index) = provisional::with_provisional_tier(&design, authored.clone()).unwrap();
    assert_eq!(appended.tiers[index], authored);
    assert_eq!(appended.tier_codes().flat[index].code, "P2");
    assert_eq!(appended.tier_id_at(index), Some(design.peek_next_tier_id()));
    assert_eq!(appended.next_tier_id, design.next_tier_id + 1);
    assert_eq!(design, before);
    assert_eq!(design.tier_ids, before.tier_ids);
    assert_eq!(design.next_tier_id, before.next_tier_id);
}

#[test]
fn a_planned_code_cannot_capture_a_stored_meet_through_its_numeric_alias() {
    let mut design = gesture_tests::committed_design();
    design.tiers[0].name = "Pavilion Main".into();
    design.tiers[0].imported_meet = Some(MeetConstraint::MeetNamed(vec!["2".into()]));
    let before = design.clone();
    let line = gesture_tests::slice_line();
    let corners = gesture_tests::corners();
    // The preferred code P2 also answers to 2. P1 leaves that token unbound.
    let plan = provisional::plan_slice(&line, SliceSide::Right, &corners, &design, true).unwrap();
    assert_eq!(plan.tier.name, "P1");
    let slice =
        provisional::ProvisionalSlice::build(line, SliceSide::Right, corners, &design, 7, true)
            .unwrap();
    assert_eq!(slice.tier(), Some(&plan.tier));
    let inputs = slice.design.meet_tier_inputs();
    let resolver = pleochroma::geometry::meet_solver::MeetNameResolver::new(&inputs);
    assert_eq!(
        resolver.resolve_token("2"),
        pleochroma::geometry::meet_solver::TokenResolution::Unresolved
    );
    assert_eq!(design, before);
    assert_eq!(design.tier_ids, before.tier_ids);
    assert_eq!(design.next_tier_id, before.next_tier_id);
}

#[test]
fn naming_in_place_adds_no_tier() {
    let mut design = gesture_tests::committed_design();
    design.tiers.push(tier(
        "Zzz",
        -38.0,
        &[0.0],
        MeetConstraint::ScaleReference(0.5),
    ));
    let index = design.tiers.len() - 1;
    design.ensure_tier_ids();
    let ids = design.tier_ids.clone();
    let next_tier_id = design.next_tier_id;
    name_like_its_code(&mut design, index);
    assert_eq!(design.tiers.len(), index + 1);
    assert_eq!(design.tier_ids, ids);
    assert_eq!(design.next_tier_id, next_tier_id);
    assert_eq!(design.tiers[0].name, "P1");
    assert_eq!(design.tiers[index].name, "P2");
    assert_eq!(
        design.tiers[index].name,
        design.tier_codes().flat[index].code
    );
}

#[test]
fn a_code_that_collides_keeps_the_free_name() {
    let mut design = gesture_tests::committed_design();
    design.tiers[0].name = "P1 / P2 /".to_owned();
    let plan = provisional::plan_slice(
        &gesture_tests::slice_line(),
        SliceSide::Right,
        &gesture_tests::corners(),
        &design,
        true,
    )
    .expect("a long line has a plane");
    assert_eq!(plan.tier.name, "P3", "the free block name avoids the alias");
    let (provisional, index) =
        provisional::with_provisional_tier(&design, plan.tier).expect("the slice tier appends");
    assert_eq!(provisional.tier_codes().flat[index].code, "P2");
    assert_eq!(provisional.tiers[index].name, "P3");
}
