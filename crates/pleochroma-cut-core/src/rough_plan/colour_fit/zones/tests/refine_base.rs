//! Tests of the base evaluation the refinement hands its evaluation closure (the warm start of
//! the zone refinement's inner fit).
//!
//! The evaluator is the analytic residual of `refine`'s tests (no trace, no fit), so each test
//! runs in milliseconds.

use super::*;
use crate::rough_plan::colour_fit::solve::{FitStarts, ModelKind};

/// The evaluation of call number `serial`: an analytic residual `tanh(g_k (offset - 0.3))` of the
/// offset of zone 1, whose `starts` carry the serial (as the length of the solution vector, minus
/// one), so that a later call can tell which evaluation it was handed as its base.
fn numbered(zoned: &ZonedAbsorption, serial: usize) -> Evaluation {
    let value = parameter_value(&zoned.zones[0].shape, ZoneParameter::Offset).expect("an offset");
    let residuals: Vec<f64> = (0..40)
        .map(|k| (0.05_f64.mul_add(f64::from(k), 0.5) * (value - 0.3)).tanh())
        .collect();
    let valid = vec![true; residuals.len()];
    Evaluation {
        residuals,
        valid,
        fit: None,
        starts: None,
    }
    .with_starts(FitStarts {
        entries: vec![(ModelKind::SmoothBasis, vec![0.0; serial + 1])],
        trusted: false,
    })
}

/// The serial of the call that made `evaluation`.
fn serial_of(evaluation: &Evaluation) -> usize {
    let starts = evaluation.starts.as_ref().expect("a numbered evaluation");
    starts.entries[0].1.len() - 1
}

/// Every evaluation of a refinement after the first is handed the evaluation it is a trial
/// of, with the solution of its fit, so the inner fit starts warm (`warm_fits` counts them)
/// instead of repeating the whole multi-start; the base moves only when a step is accepted.
#[test]
fn the_closure_gets_no_base_first_and_the_current_base_for_every_trial() {
    let mut seen: Vec<Option<usize>> = Vec::new();
    let mut evaluate =
        |zoned: &ZonedAbsorption, base: Option<&Evaluation>| -> Result<Evaluation, RefineError> {
            let serial = seen.len();
            seen.push(base.map(serial_of));
            Ok(numbered(zoned, serial))
        };
    let result = refine_with(
        &bicolour(0.0),
        &ZoneLocks::new(),
        &RefineOptions {
            step_mm: 0.1,
            ..RefineOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| {},
        &mut evaluate,
    )
    .expect("the refinement runs");
    assert_eq!(seen.len(), result.evaluations, "one call per evaluation");
    assert_eq!(seen[0], None, "the start has no base");
    let bases: Vec<usize> = seen[1..]
        .iter()
        .map(|base| base.expect("every later call has a base"))
        .collect();
    assert_eq!(bases[0], 0, "the first trials are trials of the start");
    assert!(
        bases.windows(2).all(|pair| pair[0] <= pair[1]),
        "the base only moves forward: {bases:?}"
    );
    assert!(
        bases.iter().enumerate().all(|(i, &base)| base <= i),
        "a base is an evaluation that was already made: {bases:?}"
    );
    let mut distinct = bases.clone();
    distinct.dedup();
    assert!(
        distinct.len() <= 1 + result.iterations,
        "{} bases for {} accepted steps",
        distinct.len(),
        result.iterations
    );
    if result.iterations >= 2 {
        // After an accepted step the next iteration's trials are trials of the accepted one.
        assert!(distinct.len() >= 2, "the base never moved: {bases:?}");
    }
    assert_eq!(
        result.warm_fits,
        result.evaluations - 1,
        "every evaluation but the first was handed a base with a solution"
    );
}

#[test]
fn a_synthetic_evaluator_without_solutions_counts_no_warm_fit() {
    let mut evaluate = |zoned: &ZonedAbsorption, _base: Option<&Evaluation>| {
        let mut evaluation = numbered(zoned, 0);
        evaluation.starts = None;
        Ok(evaluation)
    };
    let result = refine_with(
        &bicolour(0.0),
        &ZoneLocks::new(),
        &RefineOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
        &mut evaluate,
    )
    .expect("the refinement runs");
    assert!(result.evaluations > 1, "the refinement evaluated trials");
    assert_eq!(result.warm_fits, 0, "no base had a solution");
}
