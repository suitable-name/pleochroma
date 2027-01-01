//! Why a plan is refused: each reason comes back as its own value, from both builders, in the
//! order of the checks.

use crate::{
    cutting_mode::{
        PlanRefusal, build_plan, build_plan_with_default, tests_support::round_brilliant,
    },
    solve_policy::{solve_cancellably, tests::over_the_plane_cap, too_many_planes_message},
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy, SolvedTier};
use pleochroma_cut_core::{Design, PreformSpec, ScheduleMeta};
use std::sync::atomic::AtomicBool;

/// The refusal of `design` with `solved`, the same from both builders.
fn refused(design: &Design, solved: &[SolvedTier]) -> PlanRefusal {
    let plain = build_plan(design, solved, &[]).expect_err("refused");
    let with_default =
        build_plan_with_default(design, solved, &[], None).expect_err("refused with a default");
    assert_eq!(plain, with_default);
    plain
}

fn unsolved(names: &[&str]) -> PlanRefusal {
    PlanRefusal::Unsolved(names.iter().map(|&name| name.to_owned()).collect())
}

#[test]
fn every_refusal_of_a_plan_names_its_own_reason() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    assert!(build_plan(&design, &solved, &[]).is_ok());

    let empty = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        Vec::new(),
    );
    assert_eq!(refused(&empty, &[]), PlanRefusal::NoTiers);
    assert_eq!(
        refused(&empty, &solved),
        PlanRefusal::NoTiers,
        "the first check wins"
    );
    assert_eq!(refused(&design, &[]), PlanRefusal::SolveMismatch);
    assert_eq!(refused(&design, &solved[1..]), PlanRefusal::SolveMismatch);

    let mut failed = solved.clone();
    failed[0].strategy = SolveStrategy::Failed;
    assert!(failed[0].mast.is_finite());
    assert_eq!(refused(&design, &failed), unsolved(&["Table"]));

    for mast in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut nonfinite = solved.clone();
        nonfinite[0].mast = mast;
        assert_eq!(
            refused(&design, &nonfinite),
            unsolved(&["Table"]),
            "mast {mast}"
        );
    }

    let mut two = solved;
    two[0].strategy = SolveStrategy::Failed;
    two[2].strategy = SolveStrategy::Failed;
    assert_eq!(refused(&design, &two), unsolved(&["Table", "Crown Main"]));
}

#[test]
fn a_design_above_the_plane_limit_is_refused_with_the_numbers_when_there_are_any() {
    let mut design = over_the_plane_cap();
    let solved = solve_cancellably(&design, &AtomicBool::new(false)).expect("the fallback");
    let message = too_many_planes_message(&design).expect("over the limit");
    assert_eq!(
        refused(&design, &solved),
        PlanRefusal::TooManyPlanes(message)
    );

    let anchor = design
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "G")
        .expect("the anchor");
    anchor.constraint = MeetConstraint::MeetExisting;
    assert_eq!(
        refused(&design, &solved),
        PlanRefusal::too_many_planes(None)
    );
}

#[test]
fn a_design_with_tool_cuts_only_or_flat_tiers_only_has_a_plan() {
    let mut tool_cuts = Design::concave_fixture();
    tool_cuts.tiers.clear();
    tool_cuts.tier_ids.clear();
    assert!(build_plan(&tool_cuts, &[], &[]).is_ok());
}
