//! A small budget on a design with a pinned tier and hinged ones: a witnessed gain, a run that
//! cannot gain and an interrupted run, each remeasured outside the search.
//!
//! The brilliant with every hinged tier free; its girdle is pinned. Scores are yield alone, so
//! a deeper stone scores better.

use super::{
    super::{
        CANONICAL_LIGHTING_PRESET, ObjectiveFidelity, ObjectiveWeights, OptimizeConfig,
        OptimizeResult, ScoringSetup, SearchHooks, SearchStage, apply_optimize_result,
        free_tier_indices_with, optimize_design_with, score_finished_design,
    },
    anchored::anchored_options,
    fixtures::{brilliant, yield_only_weights},
};
use crate::{design::Design, edit::History, preform::PreformSpec};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use std::sync::atomic::{AtomicBool, Ordering};

/// The girdle of the brilliant: the tier no run here may move.
const GIRDLE_TIER: usize = 4;

/// The score of `design` measured from its own solve at `Full`, outside the search.
fn remeasured(design: &Design, weights: &ObjectiveWeights) -> f32 {
    let solved = design.solve().expect("the design solves");
    let planes = design.planes_from_solved(&solved);
    let setup = ScoringSetup {
        weights,
        fidelity: ObjectiveFidelity::Full,
        lighting: CANONICAL_LIGHTING_PRESET,
    };
    let material = GemMaterial::diamond();
    score_finished_design(design, &solved, &planes, &material, setup, None).score
}

/// The angle and constraint of the girdle tier, bit for bit.
fn girdle_bits(design: &Design) -> (u64, MeetConstraint) {
    let tier = &design.tiers[GIRDLE_TIER];
    (tier.angle_deg.to_bits(), tier.constraint.clone())
}

/// A run of eight evaluations without polish.
fn small_run(
    weights: ObjectiveWeights,
    hooks: &SearchHooks<'_>,
) -> (OptimizeResult, OptimizeConfig) {
    let design = brilliant();
    let options = anchored_options(&design);
    assert_eq!(
        free_tier_indices_with(&design, &options),
        [1, 2, 3, 5, 6],
        "movable tiers, with the girdle pinned"
    );
    let config = OptimizeConfig {
        weights,
        seed: 42,
        max_evaluations: 8,
        initial_step_deg: 0.5,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let result = optimize_design_with(&design, &GemMaterial::diamond(), &config, &options, hooks)
        .expect("the brilliant optimizes");
    (result, config)
}

/// The run finds a gain within the budget, never edits the girdle, and the scores it
/// reports are those of the designs before and after applying. Fails when a pinned tier is
/// edited, a worse finalist is proposed or nothing is searched.
#[test]
fn a_small_run_gains_without_touching_the_pinned_girdle() {
    let (result, config) = small_run(yield_only_weights(), &SearchHooks::default());
    let outcome = &result.outcome;

    assert_eq!(outcome.evaluations, 8, "the budget is searched");
    assert!(
        outcome.after_score < outcome.before_score,
        "a gain is found"
    );
    assert_ne!(result.mast_changes.len(), 0);
    assert!(outcome.changes.iter().all(|c| c.index != GIRDLE_TIER));
    assert!(result.mast_changes.iter().all(|c| c.index != GIRDLE_TIER));

    let start = brilliant();
    let mut design = start.clone();
    apply_optimize_result(&mut History::new(), &mut design, &result)
        .expect("the result applies to the design it was computed from");
    assert_eq!(girdle_bits(&design), girdle_bits(&start));
    assert!(design.is_closed());
    let before = remeasured(&start, &config.weights);
    let after = remeasured(&design, &config.weights);
    assert!((before - outcome.before_score).abs() < 1e-2, "{before}");
    assert!((after - outcome.after_score).abs() < 1e-2, "{after}");
    assert!(after < before);
}

/// A run in which nothing can score better searches and proposes no change. Fails when
/// an equal state is proposed.
///
/// The rough is so large that the yield figure cannot tell two stones apart: the lost share is
/// 100 percent minus less than half a step of the figure, even for a stone half as large
/// again. With yield as the only term every candidate therefore scores exactly the start's
/// score. The two evaluations are the whole-stone stretch and squeeze by one step, which keep
/// every meet.
#[test]
fn a_small_run_without_a_possible_gain_changes_nothing() {
    let weights = yield_only_weights();
    let mut design = brilliant();
    design.preform = PreformSpec::block(500.0, 1.0, 1000.0);
    let mut larger = design.clone();
    for tier in &mut larger.tiers {
        let MeetConstraint::ScaleReference(mast) = &mut tier.constraint else {
            panic!("the brilliant is pinned throughout");
        };
        *mast *= 1.5;
    }
    assert_eq!(remeasured(&design, &weights).to_bits(), 100.0_f32.to_bits());
    assert_eq!(remeasured(&larger, &weights).to_bits(), 100.0_f32.to_bits());
    let config = OptimizeConfig {
        weights,
        max_evaluations: 2,
        initial_step_deg: 0.5,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };

    let result = optimize_design_with(
        &design,
        &GemMaterial::diamond(),
        &config,
        &anchored_options(&design),
        &SearchHooks::default(),
    )
    .expect("the brilliant optimizes");

    assert_eq!(result.outcome.evaluations, 2);
    let diagnostics = &result
        .outcome
        .provenance
        .as_ref()
        .expect("every result is stamped")
        .diagnostics;
    assert_eq!(
        diagnostics.phase_calls[4], 3,
        "the start and both candidates passed every gate and were scored"
    );
    assert_eq!(result.outcome.before_score.to_bits(), 100.0_f32.to_bits());
    assert_eq!(result.outcome.after_score.to_bits(), 100.0_f32.to_bits());
    assert_eq!(result.outcome.changes, []);
    assert_eq!(result.mast_changes, []);
    assert_eq!(result.candidates.len(), 0);
}

/// A run stopped after its first decision, the axial line search, which gained,
/// proposes nothing, since its end point was not scored. Fails when an unscored state is returned.
#[test]
fn an_interrupted_small_run_proposes_nothing() {
    let cancel = AtomicBool::new(false);
    let on_progress = |_: usize, stage: SearchStage| {
        if stage == SearchStage::Coordinate {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };

    let (result, _) = small_run(yield_only_weights(), &hooks);

    assert!(result.outcome.cancelled);
    assert_eq!(result.outcome.evaluations, 4);
    assert_eq!(result.outcome.changes, []);
    assert_eq!(result.mast_changes, []);
    assert_eq!(
        result.outcome.after_score.to_bits(),
        result.outcome.before_score.to_bits()
    );
}
