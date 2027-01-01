use super::*;
use crate::{
    compare_view::{
        session::{CompareOrigin, CompareSession, Renderer, TracedProgress, status_text},
        strip::SessionMetrics,
    },
    solve_policy::design_to_gpu_planes_from_solved,
};
use pleochroma::optics::raytracer::FacetFinish;

/// The concave fixture (`Design::concave_fixture`), and the same design with its concave
/// tiers cleared.
fn concave_design() -> Design {
    Design::concave_fixture()
}

fn concave_design_cleared() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers.clear();
    design
}

#[test]
fn a_concave_side_keeps_its_tools_and_a_planar_side_keeps_exactly_its_planes() {
    let session = CompareSession::build(
        input(concave_design(), "concave"),
        input(round_brilliant(), "planar"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (before, planar) = pair(&session);
    assert!(before.is_solved());
    assert!(
        !before.stone.tools.is_empty(),
        "the groove and the dimple are placed"
    );
    assert!(!before.tools_dropped);
    // A planar side: no tools, and the planes are bit for bit the planar conversion's.
    assert!(planar.stone.tools.is_empty() && planar.stone.placements.is_empty());
    assert!(!planar.tools_dropped);
    let solved = planar.solved.as_deref().expect("solves");
    assert_eq!(
        planar.stone.planes,
        design_to_gpu_planes_from_solved(&round_brilliant(), solved)
    );
}

#[test]
fn the_concave_stone_keeps_the_flat_planes_and_a_radius_no_larger_than_the_flat_twin() {
    let session = CompareSession::build(
        input(concave_design(), "concave"),
        input(concave_design_cleared(), "flat"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    // The flat planes are the same on both sides; only the tools differ.
    let (before, after) = pair(&session);
    assert_eq!(before.stone.planes, after.stone.planes);
    assert_eq!(after.stone.tools.len(), 0);
    // The session radius is still the stone's own: finite, positive, and no larger than the
    // flat stone's (tools only remove material).
    let carved = before.bounding_radius.expect("closes");
    let flat = after.bounding_radius.expect("closes");
    assert!(carved > 0.0 && carved <= flat + 1e-9, "{carved} vs {flat}");
}

#[test]
fn the_figures_of_a_concave_stone_differ_from_its_flat_twin() {
    let session = CompareSession::build(
        input(concave_design(), "concave"),
        input(concave_design_cleared(), "flat"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let metrics = SessionMetrics::measure(&session);
    let strip = metrics.strip(90);
    assert_eq!(
        strip.rows.len(),
        6,
        "both sides are measured: the five table-up figures and Contrast"
    );
    assert_eq!(strip.rows[5].label, "Contrast");
    assert!(
        strip.rows.iter().any(|row| row.before != row.after),
        "the tools change at least one figure: {:?}",
        strip.rows
    );
}

#[test]
fn a_side_whose_concave_tiers_could_not_be_placed_says_so() {
    let mut session = CompareSession::build(
        input(concave_design(), "a"),
        input(round_brilliant(), "b"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    assert_eq!(
        status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48),
        "Solid View",
        "a placed concave side needs no extra text"
    );
    session.before.as_mut().expect("built").tools_dropped = true;
    let status = status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48);
    assert!(
        status
            .contains("Before: its concave tiers could not be placed, so the flat stone is shown"),
        "{status}"
    );
    assert!(!status.contains("After:"), "{status}");
}

#[test]
fn a_frosted_girdle_reaches_the_compare_side() {
    let mut frosted = round_brilliant();
    frosted.render_effects.girdle_frosted = true;
    let session = CompareSession::build(
        input(frosted, "frosted"),
        input(round_brilliant(), "polished"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (before, after) = pair(&session);
    assert!(before.girdle_frosted);
    assert!(!after.girdle_frosted);
    assert!(
        before.finishes().contains(&FacetFinish::Frosted),
        "the frosted girdle reaches the side's finishes"
    );
    assert!(
        !after.finishes().contains(&FacetFinish::Frosted),
        "the polished side stays polished"
    );
}
