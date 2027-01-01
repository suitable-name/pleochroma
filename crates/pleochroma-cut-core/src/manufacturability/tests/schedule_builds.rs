//! How many schedules and preform plane lists the flat checks build.

use super::*;
use pleochroma::geometry::stone_metrics::{build_solid_mesh, measure_solid};

/// The deep crown facet cut away by a shallower table: its planes have no ring, so the vanishing
/// check looks for a coincident plane.
fn engulfed() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(tier(
        "Deep",
        30.0,
        MeetConstraint::ScaleReference(0.95),
        &[0.0, 24.0, 48.0, 72.0],
    ));
    design
        .tiers
        .push(tier("T", 0.0, MeetConstraint::ScaleReference(0.2), &[]));
    design
}

/// A closed design with one table facet and nothing vanishing.
fn plain() -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design
        .tiers
        .push(tier("T", 0.0, MeetConstraint::ScaleReference(0.3), &[]));
    design
}

/// The builds the flat checks of `design` make: `(schedules, preform plane lists, warnings)`.
fn builds_of_the_flat_checks(design: &Design) -> (usize, usize, Vec<ManufacturabilityWarning>) {
    let solved = solved(design);
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("the fixture closes");
    };
    let metrics = measure_solid(&planes);
    let schedules = Design::full_schedule_build_count();
    let preforms = PreformSpec::plane_build_count();
    let warnings = check_manufacturability_flat_with_geometry(
        design,
        &solved,
        Some(&mesh),
        metrics.as_ref(),
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    (
        Design::full_schedule_build_count() - schedules,
        PreformSpec::plane_build_count() - preforms,
        warnings,
    )
}

/// The flat checks of a design with nothing to look for build one schedule and no preform
/// plane list (the count of planes is read from the preform, not from a built list).
#[test]
fn the_flat_checks_of_a_plain_design_build_one_schedule_and_no_preform_planes() {
    let (schedules, preforms, warnings) = builds_of_the_flat_checks(&plain());
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(schedules, 1);
    assert_eq!(preforms, 0);
}

/// The self-meshing entry builds one schedule for its planes and its flat checks together
/// (it built one for the planes and a second inside the flat checks), and the same warnings as
/// the entry that is handed the geometry.
#[test]
fn the_self_meshing_check_builds_one_schedule() {
    for design in [plain(), engulfed()] {
        let solved = solved(&design);
        let before = Design::full_schedule_build_count();
        let warnings =
            check_manufacturability(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
        assert_eq!(Design::full_schedule_build_count() - before, 1);
        let (_, _, flat_warnings) = builds_of_the_flat_checks(&design);
        assert_eq!(warnings, flat_warnings, "no concave tier adds a warning");
    }
}

/// A vanishing facet makes the check list the planes to look for a coincident one; that
/// list is built from the schedule the checks already hold, so the checks still build one
/// schedule (they built a second one) and one preform plane list.
#[test]
fn the_vanishing_check_builds_its_plane_list_from_the_schedule_it_holds() {
    let (schedules, preforms, warnings) = builds_of_the_flat_checks(&engulfed());
    assert!(
        warnings
            .iter()
            .any(|w| matches!(w, ManufacturabilityWarning::VanishingFacet { .. })),
        "{warnings:?}"
    );
    assert_eq!(schedules, 1);
    assert_eq!(preforms, 1);
}
