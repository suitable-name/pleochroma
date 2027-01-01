//! Resource refusals through real concave resolution and measurement entry points.

use super::*;
use crate::manufacturability::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning, check_concave_tools,
};
use pleochroma::geometry::{brep::MAX_PLANES, stone_metrics::SolidStatus};

const REFUSAL: ConcaveResolveError =
    ConcaveResolveError::Incomplete(SolidIncompleteReason::ResourceLimit);

#[test]
fn oversized_concave_resolution_is_incomplete_instead_of_open() {
    let mut design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let good = design
        .concave_tools_from_solved(&solved)
        .expect("reference tools");
    assert_ne!(good.0.len(), 0);

    let teeth = i32::try_from(MAX_PLANES + 32).unwrap();
    // Distinct normals from a single densely indexed girdle trigger the cap even after
    // removing the preform. The already supplied masts remain aligned with the same tiers.
    design.meta.gear_teeth = teeth;
    design.tiers[0].indices = (0..teeth).map(f64::from).collect();
    let planes = design.planes_from_solved(&solved);
    let preform_count = design.preform.plane_count();
    assert!(planes.len() - preform_count > MAX_PLANES);

    assert_eq!(
        resolve_tiers_on_planes_in(
            design.concave_frame,
            &planes[preform_count..],
            &design.concave_tiers,
            teeth,
            design.meta.gear_index_offset,
        )
        .expect_err("oversized arrangements must refuse placement"),
        REFUSAL,
    );
    assert_eq!(design.geometry_from_solved(&solved).unwrap_err(), REFUSAL);
    assert_eq!(
        design.facet_geometry_from_solved(&solved).unwrap_err(),
        REFUSAL
    );
    assert_eq!(
        design.measure_from_solved_geom(&solved).unwrap_err(),
        REFUSAL
    );
    assert!(matches!(
        design.status_from_solved_geom(&solved),
        Ok(SolidStatus::Incomplete {
            reason: SolidIncompleteReason::ResourceLimit,
        })
    ));
    assert_eq!(
        check_concave_tools(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2),
        [ManufacturabilityWarning::GeometryIncomplete {
            reason: SolidIncompleteReason::ResourceLimit,
        }],
    );

    design.concave_tiers.clear();
    assert_eq!(
        design
            .concave_tools_from_solved(&solved)
            .expect("tool-free designs need no placement")
            .0
            .len(),
        0
    );
    assert_eq!(
        design.measure_from_solved_geom(&solved).unwrap_err(),
        REFUSAL
    );
}

#[test]
fn checked_carved_metrics_preserve_a_refusal_while_no_tool_metrics_pass_through() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let (planes, tools, _) = design
        .geometry_from_solved(&solved)
        .expect("reference geometry");
    let flat = measure_solid_checked(&planes).expect("reference arrangement");
    assert!(flat.is_some());
    let oversized = vec![planes[0]; MAX_PLANES + 1];

    assert_eq!(
        Design::carved_metrics_checked(flat, &oversized, &tools),
        Err(SolidIncompleteReason::ResourceLimit)
    );
    assert_eq!(
        Design::carved_metrics_checked(flat, &oversized, &[]),
        Ok(flat)
    );
    assert!(Design::carved_metrics(flat, &oversized, &tools).is_none());
}
