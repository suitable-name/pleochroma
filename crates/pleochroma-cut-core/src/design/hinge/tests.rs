use super::*;
use crate::{
    design::{ConstraintTier, ScheduleMeta},
    edit::Edit,
    preform::PreformSpec,
};
use pleochroma::geometry::meet_solver::MeetConstraint;

/// The standard round brilliant template in a rough deep enough that the preform never
/// touches the stone: every tier pinned, so it solves and closes on its own.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The tolerance for "at the ring's maximal radius" of a stone whose largest plane offset
/// is 1: `corner_resolution`'s 1e-5 of that.
const RES: f64 = 1e-5;

fn tier_named(design: &Design, name: &str) -> usize {
    design
        .tiers
        .iter()
        .position(|t| t.name == name)
        .unwrap_or_else(|| panic!("no tier named {name}"))
}

#[test]
fn a_kites_hinge_is_its_lowest_vertex() {
    let ring = [
        DVec3::new(1.0, 0.0, 0.0),
        DVec3::new(0.8, 0.3, 0.2),
        DVec3::new(0.6, 0.5, 0.0),
        DVec3::new(0.8, 0.3, -0.2),
    ];
    assert_eq!(
        hinge_of_ring(&ring, FacetSide::Crown, &[], RES),
        Some((DVec3::new(1.0, 0.0, 0.0), false))
    );
}

#[test]
fn a_crown_facets_hinge_is_the_midpoint_of_its_lowest_edge() {
    let ring = [
        DVec3::new(1.0, 0.1, -0.2),
        DVec3::new(1.0, 0.1, 0.2),
        DVec3::new(0.6, 0.5, 0.0),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&ring, FacetSide::Crown, &[], RES).unwrap();
    assert!(
        (hinge - DVec3::new(1.0, 0.1, 0.0)).length() < 1e-12,
        "{hinge}"
    );
    assert!(!wall_edge);
}

#[test]
fn a_facet_touching_a_wall_at_one_point_has_no_wall_edge() {
    let wall = [(DVec3::X, 1.0)];
    let ring = [
        DVec3::new(1.0, 0.02, 0.0),
        DVec3::new(0.8, 0.3, 0.2),
        DVec3::new(0.6, 0.5, 0.0),
        DVec3::new(0.8, 0.3, -0.2),
    ];
    assert_eq!(
        hinge_of_ring(&ring, FacetSide::Crown, &wall, RES),
        Some((DVec3::new(1.0, 0.02, 0.0), false))
    );
}

#[test]
fn a_pavilion_facets_hinge_is_the_midpoint_of_its_highest_edge() {
    let ring = [
        DVec3::new(1.0, -0.1, -0.2),
        DVec3::new(1.0, -0.1, 0.2),
        DVec3::new(0.0, -0.9, 0.0),
    ];
    let (hinge, _) = hinge_of_ring(&ring, FacetSide::Pavilion, &[], RES).unwrap();
    assert!(
        (hinge - DVec3::new(1.0, -0.1, 0.0)).length() < 1e-12,
        "{hinge}"
    );
}

#[test]
fn an_empty_ring_has_no_hinge() {
    assert_eq!(hinge_of_ring(&[], FacetSide::Crown, &[], RES), None);
}

#[test]
fn a_facet_on_a_wall_pivots_at_the_centroid_of_its_outline_vertices() {
    // Both wall vertices of this ring stand at the ring's maximal radius (hypot(1, 0.2)),
    // so they are the outline and the pivot is their centroid, whatever their heights.
    let wall = [(DVec3::X, 1.0)];
    let crown = [
        DVec3::new(1.0, 0.01, -0.2),
        DVec3::new(1.0, 0.03, 0.2),
        DVec3::new(0.7, 0.2, 0.0),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&crown, FacetSide::Crown, &wall, RES).unwrap();
    assert!(
        (hinge - DVec3::new(1.0, 0.02, 0.0)).length() < 1e-12,
        "{hinge}"
    );
    assert!(wall_edge);
    let pavilion = [
        DVec3::new(1.0, -0.01, -0.2),
        DVec3::new(1.0, -0.03, 0.2),
        DVec3::new(0.2, -0.8, 0.0),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&pavilion, FacetSide::Pavilion, &wall, RES).unwrap();
    assert!(
        (hinge - DVec3::new(1.0, -0.02, 0.0)).length() < 1e-12,
        "{hinge}"
    );
    assert!(wall_edge);
}

