//! Tests for [`super::super::optimize_design_with`] and its results: several
//! candidates, anchored tiers, bounds and guards end to end, plus applying results
//! and candidates through `History`.
//!
//! The end-to-end runs score yield only (all three optical weights zero). The yield is
//! pure geometry, so the fast score the search accepts on and the full score the result
//! is gated on agree exactly, and a run is certain to find a better design: some angle
//! always has a direction that keeps more of the rough.
//!
//! Every test runs on a self-contained stand-in (the brilliant of [`super::stand_ins`]) and
//! also on the library design when the library holds it.

use super::{
    super::{
        AngleChange, MastChange, OptimizeCandidate, OptimizeConfig, OptimizeOptions,
        OptimizeResult, SearchHooks, SearchStage, apply_optimize_candidate, apply_optimize_outcome,
        apply_optimize_result, candidate, free_tier_indices_with, guard, optimize_design,
        optimize_design_with,
    },
    anchored::{anchored_options, hinge_points},
    fixtures::{
        imported_rbc, pinned_mast, rbc_445, uncertified_candidate, uncertified_outcome,
        yield_only_weights,
    },
    stand_ins::{imported, meet_derived, on_each},
};
use crate::{
    design::{Design, is_horizontal_angle, tier_plane_ranges},
    edit::History,
    preform::PreformSpec,
};
use pleochroma::{
    geometry::{
        meet_solver::MeetConstraint,
        stone_metrics::{SolidStatus, build_solid_mesh, measure_solid},
    },
    optics::materials::GemMaterial,
};
use std::sync::{
    OnceLock,
    atomic::{AtomicBool, Ordering},
};

/// How far from its starting angle a bounded tier may go, in degrees.
const BOUND_DEG: f64 = 1.0;

fn small_config(max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        max_evaluations,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    }
}

/// `config` starting at half a degree, so that the stand-in's whole-stone stretch stays inside
/// the one-degree bounds and is accepted.
fn short_steps(config: OptimizeConfig) -> OptimizeConfig {
    OptimizeConfig {
        initial_step_deg: 0.5,
        ..config
    }
}

/// Anchored options for `design` with every free tier bounded to `BOUND_DEG` either
/// side of its starting angle, keeping `keep` candidates half a degree apart.
fn bounded_anchored_options(design: &Design, keep: usize) -> OptimizeOptions {
    let mut options = anchored_options(design);
    options.keep_candidates = keep;
    options.candidate_separation_deg = Some(0.5);
    for index in free_tier_indices_with(design, &options) {
        let angle = design.tiers[index].angle_deg;
        options
            .angle_bounds
            .insert(index, (angle - BOUND_DEG, angle + BOUND_DEG));
    }
    options
}

/// Every free tier's angle in the state `candidate` describes, in free-tier order.
fn state_of(design: &Design, free: &[usize], candidate: &OptimizeCandidate) -> Vec<f64> {
    free.iter()
        .map(|&index| {
            candidate
                .changes
                .iter()
                .find(|change| change.index == index)
                .map_or(design.tiers[index].angle_deg, |change| change.to_deg)
        })
        .collect()
}

// --- nothing free: both entry points agree ---

#[test]
fn default_request_matches_plain_search_and_flat_depths_can_be_unlocked() {
    on_each(imported(), imported_rbc(), check_default_request);
}

fn check_default_request(imported: &Design) {
    let material = GemMaterial::diamond();
    let config = small_config(4);
    let plain = optimize_design(imported, &material, &config, &SearchHooks::default()).unwrap();
    let default = optimize_design_with(
        imported,
        &material,
        &config,
        &OptimizeOptions::default(),
        &SearchHooks::default(),
    )
    .unwrap();
    assert_eq!(default.outcome, plain);
    assert_eq!(plain.evaluations, 0);
    // No hinge is needed for a flat depth; all independent angles remain locked.
    let options = OptimizeOptions {
        vary_anchored: true,
        ..Default::default()
    };
    let result = optimize_design_with(
        imported,
        &material,
        &config,
        &options,
        &SearchHooks::default(),
    )
    .unwrap();
    assert!(result.outcome.evaluations > 0);
    assert_eq!(result.outcome.changes.len(), 0);
    for candidate in result.candidates {
        assert_eq!(candidate.changes.len(), 0);
        assert_ne!(candidate.mast_changes.len(), 0);
        let accepted = crate::optimize::materialize_candidate(imported, &candidate)
            .unwrap()
            .0;
        crate::meet_preservation::MeetPreservationBaseline::capture(imported)
            .unwrap()
            .validate(
                &accepted,
                crate::meet_preservation::PreservationPolicy::OPTIMIZE,
            )
            .unwrap();
    }
}

