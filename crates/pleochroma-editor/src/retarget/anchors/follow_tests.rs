//! Tests of following a neighbour's plane at the stone's own scale and of re-anchoring a
//! design that has fewer tiers than the analysed stone.

use super::*;
use crate::retarget::{
    CrownShift,
    test_fixtures::{brilliant, tier_named},
    tests::plan_for,
    validity::analyze,
};

use super::tests::quartz;

/// `design` scaled by `factor`: its preform block and every `ScaleReference` mast.
fn scaled(design: &Design, factor: f64) -> Design {
    let mut scaled = design.clone();
    scaled.preform.half_width *= factor;
    scaled.preform.depth *= factor;
    for tier in &mut scaled.tiers {
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast *= factor;
        }
    }
    scaled
}

/// The height `y` where the plane `(normal, offset)` crosses the vertical line above
/// `(x, z)`.
fn height_above(normal: DVec3, offset: f64, x: f64, z: f64) -> f64 {
    (offset - normal.x.mul_add(x, normal.z * z)) / normal.y
}

/// The plane of `tier`'s range in `analysis` whose horizontal normal points most nearly
/// along `direction`.
fn plane_along(analysis: &StoneAnalysis, tier: usize, direction: DVec3) -> (DVec3, f64) {
    let horizontal = |normal: DVec3| DVec3::new(normal.x, 0.0, normal.z).normalize();
    analysis.ranges[tier]
        .clone()
        .map(|index| analysis.planes[index])
        .max_by(|a, b| {
            horizontal(a.0)
                .dot(direction)
                .total_cmp(&horizontal(b.0).dot(direction))
        })
        .expect("the tier has planes")
}

#[test]
fn a_main_facet_follows_its_break_facet_on_a_stone_a_hundred_times_the_size() {
    let design = scaled(&brilliant(), 100.0);
    let original = analyze(&design, true).expect("every tier is pinned");
    let resolution = corner_resolution(&original.planes);
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let (candidate, _) = anchored_candidate(&design, &plan, &original).unwrap();
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    let hinge = original.hinges[&main];
    assert_ne!(
        candidate.tiers[main].angle_deg.to_bits(),
        design.tiers[main].angle_deg.to_bits(),
        "the plan turns the pavilion main"
    );

    // The break facet whose original plane passes through the main's hinge.
    let break_normal = original.ranges[lower]
        .clone()
        .map(|index| original.planes[index])
        .find(|(normal, offset)| (normal.dot(hinge.point) - offset).abs() <= resolution)
        .map(|(normal, _)| normal)
        .expect("the pivot lies on a break facet's plane");

    // The solved candidate's own planes: the main facet's and that break facet's. Both
    // must cross the vertical line above the main's hinge at one height.
    let solved = analyze(&candidate, false).expect("the anchored candidate solves and closes");
    let main_direction = DVec3::new(hinge.azimuth_rad.cos(), 0.0, hinge.azimuth_rad.sin());
    let main_plane = plane_along(&solved, main, main_direction);
    let break_direction = DVec3::new(break_normal.x, 0.0, break_normal.z);
    let lower_plane = plane_along(&solved, lower, break_direction);
    let (x, z) = (hinge.point.x, hinge.point.z);
    let main_height = height_above(main_plane.0, main_plane.1, x, z);
    let lower_height = height_above(lower_plane.0, lower_plane.1, x, z);
    assert!(
        (main_height - lower_height).abs() <= resolution,
        "above ({x}, {z}) the main plane is at {main_height} and the break plane at \
         {lower_height}, {resolution} allowed"
    );
}

#[test]
fn the_follow_tolerance_is_the_corner_resolution() {
    let design = brilliant();
    let original = analyze(&design, true).expect("every tier is pinned");
    let resolution = corner_resolution(&original.planes);
    assert!(resolution > 0.0);
    let plan = plan_for(&design, &quartz(), CrownShift::default(), &[]);
    let (candidate, _) = anchored_candidate(&design, &plan, &original).unwrap();
    let main = tier_named(&design, "Pavilion Main");
    let lower = tier_named(&design, "Lower Girdle");
    let hinge = original.hinges[&main];
    let (normal, offset) = original.ranges[lower]
        .clone()
        .map(|index| original.planes[index])
        .find(|(normal, offset)| (normal.dot(hinge.point) - offset).abs() <= resolution)
        .expect("the pivot lies on a break facet's plane");
    let mut moved = BTreeMap::new();
    moved.insert(
        lower,
        MovedPlane {
            angle_deg: candidate.tiers[lower].angle_deg,
            side: FacetSide::Pavilion,
            mast: scale_reference_mast(&candidate, lower).expect("the lower girdle is pinned"),
        },
    );
    assert_eq!(moved.len(), 1);
    // A pivot moved along the plane's normal by `shift` lies `off + shift * |normal|^2` off
    // the plane.
    let off = normal.dot(hinge.point) - offset;
    let squared = normal.length_squared();
    let at = |distance: f64| TierHinge {
        point: hinge.point + ((distance - off) / squared) * normal,
        ..hinge
    };

    for distance in [0.5 * resolution, -0.5 * resolution] {
        let hinge_at = at(distance);
        let after = follow_neighbours(&hinge_at, main, &original, &moved, resolution);
        assert_ne!(
            after, hinge_at.point,
            "a pivot {distance} off the plane is followed"
        );
        assert_eq!(after.x, hinge_at.point.x);
        assert_eq!(after.z, hinge_at.point.z);
    }
    for distance in [2.0 * resolution, -2.0 * resolution] {
        let hinge_at = at(distance);
        assert_eq!(
            follow_neighbours(&hinge_at, main, &original, &moved, resolution),
            hinge_at.point,
            "a pivot {distance} off the plane is left where it is"
        );
    }
}

#[test]
fn a_split_stone_with_more_tiers_than_the_design_does_not_panic() {
    let original = analyze(&brilliant(), true).expect("the original stone closes");
    let mut design = brilliant();
    design.tiers.truncate(6);
    assert!(
        original
            .hinges
            .keys()
            .any(|&index| index >= design.tiers.len()),
        "the split stone has a hinge for a tier the design lacks"
    );
    let split = original.split_at_girdle(0.01);
    let (_, anchors) = anchored_candidate_split(&design, &[], &split, 0.005)
        .expect("a design with fewer tiers is still re-anchored");
    assert!(
        anchors
            .iter()
            .all(|anchor| anchor.tier_index < design.tiers.len())
    );
    assert!(!anchors.is_empty(), "the design's own hinges are anchored");
}
