//! The pattern term of an optimizer run: what a candidate's screening stack adds to its score.
//!
//! [`pattern_penalty`] traces the screening stack of the term's request on the finished stone,
//! reads the severity of the term's goal from it and returns `weight * severity`. The search adds
//! that number where it adds the shape penalty: to the `Fast` score of every candidate, to the
//! `Full` score of every result and to both scores of the starting design, so scores stay
//! comparable. A run without a term never calls it.

use super::options::{PatternGoal, PatternTerm};
use crate::explore::sense::goal_severity;
use pleochroma::{
    color::metrics::{
        FinishedStone, REGION_OFF_STONE, StoneOutline, evaluate_pattern_stack_finished,
        evaluate_tilt_window_finished_threaded, pattern_figures, small_tilt_windowing,
    },
    optics::materials::GemMaterial,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// The widest tilt, in degrees, traced for the `SmallTiltWindow` goal: the windowing at 5, 10, 15
/// and 20 degrees is what its severity reads.
const SMALL_TILT_TRACE_DEG: u16 = 20;

/// One of the traces a pattern term runs, announced as it starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PatternWork {
    /// The screening stack.
    Stack,
    /// The small-tilt window of the `SmallTiltWindow` goal.
    TiltWindow,
}

/// The score points `term` adds to a stone, `Some(0.0)` without a term.
///
/// The stack and the small-tilt window are rated under the standard. `None` only when `cancel` stopped a trace, which the caller reads as a
/// cancelled scoring: the partial work is dropped, never scored. A reading that could not be
/// taken (no ray meets the stone, or the small-tilt window is incomplete) and a severity that
/// is not finite read as the worst one, so the penalty is never `NaN` for a stone that traced.
#[must_use]
pub(super) fn pattern_penalty(
    term: Option<PatternTerm>,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancel: Option<&AtomicBool>,
) -> Option<f32> {
    observed_penalty(term, stone, material, cancel, &|_| {})
}

/// `weight` times the severity clamped to `0.0..=1.0`; the whole weight when there is no
/// finite severity.
fn severity_points(weight: f32, severity: Option<f32>) -> f32 {
    weight
        * severity
            .filter(|severity| severity.is_finite())
            .map_or(1.0, |severity| severity.clamp(0.0, 1.0))
}

/// [`pattern_penalty`] that calls `starting` before each trace.
fn observed_penalty(
    term: Option<PatternTerm>,
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    cancel: Option<&AtomicBool>,
    starting: &dyn Fn(PatternWork),
) -> Option<f32> {
    let Some(term) = term else {
        return Some(0.0);
    };
    // The pattern stack and the small-tilt window score one stone: its outline is measured
    // once.
    let own = stone
        .outline()
        .is_none()
        .then(|| StoneOutline::measure(stone.geometry().planes));
    let stone = own
        .as_ref()
        .map_or(stone, |outline| stone.with_outline(outline));
    let stopped = || cancel.is_some_and(|flag| flag.load(Ordering::Relaxed));
    starting(PatternWork::Stack);
    let stack = evaluate_pattern_stack_finished(stone, material, &term.request, None, &stopped)?;
    let figures = pattern_figures(&stack);
    let small_tilt = if term.goal == PatternGoal::SmallTiltWindow {
        starting(PatternWork::TiltWindow);
        let never = AtomicBool::new(false);
        let window = evaluate_tilt_window_finished_threaded(
            stone,
            material,
            None,
            SMALL_TILT_TRACE_DEG,
            cancel.unwrap_or(&never),
        )?;
        small_tilt_windowing(&window)
    } else {
        None
    };
    // `goal_severity` reads a missing figure as "does not fire", which would score a reading
    // that was never taken as the best one.
    let off_stone = stack
        .region
        .iter()
        .all(|&region| region == REGION_OFF_STONE);
    let unread = off_stone || (term.goal == PatternGoal::SmallTiltWindow && small_tilt.is_none());
    let severity = (!unread).then(|| goal_severity(term.goal, &stack, &figures, small_tilt));
    Some(severity_points(term.weight, severity))
}