#[test]
fn only_the_wall_vertices_at_the_maximal_radius_are_the_outline() {
    // The wall x = 1 meets the ring at two vertices, but only the one at z = 0.2 is at
    // the ring's maximal radius: it alone is the outline, so the pivot is that corner,
    // even though the other wall vertex is higher.
    let wall = [(DVec3::X, 1.0)];
    let ring = [
        DVec3::new(1.0, 0.01, 0.2),
        DVec3::new(1.0, 0.05, 0.0),
        DVec3::new(0.7, 0.2, 0.0),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&ring, FacetSide::Crown, &wall, RES).unwrap();
    assert!(
        (hinge - DVec3::new(1.0, 0.01, 0.2)).length() < 1e-12,
        "{hinge}"
    );
    assert!(wall_edge, "two wall vertices still make a wall edge");
}

#[test]
fn corner_vertices_a_few_e_minus_7_apart_in_radius_are_one_outline() {
    // The two corner vertices of one wall edge differ in radius by the f32 noise of the
    // planes (measured up to 3e-7 of the stone's size): both are the outline.
    let wall = [(DVec3::X, 1.0)];
    let ring = [
        DVec3::new(1.0, 0.01, -0.2),
        DVec3::new(1.0, 0.03, 0.200_002),
        DVec3::new(0.7, 0.2, 0.0),
    ];
    let (hinge, _) = hinge_of_ring(&ring, FacetSide::Crown, &wall, RES).unwrap();
    assert!((hinge.y - 0.02).abs() < 1e-12, "{hinge}");
}

#[test]
fn a_ring_whose_wall_vertices_are_inside_its_maximal_radius_keeps_the_extreme_rule() {
    // A ring vertex off the wall stands farther out than both wall vertices, so the ring
    // has no outline wall vertex and pivots at its extreme wall vertex as before.
    let wall = [(DVec3::X, 1.0)];
    let ring = [
        DVec3::new(1.0, 0.01, 0.0),
        DVec3::new(1.0, 0.03, 0.05),
        DVec3::new(0.99, 0.2, 0.3),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&ring, FacetSide::Crown, &wall, RES).unwrap();
    assert_eq!(hinge, DVec3::new(1.0, 0.03, 0.05));
    assert!(wall_edge);
}

#[test]
fn a_vertex_within_the_stones_resolution_of_a_wall_is_on_it() {
    // Both vertices stand 5e-6 inside the plane: more than an absolute 1e-7, less than
    // the resolution of a stone whose largest plane offset is 1 (1e-5).
    let wall = [(DVec3::X, 1.0)];
    let ring = [
        DVec3::new(1.0 - 5e-6, 0.01, -0.2),
        DVec3::new(1.0 - 5e-6, 0.03, 0.2),
        DVec3::new(0.7, 0.2, 0.0),
    ];
    let (hinge, wall_edge) = hinge_of_ring(&ring, FacetSide::Crown, &wall, RES).unwrap();
    assert!(wall_edge, "two vertices on the wall make a wall edge");
    assert!((hinge.y - 0.02).abs() < 1e-12, "{hinge}");
}

#[test]
fn a_facet_that_misses_every_wall_ignores_them() {
    let wall = [(DVec3::X, 5.0)];
    let ring = [
        DVec3::new(0.9, 0.1, -0.2),
        DVec3::new(0.9, 0.1, 0.2),
        DVec3::new(0.6, 0.5, 0.0),
    ];
    let with_wall = hinge_of_ring(&ring, FacetSide::Crown, &wall, RES);
    let without = hinge_of_ring(&ring, FacetSide::Crown, &[], RES);
    assert_eq!(with_wall, without);
}