// --- one anchored run, checked from several sides ---

struct AnchoredRun {
    design: Design,
    options: OptimizeOptions,
    config: OptimizeConfig,
    result: OptimizeResult,
    final_full_reports: usize,
    /// The girdle facets, the table and the culet: tiers no candidate may turn.
    fixed: &'static [usize],
}

fn run_anchored(
    design: &Design,
    options: &OptimizeOptions,
    config: &OptimizeConfig,
) -> (OptimizeResult, usize) {
    let material = GemMaterial::diamond();
    let final_full_reports = std::cell::Cell::new(0usize);
    let on_progress = |_evaluations: usize, stage: SearchStage| {
        if stage == SearchStage::FinalFull {
            final_full_reports.set(final_full_reports.get() + 1);
        }
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(design, &material, config, options, &hooks)
        .expect("the imported design must solve");
    (result, final_full_reports.get())
}

fn anchored_config() -> OptimizeConfig {
    OptimizeConfig {
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(12),
        ..small_config(30)
    }
}

/// The run the tests below inspect: an imported design (every tier pinned), anchored tiers
/// varied about their hinges, each within one degree, three candidates wanted. It searched and
/// kept candidates, so no test that loops over them passes on nothing.
fn inspected_run(design: Design, config: OptimizeConfig, fixed: &'static [usize]) -> AnchoredRun {
    for &tier in fixed {
        assert!(
            !candidate::angle_is_variable(design.tiers[tier].angle_deg),
            "tier {tier} is a girdle facet, a table or a culet"
        );
    }
    let options = bounded_anchored_options(&design, 3);
    let (result, final_full_reports) = run_anchored(&design, &options, &config);
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(!result.candidates.is_empty(), "the run keeps candidates");
    AnchoredRun {
        design,
        options,
        config,
        result,
        final_full_reports,
        fixed,
    }
}

/// Runs `check` on the stand-in's run and on the library design's, each searched once.
fn on_anchored_runs(check: impl Fn(&AnchoredRun)) {
    static STAND_IN: OnceLock<AnchoredRun> = OnceLock::new();
    static LIBRARY: OnceLock<Option<AnchoredRun>> = OnceLock::new();
    let stand_in = STAND_IN
        .get_or_init(|| inspected_run(imported(), short_steps(anchored_config()), &[0, 4, 7]));
    let library = LIBRARY
        .get_or_init(|| {
            imported_rbc().map(|design| inspected_run(design, anchored_config(), &[2, 3, 11]))
        })
        .as_ref();
    on_each(stand_in, library, |run| check(run));
}

#[test]
fn an_imported_design_improves_once_anchored_tiers_may_vary() {
    on_anchored_runs(|run| {
        let outcome = &run.result.outcome;
        assert!(outcome.evaluations > 0);
        assert!(
            !outcome.changes.is_empty(),
            "yield can always be improved: some anchored tier must have moved"
        );
        assert!(outcome.after_score <= outcome.before_score);
        assert!(
            outcome.after_yield_loss_pct <= outcome.before_yield_loss_pct,
            "the yield is the objective here"
        );
    });
}

#[test]
fn the_best_candidate_is_the_plain_outcome() {
    on_anchored_runs(|run| {
        let best = run
            .result
            .best_candidate()
            .expect("a run that changed something has a best candidate");
        assert_eq!(best.changes, run.result.outcome.changes);
        assert_eq!(best.mast_changes, run.result.mast_changes);
        assert_eq!(best.after, run.result.outcome.after);
        assert_eq!(best.score, run.result.outcome.after_score);
        assert_eq!(best.yield_loss_pct, run.result.outcome.after_yield_loss_pct);
    });
}

#[test]
fn candidates_are_ranked_bounded_and_distinct() {
    on_anchored_runs(check_ranking);
}

fn check_ranking(run: &AnchoredRun) {
    let candidates = &run.result.candidates;
    assert!(
        (1..=3).contains(&candidates.len()),
        "got {}",
        candidates.len()
    );
    for pair in candidates.windows(2) {
        assert!(
            pair[0].score <= pair[1].score,
            "candidates must be best first"
        );
    }
    for candidate in candidates {
        assert!(candidate.score <= run.result.outcome.before_score);
        assert!(!candidate.changes.is_empty() || !candidate.mast_changes.is_empty());
    }

    let free = free_tier_indices_with(&run.design, &run.options);
    let states: Vec<Vec<f64>> = candidates
        .iter()
        .map(|c| state_of(&run.design, &free, c))
        .collect();
    for (i, a) in states.iter().enumerate() {
        for (j, b) in states.iter().enumerate().skip(i + 1) {
            let apart = a.iter().zip(b).any(|(x, y)| (x - y).abs() >= 0.5 - 1e-9);
            let depth_apart = (0..run.design.tiers.len()).any(|tier| {
                let mast = |candidate: &OptimizeCandidate| {
                    candidate
                        .mast_changes
                        .iter()
                        .find(|m| m.index == tier)
                        .map_or_else(|| pinned_mast(&run.design, tier), |m| m.to_mast)
                };
                (mast(&candidates[i]) - mast(&candidates[j])).abs() > 1e-9
            });
            assert!(
                apart || depth_apart,
                "two candidates differ by less than the separation: {a:?} {b:?}"
            );
        }
    }
}

/// Every scoring of the result reports the final stage. "No more than one scoring
/// per kept candidate" holds only for a run whose `Full` gate passes every state (this
/// yield-only run); a run whose gate refuses states may score up to `FULL_GATE_RESERVE` more,
/// and the pool is sized for exactly that.
#[test]
fn every_scoring_of_the_result_reports_the_final_stage() {
    on_anchored_runs(|run| {
        assert_eq!(
            run.options.pool_capacity(),
            run.options.candidate_capacity() + super::super::options::FULL_GATE_RESERVE,
            "the pool holds the kept candidates plus the reserve a refusing gate can use"
        );
        assert!(
            run.final_full_reports >= run.result.candidates.len(),
            "{} FinalFull reports for {} candidates",
            run.final_full_reports,
            run.result.candidates.len()
        );
        // Yield is pure geometry, so the `Full` gate passes every state this run scores: one
        // scoring per kept candidate, and no fallback. A run whose gate refuses states (an
        // optical run) scores up to `FULL_GATE_RESERVE` more, which these fixtures cannot show.
        assert!(
            run.final_full_reports <= run.options.candidate_capacity(),
            "this yield-only run scores one state per kept candidate and no fallback"
        );
    });
}

#[test]
fn only_movable_free_tiers_change_and_bounds_hold() {
    on_anchored_runs(|run| {
        let free = free_tier_indices_with(&run.design, &run.options);
        for kept in &run.result.candidates {
            for change in &kept.changes {
                assert!(
                    free.contains(&change.index),
                    "tier {} is not free",
                    change.index
                );
                assert!(candidate::angle_is_variable(change.from_deg));
                assert!(
                    (change.to_deg - change.from_deg).abs() <= BOUND_DEG + 1e-9,
                    "tier {} moved {} -> {}, past its bound",
                    change.index,
                    change.from_deg,
                    change.to_deg
                );
                assert_eq!(
                    change.to_deg.is_sign_negative(),
                    change.from_deg.is_sign_negative(),
                    "tier {} changed side",
                    change.index
                );
            }
        }
        // The table and the girdle facets are in no change at all.
        for &fixed in run.fixed {
            assert!(
                run.result
                    .candidates
                    .iter()
                    .all(|c| c.changes.iter().all(|change| change.index != fixed)),
                "tier {fixed} must never move"
            );
        }
    });
}

/// Angles and depths are independent variables of the projection: a flat pinned tier (the
/// table) is a depth variable with no angle, and a projected tier may keep its angle while
/// its depth moves. So a depth change does not imply an angle change; the invariant is that
/// a depth only moves on a tier the projection may move, from the mast the design pinned.
#[test]
fn every_mast_change_is_on_a_movable_tier_and_starts_from_the_pinned_mast() {
    on_anchored_runs(|run| {
        let movable = crate::optimize::constrained::movable_masts(&run.design, &run.options);
        assert!(
            run.result
                .candidates
                .iter()
                .any(|candidate| !candidate.mast_changes.is_empty()),
            "some candidate moves a depth"
        );
        for candidate in &run.result.candidates {
            for mast in &candidate.mast_changes {
                assert!(
                    movable.contains(&mast.index),
                    "tier {} has a mast change but its depth is locked",
                    mast.index
                );
                assert_eq!(
                    mast.from_mast.to_bits(),
                    pinned_mast(&run.design, mast.index).to_bits()
                );
                assert_ne!(mast.from_mast.to_bits(), mast.to_mast.to_bits());
            }
        }
    });
}

/// An applied candidate is guaranteed by the projection's contract: the whole original meet
/// network survives within the policy. The hinge only seeds the proposal; the projection
/// moves every variable (the junction at the hinge may travel up to
/// `max_junction_displacement`), so a facet need not still pass through its hinge.
#[test]
fn applied_candidates_keep_the_original_meets_within_the_policy() {
    on_anchored_runs(check_applied_meets);
}

fn check_applied_meets(run: &AnchoredRun) {
    let baseline = crate::meet_preservation::MeetPreservationBaseline::capture(&run.design)
        .expect("the fixture's network is captured");
    let policy = run.options.preservation_policy;
    for candidate in &run.result.candidates {
        let mut design = run.design.clone();
        let mut history = History::new();
        apply_optimize_candidate(&mut history, &mut design, candidate)
            .expect("a candidate applies to the design it was computed from");
        let (trial, _, _) = crate::optimize::materialize_candidate(&run.design, candidate)
            .expect("a candidate materializes against the design it was computed from");
        assert_eq!(
            design, trial,
            "applying a candidate gives the materialized trial"
        );
        let facts = baseline
            .validate(&design, policy)
            .expect("an applied candidate keeps every original meet");
        // The stamp reuses the facts of the final scoring's validation instead of validating
        // the rebuilt state again: they are what validating the applied design gives.
        assert_eq!(
            candidate
                .provenance
                .as_ref()
                .map(|stamp| stamp.preservation),
            Some(facts),
            "the stamped facts are those of the applied design"
        );
        assert!(
            facts.shape_distance <= policy.max_junction_displacement,
            "junctions travelled {} of the stone, limit {}",
            facts.shape_distance,
            policy.max_junction_displacement
        );
        // A meet the design itself leaves open (corners closer together than the
        // identification radius are one meet) stays as open as it was: the residual may be
        // the design's own miss plus the reproduction bar, and no more.
        let own = baseline.max_slack();
        assert!(
            facts.max_normalized_residual <= own + 2e-6,
            "meet residual {}, the design's own miss {own}",
            facts.max_normalized_residual
        );
        assert!(design.is_closed(), "an applied candidate closes");
    }
}

#[test]
fn applying_the_result_is_one_exact_undo_step() {
    on_anchored_runs(check_one_undo_step);
}

fn check_one_undo_step(run: &AnchoredRun) {
    let mut design = run.design.clone();
    let mut history = History::new();
    let touched = apply_optimize_result(&mut history, &mut design, &run.result)
        .expect("the result applies to the design it was computed from");
    // The count is of tiers, not of angle changes: a tier whose depth moves while its angle
    // stays (the table, which the turned facets drag along) is one more modified tier, and a
    // tier with both an angle and a depth change is one.
    let listed: std::collections::BTreeSet<usize> = run
        .result
        .outcome
        .changes
        .iter()
        .map(|change| change.index)
        .chain(run.result.mast_changes.iter().map(|mast| mast.index))
        .collect();
    assert_eq!(touched, listed.len());
    let differing = design
        .tiers
        .iter()
        .zip(&run.design.tiers)
        .filter(|(now, before)| now != before)
        .count();
    assert_eq!(
        touched, differing,
        "exactly the tiers that differ from the original were touched"
    );
    assert_ne!(design, run.design);
    for change in &run.result.outcome.changes {
        assert_eq!(design.tiers[change.index].angle_deg, change.to_deg);
    }
    for mast in &run.result.mast_changes {
        assert_eq!(pinned_mast(&design, mast.index), mast.to_mast);
    }

    assert!(history.undo(&mut design).expect("undo"));
    assert_eq!(
        design, run.design,
        "one undo restores angles and masts exactly"
    );
    assert!(!history.undo(&mut design).expect("undo"), "it was one step");
    assert!(history.redo(&mut design).expect("redo"));
    for mast in &run.result.mast_changes {
        assert_eq!(pinned_mast(&design, mast.index), mast.to_mast);
    }
}

#[test]
fn the_same_inputs_give_the_same_result_candidates_and_masts_included() {
    on_anchored_runs(|run| {
        let (again, _) = run_anchored(&run.design, &run.options, &run.config);
        assert_eq!(again, run.result);
    });
}

// --- the girdle guard, end to end ---

/// A design, its table tier, the run's configuration, and whether the run is known to keep a
/// candidate.
type GuardCase = (Design, usize, OptimizeConfig, bool);

#[test]
fn a_guarded_run_returns_only_candidates_that_keep_the_girdle_and_the_table() {
    on_each(
        // The stand-in's whole-stone stretch thickens the girdle, so the guard admits it.
        (imported(), 0, short_steps(small_config(16)), true),
        imported_rbc().map(|design| (design, 11, small_config(16), false)),
        check_guarded_run,
    );
}

fn check_guarded_run((design, table, config, must_keep): &GuardCase) {
    let mut options = bounded_anchored_options(design, 2);
    options.min_girdle_fraction = Some(0.5);
    let (result, _) = run_anchored(design, &options, config);
    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(!must_keep || !result.candidates.is_empty());

    assert!(is_horizontal_angle(design.tiers[*table].angle_deg));
    let solved = design.solve().expect("fixture must solve");
    let baseline_planes = design.planes_from_solved(&solved);
    let baseline_girdle = measure_solid(&baseline_planes)
        .and_then(|m| m.girdle_thickness)
        .expect("the design has a live girdle band");
    let table_ranges = tier_plane_ranges(design, &solved);

    for candidate in &result.candidates {
        let mut applied = design.clone();
        let mut history = History::new();
        apply_optimize_candidate(&mut history, &mut applied, candidate).expect("applies");
        let applied_solved = applied.solve().expect("solves");
        let planes = applied.planes_from_solved(&applied_solved);
        let girdle = measure_solid(&planes)
            .and_then(|m| m.girdle_thickness)
            .expect("the girdle band survives");
        assert!(
            girdle >= 0.5_f64.mul_add(baseline_girdle, -1e-9),
            "girdle {girdle} thinner than half of {baseline_girdle}"
        );
        let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
            panic!("an applied candidate must close");
        };
        assert!(
            guard::ring_present(&mesh, &table_ranges[*table]),
            "the table facet must survive"
        );
    }
}