#[cfg(test)]
mod work_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        design::Design,
        optimize::{
            OptimizeConfig, OptimizeOptions, OptimizeResult, SearchHooks,
            candidate::ScoredStone,
            materialize_candidate, optimize_design_with,
            provenance::scoring_identity,
            tests::fixtures::{brilliant, yield_only_weights},
        },
    };
    use pleochroma::color::metrics::PatternRequest;
    use std::collections::BTreeSet;

    /// The girdle, the pavilion mains and the lower girdle of the standard round brilliant.
    const GIRDLE: usize = 4;
    const PAVILION_MAIN: usize = 5;
    const LOWER_GIRDLE: usize = 6;

    fn term(goal: PatternGoal, weight: f32) -> PatternTerm {
        PatternTerm {
            goal,
            weight,
            request: PatternRequest::screening(),
        }
    }

    fn with_term(pattern_term: Option<PatternTerm>) -> OptimizeOptions {
        OptimizeOptions {
            pattern_term,
            ..OptimizeOptions::default()
        }
    }

    fn config(max_evaluations: usize) -> OptimizeConfig {
        OptimizeConfig {
            weights: yield_only_weights(),
            seed: 7,
            starts: 1,
            max_evaluations,
            polish_start_step_deg: None,
            ..OptimizeConfig::default()
        }
    }

    fn run(design: &Design, options: &OptimizeOptions, max_evaluations: usize) -> OptimizeResult {
        optimize_design_with(
            design,
            &GemMaterial::diamond(),
            &config(max_evaluations),
            options,
            &SearchHooks::default(),
        )
        .expect("the design solves")
    }

    /// The penalty of `term` on the brilliant's finished stone.
    fn penalty_on_brilliant(
        pattern_term: Option<PatternTerm>,
        cancel: Option<&AtomicBool>,
    ) -> Option<f32> {
        let design = brilliant();
        let solved = design.solve().expect("the brilliant solves");
        let planes = design.planes_from_solved(&solved);
        let stone = ScoredStone::of(&design, &solved, &planes);
        pattern_penalty(
            pattern_term,
            stone.finished(),
            &GemMaterial::diamond(),
            cancel,
        )
    }

    #[test]
    fn a_request_has_no_term_by_default() {
        assert!(OptimizeOptions::default().pattern_term.is_none());
        assert!(OptimizeOptions::default().active_pattern_term().is_none());
    }

    #[test]
    fn a_term_without_a_positive_weight_counts_as_none() {
        for weight in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            let options = with_term(Some(term(PatternGoal::CenterObserver, weight)));
            assert!(options.active_pattern_term().is_none(), "weight {weight}");
        }
        let options = with_term(Some(term(PatternGoal::CenterObserver, 10.0)));
        assert!(options.active_pattern_term().is_some());
    }

    #[test]
    fn the_scoring_identity_names_an_active_term_only() {
        let material = GemMaterial::diamond();
        let setup = config(10);
        let identity = |options: &OptimizeOptions| scoring_identity(&material, &setup, options);
        let plain = identity(&OptimizeOptions::default());
        assert!(!plain.contains("|pattern:"));
        // A term that cannot change a score reads as none.
        let inactive = identity(&with_term(Some(term(PatternGoal::Lively, 0.0))));
        assert_eq!(inactive, plain);

        let base = identity(&with_term(Some(term(PatternGoal::CenterObserver, 10.0))));
        assert!(base.starts_with(&plain));
        assert!(base.contains("|pattern:CenterObserver/"));
        assert_ne!(base, plain);
        // Every part of the term is part of the identity.
        let other_goal = identity(&with_term(Some(term(PatternGoal::CenterStatic, 10.0))));
        let other_weight = identity(&with_term(Some(term(PatternGoal::CenterObserver, 11.0))));
        let mut wide = term(PatternGoal::CenterObserver, 10.0);
        wide.request = PatternRequest::rock();
        let other_request = identity(&with_term(Some(wide)));
        let mut shifted = term(PatternGoal::CenterObserver, 10.0);
        shifted.request.half_cell_shift = !shifted.request.half_cell_shift;
        let other_shift = identity(&with_term(Some(shifted)));
        for other in [other_goal, other_weight, other_request, other_shift] {
            assert_ne!(other, base);
        }
        // The same term reads the same.
        assert_eq!(
            identity(&with_term(Some(term(PatternGoal::CenterObserver, 10.0)))),
            base
        );
    }

    #[test]
    fn no_term_adds_nothing() {
        let penalty = penalty_on_brilliant(None, None).expect("nothing to cancel");
        assert_eq!(penalty.to_bits(), 0.0_f32.to_bits());
    }

    #[test]
    fn a_term_adds_a_share_of_its_weight_and_the_same_one_twice() {
        let pattern_term = term(PatternGoal::CenterObserver, 10.0);
        let first = penalty_on_brilliant(Some(pattern_term), None).expect("not cancelled");
        let second = penalty_on_brilliant(Some(pattern_term), None).expect("not cancelled");
        assert_eq!(first.to_bits(), second.to_bits());
        assert!((0.0..=10.0).contains(&first), "penalty {first}");
    }

    #[test]
    fn a_stopped_trace_scores_nothing() {
        let stopped = AtomicBool::new(true);
        let pattern_term = term(PatternGoal::Lively, 10.0);
        assert!(penalty_on_brilliant(Some(pattern_term), Some(&stopped)).is_none());
        // A flag that is not set changes nothing.
        let running = AtomicBool::new(false);
        let with_flag = penalty_on_brilliant(Some(pattern_term), Some(&running));
        let without = penalty_on_brilliant(Some(pattern_term), None);
        assert_eq!(
            with_flag.map(f32::to_bits),
            without.map(f32::to_bits),
            "a flag that stays down must not change the number"
        );
    }

    #[test]
    fn a_term_of_no_weight_leaves_the_run_bit_for_bit() {
        let design = brilliant();
        let plain = run(&design, &OptimizeOptions::default(), 8);
        let inactive = run(
            &design,
            &with_term(Some(term(PatternGoal::CenterObserver, 0.0))),
            8,
        );
        assert_eq!(
            plain.outcome.before_score.to_bits(),
            inactive.outcome.before_score.to_bits()
        );
        assert_eq!(
            plain.outcome.after_score.to_bits(),
            inactive.outcome.after_score.to_bits()
        );
        assert_eq!(plain.outcome.evaluations, inactive.outcome.evaluations);
        assert_eq!(plain.outcome.changes, inactive.outcome.changes);
    }

    #[test]
    fn the_starting_design_pays_the_term_its_candidates_pay() {
        let design = brilliant();
        let pattern_term = term(PatternGoal::CenterObserver, 10.0);
        let plain = run(&design, &OptimizeOptions::default(), 4);
        let with = run(&design, &with_term(Some(pattern_term)), 4);
        let expected = penalty_on_brilliant(Some(pattern_term), None).expect("not cancelled");
        let paid = with.outcome.before_score - plain.outcome.before_score;
        assert!(
            (paid - expected).abs() < 1e-3,
            "the start paid {paid}, the term is worth {expected}"
        );
    }

    /// The brilliant with its lower girdle cut to the corner of the girdle and the pavilion
    /// mains: a design with a stored meet pick.
    fn brilliant_with_pick() -> Design {
        let mut design = brilliant();
        let solved = design.solve().expect("every tier is pinned");
        let corner = design
            .pick_corners(&solved, LOWER_GIRDLE)
            .expect("the stone closes")
            .into_iter()
            .find(|corner| corner.tiers == [GIRDLE, PAVILION_MAIN])
            .expect("the girdle and the pavilion mains form a corner");
        let edit = design
            .meet_pick_edit(LOWER_GIRDLE, &corner)
            .expect("every tier at the corner is named");
        design.apply_edit(edit).expect("the batch applies");
        design
    }

    /// Risk R4: the meet-preserving projection takes a baseline captured from a design with a
    /// pick. The baseline, the projection and every candidate solve through `Design::solve_with`,
    /// which hands the stored pick to the solver and finds its corner again from the current
    /// masts, so a pick needs no special handling and the plain refinement stays the path. The
    /// run varies the picked tier itself (the lower girdle, free once its pick replaced the
    /// scale value), and every candidate solves with the stored pick.
    #[test]
    fn the_projection_takes_a_baseline_with_picks() {
        let design = brilliant_with_pick();
        assert!(
            design.tier_meet_pick(LOWER_GIRDLE).is_some(),
            "the fixture holds a pick"
        );
        let options = OptimizeOptions {
            only_tiers: Some(BTreeSet::from([LOWER_GIRDLE])),
            ..OptimizeOptions::default()
        };
        let result = run(&design, &options, 12);
        assert!(result.outcome.evaluations > 0, "the search ran");
        let provenance = result
            .outcome
            .provenance
            .as_ref()
            .expect("a run on a picked design is certified");
        provenance
            .check_source(&design)
            .expect("the result names the picked design as its source");
        for candidate in &result.candidates {
            materialize_candidate(&design, candidate)
                .expect("a candidate of a picked design materializes");
        }
    }
}