#[test]
fn mast_through_follows_the_asc_plane_convention() {
    // Crown, facing +x: n = (sin t, cos t, 0); through (1, 0.2, 0).
    let t = 30.0_f64.to_radians();
    let crown = mast_through(30.0, 0.0, FacetSide::Crown, DVec3::new(1.0, 0.2, 0.0));
    assert!((crown - 0.2_f64.mul_add(t.cos(), t.sin())).abs() < 1e-12);
    // Pavilion: n = (sin t, -cos t, 0); through (1, -0.2, 0).
    let pavilion = mast_through(-30.0, 0.0, FacetSide::Pavilion, DVec3::new(1.0, -0.2, 0.0));
    assert!((pavilion - 0.2_f64.mul_add(t.cos(), t.sin())).abs() < 1e-12);
    // Azimuth a quarter turn round: the radial direction is z.
    let quarter = mast_through(
        30.0,
        std::f64::consts::FRAC_PI_2,
        FacetSide::Crown,
        DVec3::new(0.0, 0.2, 1.0),
    );
    assert!((quarter - crown).abs() < 1e-12);
}

#[test]
fn the_original_angle_through_its_own_hinge_gives_back_the_solved_mast() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let hinges = tier_hinges(&design, &solved);
    let mut flat: Vec<usize> = [
        "Star",
        "Crown Main",
        "Upper Girdle",
        "Pavilion Main",
        "Lower Girdle",
    ]
    .iter()
    .map(|name| tier_named(&design, name))
    .collect();
    flat.sort_unstable();
    assert_eq!(hinges.keys().copied().collect::<Vec<_>>(), flat);
    for (tier_index, hinge) in &hinges {
        let tier = &design.tiers[*tier_index];
        let mast = mast_through(tier.angle_deg, hinge.azimuth_rad, hinge.side, hinge.point);
        assert!(
            (mast - solved[*tier_index].mast).abs() < 1e-5,
            "{}: through its own hinge {mast}, solved {}",
            tier.name,
            solved[*tier_index].mast
        );
    }
}

#[test]
fn the_table_the_girdle_and_the_culet_have_no_hinge() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let hinges = tier_hinges(&design, &solved);
    for name in ["Table", "Girdle", "Culet"] {
        assert!(
            !hinges.contains_key(&tier_named(&design, name)),
            "{name} must not have a hinge"
        );
    }
}

#[test]
fn hinge_points_are_the_points_of_the_hinges() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let hinges = tier_hinges(&design, &solved);
    let points = tier_hinge_points(&design, &solved);
    assert_eq!(hinges.len(), points.len());
    for (tier, hinge) in &hinges {
        assert_eq!(points[tier], hinge.point);
    }
}

#[test]
fn the_girdle_breaking_facets_hinge_on_the_girdle() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let hinges = tier_hinges(&design, &solved);
    // The girdle walls stand at a radius of 1.0 (the girdle facets' mast), so the
    // lowest point of an upper-girdle facet and the highest of a lower-girdle facet
    // sit on the girdle band, just either side of its middle.
    let upper = hinges[&tier_named(&design, "Upper Girdle")].point;
    let lower = hinges[&tier_named(&design, "Lower Girdle")].point;
    for point in [upper, lower] {
        let radius = point.x.hypot(point.z);
        assert!(radius > 0.95 && radius < 1.06, "radius {radius}");
        assert!(point.y.abs() < 0.1, "height {}", point.y);
    }
}

#[test]
fn a_main_facets_hinge_is_on_its_side_of_the_girdle() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let hinges = tier_hinges(&design, &solved);
    // A main facet meets the girdle-breaking facets (or touches the girdle at a point),
    // so its hinge sits within the girdle radius and near the girdle band, the crown
    // main's above the pavilion main's.
    let crown = hinges[&tier_named(&design, "Crown Main")].point;
    let pavilion = hinges[&tier_named(&design, "Pavilion Main")].point;
    for point in [crown, pavilion] {
        let radius = point.x.hypot(point.z);
        assert!(radius > 0.3 && radius < 1.06, "radius {radius}");
        assert!(point.y.abs() < 0.5, "height {}", point.y);
    }
    assert!(
        crown.y > pavilion.y,
        "crown hinge {} vs pavilion hinge {}",
        crown.y,
        pavilion.y
    );
}

