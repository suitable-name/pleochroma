//! The mesh and the measures of one stone come from ONE arrangement walk.
//!
//! A walk is the all-pairs, all-triples vertex enumeration of the stone's planes, the cost of
//! every assessment. The tests count walks through `arrangement_walk_count`, never time.

use super::*;
use crate::{
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy},
    optimize::{LookBaseline, LookGuard},
};
use pleochroma::geometry::{meet_solver::SolveControl, stone_metrics::arrangement_walk_count};

/// The standard brilliant in the editor's `block(2, 1, 4)` rough.
fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// The geometry gate walks the candidate's stone planes once, for mesh and measures
/// together. Before the shared walk it walked them twice (`build_solid_mesh`, then
/// `measure_solid`).
#[test]
fn the_gate_walks_the_stone_once_for_mesh_and_measures() {
    let design = brilliant();
    let baseline = MeetPreservationBaseline::capture(&design).expect("the brilliant captures");
    let control = SolveControl::default();

    let before = arrangement_walk_count();
    solve_checked_controlled(&design, &control).expect("the brilliant solves");
    let solving = arrangement_walk_count() - before;

    let before = arrangement_walk_count();
    baseline
        .validate_controlled(&design, PreservationPolicy::OPTIMIZE, &control)
        .expect("the unchanged design passes its own gate");
    let validating = arrangement_walk_count() - before;

    assert_eq!(
        validating - solving,
        1,
        "one walk for the mesh and the measures of the validated stone"
    );
}

/// The proportions of a solved design walk its stone once. Before the shared walk
/// `stone_proportions` built the mesh and then measured the solid, 2 walks.
#[test]
fn the_proportions_walk_the_stone_once() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");

    let before = arrangement_walk_count();
    let proportions = design
        .stone_proportions(&solved)
        .expect("the brilliant closes");
    let walks = arrangement_walk_count() - before;

    assert_eq!(
        walks, 1,
        "mesh and measures of the proportions share one walk"
    );
    assert!(proportions.table_percent.is_some(), "the walk did measure");
}

/// The manufacturability check of a planar stone arranges it once, for the mesh, the
/// metrics and the vertices of every flat check (no concave tiers, so no carved stone follows).
#[test]
fn the_manufacturability_check_walks_a_planar_stone_once() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");

    let before = arrangement_walk_count();
    let _warnings = crate::manufacturability::check_manufacturability(
        &design,
        &solved,
        crate::manufacturability::DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
    );
    let walks = arrangement_walk_count() - before;

    assert_eq!(walks, 1, "one flat walk serves every check");
}

/// A cold manufacturability check of the concave fixture costs the same on every call,
/// and more than one walk (the carved walks come on top of the flat one). That there is
/// exactly one flat walk is pinned in `manufacturability::concave_checks::walk_tests`.
///
/// The concave warnings sit in a process-wide static cache (`CONCAVE_WARNINGS_CACHE`, four
/// entries, no reset entry point), so what ran earlier could warm it. The cache key holds the
/// facet-area threshold, so each call here passes a threshold no other test uses: its first
/// call is a miss whatever ran before. A second
/// call with a different unique threshold must cost exactly the same as the first: the cold
/// count does not depend on the cache's history. No warm (cache hit) call is asserted: parallel
/// tests can evict the four-entry cache between two calls, and a test must not depend on that.
#[test]
fn the_concave_manufacturability_cost_is_the_same_on_every_cold_call() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let walks = |threshold: f64| {
        let before = arrangement_walk_count();
        let _warnings =
            crate::manufacturability::check_manufacturability(&design, &solved, threshold);
        arrangement_walk_count() - before
    };

    let cold = walks(1.234_567e-4);
    let cold_again = walks(2.345_678e-4);

    assert!(
        cold > 1,
        "the carved walks come on top of the flat walk: {cold}"
    );
    assert_eq!(
        cold, cold_again,
        "a cold check costs the same whatever ran before"
    );
}

/// The look report of a solved design walks its stone once; the proportions it reports
/// come from the walk that built the mesh.
#[test]
fn the_look_report_walks_the_stone_once() {
    let design = brilliant();
    let solved = design.solve().expect("the brilliant solves");
    let look = LookBaseline::measure_solved(&design, &solved).expect("the brilliant measures");

    let before = arrangement_walk_count();
    let report = look
        .report_for_solved(&LookGuard::DEFAULT, &design, &solved)
        .expect("the brilliant closes");
    let walks = arrangement_walk_count() - before;

    assert_eq!(walks, 1, "mesh and proportions share one walk");
    assert!(report.kept, "the unchanged design keeps its look");
}
