//! What a projection does between its seed and its verdict: certification, backtracking and
//! refusal, correction by correction.
use super::{
    FeasibleSpace, Script, Trace, Tried,
    tests::{feasible, octahedron, space, stretched},
};
use crate::{
    Design,
    meet_preservation::{MeetPreservationBaseline, PreservationPolicy, PreservationViolation},
    optimize::space::SearchSpace,
};
use pleochroma::geometry::meet_solver::SolveControl;

const NO_IMPROVEMENT: &str = "line search (no improving bounded correction)";

/// The octahedron with the first crown facet turned 0.2 degrees off the apex. With only that
/// angle free, 45 degrees is the one value that restores the apex.
fn turned(design: &Design) -> Design {
    let mut proposed = design.clone();
    proposed.tiers[0].angle_deg = 45.2;
    proposed
}

fn run(
    feasible: &FeasibleSpace,
    proposed: &Design,
    space: &SearchSpace,
    script: Script,
) -> (Result<Design, PreservationViolation>, Trace) {
    let mut trace = Trace {
        record_probes: true,
        script,
        ..Trace::default()
    };
    let result = feasible
        .project_controlled(proposed, space, &SolveControl::default(), &mut trace)
        .map(|(design, _)| design);
    (result, trace)
}

/// The stage and the reason of a projection that failed.
fn failed(result: Result<Design, PreservationViolation>) -> (String, PreservationViolation) {
    match result {
        Err(PreservationViolation::ProjectionFailed { stage, reason }) => (stage, *reason),
        other => panic!("not a failed projection: {other:?}"),
    }
}

/// The probes of one correction, in the order tried.
fn of(trace: &Trace, correction: u64) -> Vec<(f64, Tried)> {
    trace
        .script
        .tried
        .iter()
        .filter(|(i, ..)| *i == correction)
        .map(|&(_, factor, what)| (factor, what))
        .collect()
}

/// A renamed tier is stale and a stopped run is cancelled, both before any correction.
#[test]
fn stale_and_cancelled_proposals_take_no_correction() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0], Vec::new());
    let mut renamed = turned(&original);
    renamed.tiers[0].name = "other".to_owned();
    let (result, trace) = run(&feasible, &renamed, &space(&[]), Script::default());
    assert_eq!(result, Err(PreservationViolation::StaleCandidate));
    assert_eq!((trace.iterations, trace.script.tried.len()), (0, 0));

    let stop = || true;
    let mut trace = Trace::default();
    let result = feasible.project_controlled(
        &turned(&original),
        &space(&[]),
        &SolveControl::with_stop(&stop),
        &mut trace,
    );
    assert!(matches!(result, Err(PreservationViolation::Cancelled)));
    assert_eq!(trace.iterations, 0);
}

/// Control: a proposal that keeps every meet is certified as it is, with no correction.
#[test]
fn a_valid_proposal_is_returned_without_a_correction() {
    let original = octahedron();
    let all = vec![0, 1, 2, 3, 4];
    let feasible = feasible(&original, all.clone(), all);
    let proposed = stretched(&original);
    let (result, trace) = run(&feasible, &proposed, &space(&[]), Script::default());
    assert_eq!(result, Ok(proposed));
    assert_eq!((trace.iterations, trace.script.tried.len()), (0, 0));
    assert_eq!(trace.last_probe, None);
}

/// The turned facet is corrected back to the one feasible angle, and the result passes a
/// gate captured anew. The turn requested of the gate is `tan 45.2 - tan 45` for that tier.
/// Fails when an uncertified iterate is returned or the request is read from a probe.
#[test]
fn a_correctable_proposal_ends_at_the_only_feasible_angle() {
    let original = octahedron();
    let mut feasible = feasible(&original, vec![0], Vec::new());
    let proposed = turned(&original);
    let expected = 45.2_f64.to_radians().tan() - 1.0;
    let turn = feasible.requested_turn(&proposed).into_owned();
    assert!((turn[0] - expected).abs() < 1e-9, "{turn:?}");
    assert_eq!(&turn[1..], [0.0; 4]);

    let (result, trace) = run(&feasible, &proposed, &space(&[]), Script::default());
    let design = result.expect("correctable");
    assert!((design.tiers[0].angle_deg - 45.0).abs() < 1e-3);
    assert_eq!(&design.tiers[1..], &original.tiers[1..]);
    MeetPreservationBaseline::capture(&original)
        .expect("captures")
        .validate(&design, PreservationPolicy::OPTIMIZE)
        .expect("an independent gate accepts the result");
    assert!(trace.iterations >= 1);
    assert_eq!(
        trace.script.tried.last().map(|t| t.2),
        Some(Tried::Certified)
    );

    let request: Vec<f64> = vec![0.25, 0.0, 0.0, 0.0, 0.0];
    feasible.turn_request = Some(request.clone().into());
    assert_eq!(&*feasible.requested_turn(&proposed), &request[..]);
    feasible.turn_request = Some(vec![0.25].into());
    assert_eq!(&*feasible.requested_turn(&proposed), &turn[..]);
}