#[test]
fn a_tilted_plane_through_the_hinge_keeps_the_hinge_on_it() {
    let mut design = brilliant();
    let solved = design.solve().unwrap();
    let hinges = tier_hinges(&design, &solved);
    for name in [
        "Crown Main",
        "Pavilion Main",
        "Upper Girdle",
        "Lower Girdle",
    ] {
        let tier_index = tier_named(&design, name);
        let hinge = hinges[&tier_index];
        let old_angle = design.tiers[tier_index].angle_deg;
        let new_angle = old_angle.signum().mul_add(3.0, old_angle);
        let mast = mast_through(new_angle, hinge.azimuth_rad, hinge.side, hinge.point);
        design
            .apply_edit(Edit::RetargetAngles {
                changes: vec![(tier_index, old_angle, new_angle)],
            })
            .unwrap();
        design
            .apply_edit(Edit::SetConstraint {
                index: tier_index,
                constraint: MeetConstraint::ScaleReference(mast),
            })
            .unwrap();
        let resolved = design.solve().unwrap();
        let planes = design.planes_from_solved(&resolved);
        let plane = tier_plane_ranges(&design, &resolved)[tier_index].start;
        let (normal, offset) = planes[plane];
        assert!(
            (normal.dot(hinge.point) - offset).abs() < 1e-5,
            "{name}: the hinge left its plane by {}",
            normal.dot(hinge.point) - offset
        );
    }
}

#[test]
fn plane_ranges_cover_every_tiers_facets_in_order() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let ranges = tier_plane_ranges(&design, &solved);
    assert_eq!(ranges.len(), design.tiers.len());
    let preform_len = design.preform.planes().len();
    assert_eq!(ranges[0].start, preform_len);
    for pair in ranges.windows(2) {
        assert_eq!(pair[0].end, pair[1].start);
    }
    for (tier, range) in design.tiers.iter().zip(&ranges) {
        assert_eq!(range.len(), tier.indices.len().max(1), "{}", tier.name);
    }
}

#[test]
fn plane_ranges_are_those_of_the_full_schedule_also_with_a_duplicate_plane() {
    // A tier that repeats a plane of an earlier tier contributes no plane of its own.
    let mut design = brilliant();
    let mut copy = design.tiers[tier_named(&design, "Crown Main")].clone();
    copy.name = "Copy".to_string();
    design.tiers.push(copy);
    let solved = design.solve().unwrap();
    let schedule = design.to_asc_schedule_from_solved(&solved);
    let boundaries = crate::manufacturability::facet_plane_boundaries(&design, &schedule);
    let preform_len = design.preform.planes().len();
    let mut start = 0;
    let expected: Vec<Range<usize>> = boundaries
        .iter()
        .map(|&end| {
            let range = preform_len + start..preform_len + end;
            start = end;
            range
        })
        .collect();
    let ranges = tier_plane_ranges(&design, &solved);
    assert_eq!(ranges, expected);
    assert!(
        ranges[design.tiers.len() - 1].is_empty(),
        "the copy has no plane"
    );
}

#[test]
fn every_facet_of_the_brilliant_is_alive_and_the_preform_is_untouched() {
    let design = brilliant();
    let solved = design.solve().unwrap();
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("the brilliant must close");
    };
    let masts = crate::design::AlignedMasts::new(&design, &solved).expect("aligned");
    let facets = solid_facets_in(&design, &masts, &planes, &mesh);
    assert_eq!(facets.preform_alive, 0);
    for (tier, counts) in design.tiers.iter().zip(&facets.tiers) {
        assert_eq!(counts.alive, counts.total, "{}", tier.name);
    }
    let table = &facets.tiers[tier_named(&design, "Table")];
    assert!(table.first_live_normal_y.unwrap() > 0.99);
    let culet = &facets.tiers[tier_named(&design, "Culet")];
    assert!(culet.first_live_normal_y.unwrap() < -0.99);
}
