//! The baseline scoring: the start design is solved twice in all (the capture and the
//! validating gate, whose solve it keeps), and a cancellation that arrives before the `Full`
//! sweep stops the baseline instead of paying for the sweep.

use super::*;
use crate::optimize::{
    objective::{ObjectiveWeights, full_sweep_runs},
    options::{PatternGoal, PatternTerm},
    tests::fixtures::brilliant,
};
use pleochroma::{color::metrics::PatternRequest, geometry::meet_solver::SolveError};
use std::sync::atomic::{AtomicBool, Ordering};

/// `baseline_report` of the brilliant with a cancellation that rises as the baseline's `Full`
/// scoring is announced (after the solves, before the sweep): its result, how many solves it
/// ran and how many `Full` sweeps it started.
fn cancelled_at_the_baseline_scoring() -> (Result<Baseline, DesignSolveError>, usize, usize) {
    let design = brilliant();
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(false);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::BaselineFull {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let solves = Design::solve_call_count();
    let sweeps = full_sweep_runs::count();
    let result = baseline_report(
        &design,
        &material,
        &OptimizeConfig::default(),
        &OptimizeOptions::default(),
        &hooks,
    );
    (
        result,
        Design::solve_call_count() - solves,
        full_sweep_runs::count() - sweeps,
    )
}

#[test]
fn the_baseline_solves_the_start_design_twice_not_three_times() {
    let (_, solves, _) = cancelled_at_the_baseline_scoring();
    assert_eq!(
        solves, 2,
        "the capture and the validating gate (three before the reuse)"
    );
}

#[test]
fn a_cancellation_before_the_baseline_sweep_is_a_cancelled_baseline_that_ran_no_sweep() {
    let (result, _, sweeps) = cancelled_at_the_baseline_scoring();
    assert!(matches!(
        result,
        Err(DesignSolveError::Solve(SolveError::Cancelled))
    ));
    assert_eq!(sweeps, 0, "the Full sweep never ran");
}

/// With no weight set, the start of a run with a pattern term is scored by that term alone, the
/// same at both fidelities.
#[test]
fn the_start_of_a_pattern_only_run_scores_its_pattern_penalty() {
    let design = brilliant();
    let material = GemMaterial::diamond();
    let term = PatternTerm {
        goal: PatternGoal::Lively,
        weight: 0.01,
        request: PatternRequest::screening(),
    };
    let config = OptimizeConfig {
        weights: ObjectiveWeights {
            windowing: 0.0,
            extinction: 0.0,
            tilt_brilliance: 0.0,
            ..ObjectiveWeights::default()
        },
        ..OptimizeConfig::default()
    };
    let options = OptimizeOptions {
        pattern_term: Some(term),
        ..OptimizeOptions::default()
    };
    let baseline = baseline_report(
        &design,
        &material,
        &config,
        &options,
        &SearchHooks::default(),
    )
    .expect("the brilliant has a start");

    let solved = design.solve().expect("the brilliant solves");
    let planes = design.planes_from_solved(&solved);
    let penalty = pattern_penalty(
        Some(term),
        ScoredStone::of(&design, &solved, &planes).finished(),
        &material,
        None,
    )
    .expect("not cancelled");
    let equal = ObjectiveWeights::default().score_with_tone(
        &baseline.before,
        baseline.before_yield_loss_pct,
        0.0,
    );
    assert!(equal > 1.0, "premise: the equal-weight score counts, {equal}");
    assert!(
        (baseline.before_score - penalty).abs() < 1e-3,
        "{} against {penalty}",
        baseline.before_score
    );
    assert_eq!(
        baseline.before_score_fast.to_bits(),
        baseline.before_score.to_bits()
    );
}

/// The look of the brilliant with its pavilion main pinned at `mast`.
fn look_of_brilliant_with_main_mast(mast: f64) -> LookBaseline {
    let mut design = brilliant();
    design.tiers[5].constraint =
        pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference(mast);
    LookBaseline::measure_design(&design).expect("the changed brilliant closes")
}

/// A supplied look baseline that fits the design is held to without measuring the
/// start, one with another tier count is rebuilt, and a request with neither guard nor badges
/// holds no look. Fails when a fitting baseline is re-measured or a foreign one is kept.
#[test]
fn a_supplied_look_is_kept_only_when_it_fits_the_design() {
    let design = brilliant();
    let supplied = look_of_brilliant_with_main_mast(0.70);
    let start = LookBaseline::measure_design(&design).expect("the brilliant closes");
    assert_ne!(supplied, start, "premise: the two looks differ");
    let mut shorter = brilliant();
    shorter.tiers.pop();
    let foreign = LookBaseline::measure_design(&shorter).expect("the culet-less stone closes");
    assert_eq!(foreign.tier_count(), 7, "premise");

    let measured = std::cell::Cell::new(0_usize);
    let held = |options: &OptimizeOptions| {
        look_to_hold(&design, options, || {
            measured.set(measured.get() + 1);
            start.clone()
        })
    };
    let guard = OptimizeOptions::default().with_look_mode(true);
    let badges = OptimizeOptions::default().with_look_mode(false);

    assert_eq!(held(&OptimizeOptions::default()), None);
    assert_eq!(measured.get(), 0, "nothing to hold, nothing measured");
    for request in [&guard, &badges] {
        let given = OptimizeOptions {
            look_baseline: Some(std::sync::Arc::new(supplied.clone())),
            ..request.clone()
        };
        assert_eq!(held(&given), Some(supplied.clone()));
    }
    assert_eq!(measured.get(), 0, "a fitting baseline is not re-measured");
    for request in [&guard, &badges] {
        let other = OptimizeOptions {
            look_baseline: Some(std::sync::Arc::new(foreign.clone())),
            ..request.clone()
        };
        assert_eq!(held(&other), Some(start.clone()));
        assert_eq!(held(request), Some(start.clone()));
    }
    assert_eq!(measured.get(), 4, "the start is measured once per rebuild");
}