/// The full step leaves the bounds, the half step strictly lowers the residual and is
/// taken, and the run ends refused once no factor fits. Fails when a failed full step ends the
/// search or the last iterate is returned uncertified.
#[test]
fn a_failed_full_step_backtracks_and_a_bound_short_of_the_answer_is_refused() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0], Vec::new());
    let bounds = space(&[(0, (45.03, 45.3))]);
    let (result, trace) = run(&feasible, &turned(&original), &bounds, Script::default());
    let first = of(&trace, 1);
    assert_eq!(first.len(), 2, "{first:?}");
    assert_eq!(first[0], (1.0, Tried::Unbuildable));
    assert!(
        matches!(
            first[1],
            (f, Tried::Improved { before, after })
                if f.to_bits() == 0.5_f64.to_bits() && after < before
        ),
        "{first:?}"
    );
    let last = of(&trace, trace.iterations);
    assert_eq!(last.len(), 4, "{last:?}");
    assert!(
        last.iter()
            .all(|(_, what)| !matches!(what, Tried::Improved { .. } | Tried::Certified)),
        "{last:?}"
    );
    let (stage, reason) = failed(result);
    assert_eq!(stage, NO_IMPROVEMENT);
    assert!(!matches!(
        reason,
        PreservationViolation::Cancelled | PreservationViolation::StaleCandidate
    ));
    let reached = trace.closest_probe.expect("reached").tiers[0].angle_deg;
    assert!((45.03..45.11).contains(&reached), "{reached}");
}

/// A probe whose residuals cannot be read is passed over for the next smaller one.
#[test]
fn a_probe_without_residuals_is_passed_over() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0], Vec::new());
    let bounds = space(&[(0, (45.03, 45.3))]);
    let script = Script {
        blind: Some((1, 0.5)),
        ..Script::default()
    };
    let (_, trace) = run(&feasible, &turned(&original), &bounds, script);
    let first = of(&trace, 1);
    assert_eq!(first.len(), 3, "{first:?}");
    assert_eq!(first[1], (0.5, Tried::NoResidual));
    assert!(matches!(
        first[2],
        (f, Tried::Improved { .. }) if f.to_bits() == 0.25_f64.to_bits()
    ));
}

/// When the corrections run out, the last iterate stays refused, for the reason the
/// line search gave, and is not solved again. Fails when it is returned without a certificate
/// or judged a second time (four solves).
#[test]
fn an_exhausted_correction_count_refuses_the_last_iterate() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0], Vec::new());
    let bounds = space(&[(0, (45.03, 45.3))]);
    let script = Script {
        corrections: Some(1),
        ..Script::default()
    };
    let solves = || feasible.baseline.diagnostics().phase_calls[2];
    let before = solves();
    let (result, trace) = run(&feasible, &turned(&original), &bounds, script);
    // The seed, the one column and the half step; the full step is never built.
    assert_eq!(solves() - before, 3);
    let (stage, reason) = failed(result);
    assert_eq!(stage, "iteration limit");
    assert!(!matches!(
        reason,
        PreservationViolation::Cancelled | PreservationViolation::StaleCandidate
    ));
    assert_eq!(trace.iterations, 1);
    assert_eq!(trace.last_probe, trace.closest_probe);
    let last = trace.last_probe.expect("the last iterate").tiers[0].angle_deg;
    assert!((last - 45.1).abs() < 0.01, "{last}");
}

/// A variable that can move nothing leaves the residual equal, and an equal residual is
/// no improvement. Fails with `<=`, which would spend every correction.
#[test]
fn an_equal_residual_is_not_an_improvement() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0], Vec::new());
    let fixed = space(&[(0, (45.2, 45.2))]);
    let (result, trace) = run(&feasible, &turned(&original), &fixed, Script::default());
    assert_eq!(failed(result).0, NO_IMPROVEMENT);
    assert_eq!(trace.iterations, 1);
    let tried = of(&trace, 1);
    assert_eq!(tried.len(), 4);
    assert!(
        tried.iter().all(|(_, what)| matches!(
            what,
            Tried::NotImproved { before, after } if before.to_bits() == after.to_bits()
        )),
        "{tried:?}"
    );
}

/// Crown facets laid almost flat leave the apex planes parallel, so the refused seed has
/// no residual to correct.
#[test]
fn a_seed_without_residuals_fails_at_the_residual_stage() {
    let original = octahedron();
    let feasible = feasible(&original, vec![0, 1, 2, 3], Vec::new());
    let mut flat = original;
    for tier in &mut flat.tiers[..4] {
        tier.angle_deg = 1e-6;
    }
    let (result, trace) = run(&feasible, &flat, &space(&[]), Script::default());
    assert_eq!(failed(result).0, "junction residual evaluation");
    assert_eq!((trace.iterations, trace.script.tried.len()), (1, 0));
}
