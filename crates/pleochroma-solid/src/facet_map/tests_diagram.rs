//! The cheater offset in the 2D diagram.
//!
//! A cheater offset applied in `Design::planes_from_solved` reaches the diagram: the panels
//! project the mesh's own vertices, and only the decorative index-wheel ticks recompute an
//! azimuth. These tests render a plain and a cheatered diagram of the round-brilliant fixture
//! and compare the two frames facet by facet.

use super::{
    tests::{map_of, standard_round_brilliant_design},
    *,
};
use crate::diagram2d::{DiagramConfig, DiagramFrame, DiagramStyle, render_diagram};
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh};
use pleochroma_cut_core::Design;
use std::collections::BTreeSet;

/// The side of the square diagram frames, in pixels.
const SIDE: u32 = 300;

/// The closed mesh of `planes`; `what` names the fixture when it does not close.
fn closed_mesh(planes: &[(DVec3, f64)], what: &str) -> SolidMesh {
    match build_solid_mesh(planes) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("{what} fixture must close: {other:?}"),
    }
}

/// The diagram of the stone `planes` bound, with the wheel of `design`.
fn diagram_of(design: &Design, planes: &[(DVec3, f64)], what: &str) -> DiagramFrame {
    let config = DiagramConfig {
        width: SIDE,
        height: SIDE,
        gear_teeth: design.meta.gear_teeth_abs(),
        gear_index_offset: design.meta.gear_index_offset,
        symmetry_order: design.meta.symmetry_order,
        mirror: design.meta.mirror,
    };
    render_diagram(
        &closed_mesh(planes, what),
        &config,
        &DiagramStyle::default(),
    )
}

/// Every facet id painted at a pixel where `a` and `b` differ, in either frame. A facet
/// whose edge shrank shows up as the other frame's facet id there, and vice versa.
fn facets_at_differing_pixels(a: &DiagramFrame, b: &DiagramFrame) -> BTreeSet<usize> {
    let mut touched = BTreeSet::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let left = a.pick_at(x, y).map(|id| id as usize);
            let right = b.pick_at(x, y).map(|id| id as usize);
            if left != right {
                touched.extend(left);
                touched.extend(right);
            }
        }
    }
    touched
}

/// The ids of the facets of `map` whose tier satisfies `keep`.
fn facets_of_tiers_where(map: &FacetMap, keep: impl Fn(usize) -> bool) -> BTreeSet<usize> {
    (0..map.facet_count())
        .filter(|&id| map.tier_of(id).is_some_and(&keep))
        .collect()
}

/// A cheater offset on Crown Main moves the pixels of Crown Main's own facets and of no tier
/// that shares no plane with it.
///
/// Fails when the diagram stops reading the already-rotated planes `planes_from_solved`
/// produces (the own facets would not move), or when the rotation leaks into a facet it does
/// not touch.
#[test]
fn cheater_offset_moves_only_its_own_tiers_facets_in_the_2d_diagram() {
    let mut design = standard_round_brilliant_design();
    let cheatered_tier = design
        .tiers
        .iter()
        .position(|t| t.name == "Crown Main")
        .expect("fixture must have a Crown Main tier");
    // Tiers sharing no plane with Crown Main must render identically whichever way the
    // cheater offset is set. Its neighbours (Star, Upper Girdle) are excluded: a rotation
    // also moves their shared edge, so their pixels legitimately change.
    let unrelated_tier_names = ["Table", "Girdle", "Pavilion Main", "Lower Girdle", "Culet"];

    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let plain_planes = design.planes_from_solved(&solved);
    design.cheater_offsets_deg.insert(cheatered_tier, 0.5);
    let cheatered_planes = design.planes_from_solved(&solved);
    // The rotation must change the planes: the core crate tests cover this in depth, and
    // asserting it here stops the test passing when nothing differed.
    assert_ne!(
        plain_planes, cheatered_planes,
        "the cheater offset must change at least one plane"
    );

    let touched = facets_at_differing_pixels(
        &diagram_of(&design, &plain_planes, "plain"),
        &diagram_of(&design, &cheatered_planes, "cheatered"),
    );
    let unrelated = facets_of_tiers_where(&map, |tier| {
        unrelated_tier_names.contains(&design.tiers[tier].name.as_str())
    });
    let own = facets_of_tiers_where(&map, |tier| tier == cheatered_tier);
    assert!(!unrelated.is_empty() && !own.is_empty());

    assert!(
        !touched.is_disjoint(&own),
        "the cheatered tier's own facet(s) must visibly move in the diagram -- if this fails, \
         the diagram is not reading the already-rotated planes `Design::planes_from_solved` \
         produces"
    );
    assert!(
        touched.is_disjoint(&unrelated),
        "a cheater offset on Crown Main must not move any pixel belonging to a tier that \
         shares no plane with it"
    );
}
