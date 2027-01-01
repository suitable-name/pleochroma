//! A scoring-only worker must use a complete, usable solve exactly as supplied.

use super::{
    Cancelled, NoStoneReason, ScoreOutcome, ScoredDesign, SweepOptions, score_design,
    score_design_with_profiles, score_prepared_design_with_profiles,
    test_support::{diamond, rbc},
};
use crate::{
    rating::PreparedStone,
    solve_policy::{solve_cancellably, tests::over_the_plane_cap},
};
use pleochroma::{
    geometry::meet_solver::{SolveStrategy, SolvedTier},
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::Design;
use std::sync::atomic::AtomicBool;

/// The scored design of an outcome that scored.
fn scored(outcome: Result<ScoreOutcome, Cancelled>) -> ScoredDesign {
    match outcome {
        Ok(ScoreOutcome::Scored(scored)) => *scored,
        Ok(ScoreOutcome::NoStone(reason)) => panic!("the design scores: {reason}"),
        Err(Cancelled) => panic!("not cancelled"),
    }
}

/// Every scoring entry refuses the supplied solve with one reason, which it returns.
fn assert_rejected(design: &Design, solved: &[SolvedTier]) -> NoStoneReason {
    let material = diamond();
    let options = SweepOptions {
        tilt_average: true,
        workers: 1,
    };
    let cancel = AtomicBool::new(false);
    let outcome =
        score_design(design, Some(solved), &material, &options, &cancel).expect("not cancelled");
    let ScoreOutcome::NoStone(reason) = outcome else {
        panic!("invalid solve reached optical scoring");
    };
    assert_eq!(
        score_design_with_profiles(design, Some(solved), &material, &options, &cancel),
        Ok(ScoreOutcome::NoStone(reason.clone()))
    );
    let gem = GemMaterial::diamond();
    assert_eq!(
        score_prepared_design_with_profiles(design, solved, &gem, &options, &cancel),
        Ok(ScoreOutcome::NoStone(reason.clone()))
    );
    let stopped = AtomicBool::new(true);
    assert_eq!(
        score_prepared_design_with_profiles(design, solved, &gem, &options, &stopped),
        Err(Cancelled)
    );
    assert_eq!(
        score_design(design, Some(solved), &material, &options, &stopped),
        Err(Cancelled)
    );
    assert_eq!(
        score_design_with_profiles(design, Some(solved), &material, &options, &stopped),
        Err(Cancelled)
    );
    let Err(message) = PreparedStone::new(design, solved) else {
        panic!("invalid solve reached optical preparation");
    };
    assert_eq!(
        message,
        reason.to_string(),
        "the preparation's sentence is the reason's sentence"
    );
    reason
}

#[test]
fn supplied_masts_must_be_aligned_finite_and_successful() {
    let design = rbc();
    let solved = design.solve().expect("the template solves");
    let short = &solved[1..];
    assert_eq!(assert_rejected(&design, short), NoStoneReason::StaleSolve);
    assert_eq!(
        NoStoneReason::StaleSolve.to_string(),
        "The solve is out of date: solve the design again."
    );

    let mut failed = solved.clone();
    failed[0].strategy = SolveStrategy::Failed;
    assert_eq!(
        assert_rejected(&design, &failed),
        NoStoneReason::TiersNotPlaced(1)
    );
    assert_eq!(
        NoStoneReason::TiersNotPlaced(1).to_string(),
        "The solver could not place 1 tier."
    );

    for mast in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut nonfinite = solved.clone();
        nonfinite[0].mast = mast;
        assert!(
            assert_rejected(&design, &nonfinite)
                .to_string()
                .contains("mast height")
        );
    }
}

#[test]
fn plane_limit_target_placeholders_never_rate_even_as_finite_anchors() {
    let design = over_the_plane_cap();
    let mut solved = solve_cancellably(&design, &AtomicBool::new(false)).expect("fallback");
    assert!(matches!(solved[0].strategy, SolveStrategy::Failed));
    assert!(
        assert_rejected(&design, &solved)
            .to_string()
            .contains("plane limit")
    );

    // An older fallback can present the target's storage depth as a real anchor.
    for tier in &mut solved {
        tier.strategy = SolveStrategy::ScaleReference;
        tier.mast = 0.0;
        tier.detail.clear();
    }
    assert!(
        assert_rejected(&design, &solved)
            .to_string()
            .contains("plane limit")
    );
}

#[test]
fn a_valid_supplied_solve_is_used_without_resolving() {
    let design = rbc();
    let material = diamond();
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    let cancel = AtomicBool::new(false);
    let ordinary = scored(score_design(&design, None, &material, &options, &cancel));
    let mut scaled = design.solve().expect("the template solves");
    for tier in &mut scaled {
        tier.mast *= 0.9;
    }
    let supplied = scored(score_design(
        &design,
        Some(&scaled),
        &material,
        &options,
        &cancel,
    ));
    let smaller = supplied.metrics.yield_pct.expect("measured yield");
    assert!(smaller > 0.0 && smaller < ordinary.metrics.yield_pct.expect("ordinary yield"));
    let profiled = scored(score_design_with_profiles(
        &design,
        Some(&scaled),
        &material,
        &options,
        &cancel,
    ));
    assert_eq!(profiled.metrics, supplied.metrics);
    assert_eq!(profiled.profiles, None);
    let stopped = AtomicBool::new(true);
    assert_eq!(
        score_design(&design, Some(&scaled), &material, &options, &stopped),
        Err(Cancelled)
    );
    assert_eq!(
        score_design_with_profiles(&design, Some(&scaled), &material, &options, &stopped),
        Err(Cancelled)
    );
}

#[test]
fn an_unplaceable_concave_tool_never_rates_the_flat_shell() {
    let (design, solved) = crate::rating::tests::unplaceable_design();
    let mut shell = design.clone();
    shell.concave_tiers.clear();
    shell.concave_tier_ids.clear();
    let material = diamond();
    let options = SweepOptions {
        tilt_average: false,
        workers: 1,
    };
    let cancel = AtomicBool::new(false);
    let valid = scored(score_design(
        &shell,
        Some(&solved),
        &material,
        &options,
        &cancel,
    ));
    assert!(valid.metrics.brilliance_pct.is_finite());
    assert!(
        assert_rejected(&design, &solved)
            .to_string()
            .contains("concave tools")
    );
}

#[test]
fn a_real_table_counts_but_a_schedule_missing_the_rough_does_not() {
    let mut design = rbc();
    design.tiers.truncate(1);
    design.tiers[0].indices.clear();
    design.ensure_tier_ids();
    let mut solved = design.solve().expect("the table is pinned");
    solved[0].mast = 0.25;
    assert!(PreparedStone::new(&design, &solved).is_ok());
    solved[0].mast = 10.0;
    assert!(
        assert_rejected(&design, &solved)
            .to_string()
            .contains("rough")
    );
}

#[test]
fn finite_masts_that_overflow_the_tracer_cannot_rate() {
    let design = rbc();
    let mut solved = design.solve().expect("the template solves");
    solved[0].mast = f64::MAX;
    assert!(
        assert_rejected(&design, &solved)
            .to_string()
            .contains("facet plane")
    );
}