// --- cancelling ---

#[test]
fn cancellation_before_baseline_capture_returns_an_explicit_cancelled_error() {
    on_each(imported(), imported_rbc(), check_cancel_before_capture);
}

fn check_cancel_before_capture(design: &Design) {
    let options = bounded_anchored_options(design, 3);
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(true);
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: None,
        on_start: None,
    };
    let result = optimize_design_with(design, &material, &small_config(30), &options, &hooks);
    assert!(matches!(
        result,
        Err(crate::DesignSolveError::Preservation(
            crate::meet_preservation::PreservationViolation::Cancelled
        ))
    ));
}

/// A cancel raised from a progress report in the middle of the coordinate stage ends the run
/// at the next tier decision: the axial line search alone reaches three evaluations and is all
/// that was spent. The partial result is still a stamped result that
/// reads no worse than the start.
#[test]
fn a_cancel_during_the_coordinate_stage_stops_within_one_pair_and_keeps_a_stamped_result() {
    on_each(imported(), imported_rbc(), check_cancel_in_coordinate_stage);
}

fn check_cancel_in_coordinate_stage(design: &Design) {
    let options = bounded_anchored_options(design, 1);
    let cancel = AtomicBool::new(false);
    let on_progress = |evaluations: usize, stage: SearchStage| {
        if stage == SearchStage::Coordinate && evaluations >= 3 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(
        design,
        &GemMaterial::diamond(),
        &small_config(30),
        &options,
        &hooks,
    )
    .expect("the imported design must solve");
    assert!(result.outcome.cancelled, "the run says it was cancelled");
    // The line search makes at most four evaluations: the first report at or above three is
    // three or four, and the cancel is read before the next decision.
    assert!(
        (3..=4).contains(&result.outcome.evaluations),
        "{} evaluations",
        result.outcome.evaluations
    );
    assert!(result.outcome.after_score <= result.outcome.before_score);
    assert!(
        result.outcome.provenance.is_some(),
        "a cancelled result is still stamped"
    );
}

mod apply;
mod axial_tries;
mod stamping;
