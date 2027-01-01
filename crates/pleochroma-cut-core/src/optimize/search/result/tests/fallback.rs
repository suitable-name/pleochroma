//! The back-off from the nearest eligible miss toward the starting angles.

use super::{
    stepped::{C3, P3, Rig, moved, run, score_of, turned},
    *,
};
use crate::design::Design;
use pleochroma::geometry::meet_solver::MeetConstraint;

/// The score halfway between the states with C3 steeper by `low` and by `high` degrees: a gate
/// there passes the first and refuses the second.
fn between(rig: &Rig, low: f64, high: f64) -> f32 {
    let at = |degrees| score_of(&turned(&rig.design, &[(C3, degrees)]));
    assert!(at(low) < at(high), "a steeper step loses yield");
    f32::midpoint(at(low), at(high))
}

/// [`back_off`] over `misses` with a gate at `before_score`; also the sweeps it ran.
fn backed_off(
    rig: &Rig,
    ctx: &SearchContext<'_>,
    before_score: f32,
    misses: &[Miss<'_>],
    hooks: &SearchHooks<'_>,
) -> (usize, Option<Passed>) {
    let baseline = rig.baseline(before_score);
    let gate = Gate {
        design: &rig.design,
        ctx,
        baseline: &baseline,
        tone_goal: None,
    };
    let before = full_sweep_runs::count();
    let passed = back_off(&gate, misses, hooks, 0).expect("the workers start");
    (full_sweep_runs::count() - before, passed)
}

const fn miss(state: &Design, score: f32, start: usize) -> Miss<'_> {
    Miss {
        score,
        state,
        start,
    }
}

/// Only C3 moved, to `from + degrees` of the starting design.
fn assert_step(rig: &Rig, passed: &Passed, degrees: f64) {
    assert_eq!(moved(&passed.candidate), [C3]);
    let change = passed.candidate.changes[0];
    let from = rig.design.tiers[C3].angle_deg;
    assert_eq!(change.from_deg.to_bits(), from.to_bits());
    assert!(
        (change.to_deg - from - degrees).abs() < 1e-9,
        "accepted {} from {from}, expected +{degrees}",
        change.to_deg
    );
}

/// The step back starts from the miss with the best `Full` score, not the first one, and
/// each share is of the whole change from the starting angle. Fails when the first miss is
/// taken (P3 moves) or the quarter is taken from the half step (+0.125).
#[test]
fn back_off_takes_shares_of_the_nearest_miss_from_the_starting_angles() {
    let rig = Rig::new();
    let worse = turned(&rig.design, &[(P3, 1.0)]);
    let nearest = turned(&rig.design, &[(C3, 1.0)]);
    let misses = [miss(&worse, 2.0, 7), miss(&nearest, 1.0, 3)];
    let ctx = rig.context();
    let hooks = SearchHooks::default();
    // Gate between shares, the share accepted, the sweeps it takes.
    let cases = [(0.5, 1.0, 0.5, 1), (0.25, 0.5, 0.25, 2)];
    for (low, high, accepted, sweeps) in cases {
        let (ran, passed) = backed_off(&rig, &ctx, between(&rig, low, high), &misses, &hooks);
        let passed = passed.expect("a share passes");
        assert_eq!(ran, sweeps, "share {accepted}");
        assert_step(&rig, &passed, accepted);
        assert_eq!(passed.start, 3, "the nearest miss's start");
    }
    let (ran, passed) = backed_off(&rig, &ctx, score_of(&rig.design) - 0.5, &misses, &hooks);
    assert!(passed.is_none());
    assert_eq!(
        ran, BACK_OFF_STEPS,
        "all three shares were tried and refused"
    );
}

/// A run whose end point and pool states all read worse than the gate takes the nearest
/// miss back toward the start, and that rescue is the winner with its own start, score and
/// delta. The yield losses are worked out from the facet planes. Fails when the end point is
/// taken back instead of the nearest miss (the winner names start 0), or nothing is rescued.
#[test]
fn a_back_off_rescue_is_the_winner_of_the_result() {
    let rig = Rig::new();
    let current = turned(&rig.design, &[(C3, 1.0)]);
    let rivals = [Rival {
        design: turned(&rig.design, &[(C3, 0.5)]),
        start: 4,
        screen_score: f32::NEG_INFINITY,
    }];
    let gate_score = between(&rig, 0.25, 0.5);
    let baseline = rig.baseline(gate_score);
    let before = full_sweep_runs::count();
    let (result, evidence) = run(
        &rig.context(),
        &baseline,
        &rig.design,
        &current,
        &rivals,
        1,
        &quiet_summary(),
    )
    .expect("the workers start");

    assert_eq!(
        full_sweep_runs::count() - before,
        3,
        "the end point, the pool state and one step back"
    );
    assert_eq!((result.candidates.len(), evidence.len()), (1, 1));
    let winner = &result.candidates[0];
    assert_eq!(moved(winner), [C3]);
    let turn = winner.changes[0].to_deg - rig.design.tiers[C3].angle_deg;
    assert!((turn - 0.25).abs() < 1e-9, "{turn}");
    assert_eq!((result.best_start, evidence[0].2), (4, 4));
    let full = score_of(&turned(&rig.design, &[(C3, 0.25)]));
    let delta = result.outcome.before_score - result.outcome.after_score;
    assert!((delta - (gate_score - full)).abs() < 1e-3, "{delta}");
    assert_eq!(result.outcome.after, winner.after);
    assert_eq!(result.outcome.changes, winner.changes);
}

/// A share outside the angle bounds is skipped and the next is tried; a share the
/// candidate path refuses never reaches the `Full` gate. Fails when a skipped share ends the
/// back-off or a refused candidate is swept.
#[test]
fn unusable_and_refused_shares_are_skipped() {
    let start = Rig::new();
    let from = start.design.tiers[C3].angle_deg;
    let options = OptimizeOptions {
        angle_bounds: BTreeMap::from([(C3, (from - 0.01, from + 0.2))]),
        ..OptimizeOptions::default()
    };
    let rig = Rig::of(start.design, &options);
    let nearest = turned(&rig.design, &[(C3, 1.0)]);
    let misses = [miss(&nearest, 1.0, 0)];
    let hooks = SearchHooks::default();
    let (ran, passed) = backed_off(
        &rig,
        &rig.context(),
        between(&rig, 0.125, 0.25),
        &misses,
        &hooks,
    );
    assert_eq!(ran, 1, "half and quarter are out of bounds");
    assert_step(&rig, &passed.expect("the eighth passes"), 0.125);

    let unmeasured = BaselineWarningCounts::count(&[
        crate::manufacturability::ManufacturabilityWarning::GeometryIncomplete {
            reason: pleochroma::geometry::stone_metrics::SolidIncompleteReason::ResourceLimit,
        },
    ]);
    let ctx = SearchContext {
        baseline_warnings: &unmeasured,
        ..rig.context()
    };
    let (ran, passed) = backed_off(&rig, &ctx, f32::MAX, &misses, &hooks);
    assert!(passed.is_none() && ran == 0);
}

/// No miss, a miss of depths alone and a cancelled run score nothing. Fails when any of
/// them builds or sweeps a state.
#[test]
fn back_off_without_an_eligible_miss_or_after_a_cancel_scores_nothing() {
    let rig = Rig::new();
    let ctx = rig.context();
    let mut depth_only = rig.design.clone();
    depth_only.tiers[C3].constraint = MeetConstraint::ScaleReference(0.5);
    let angle = turned(&rig.design, &[(C3, 1.0)]);
    let cancelled = AtomicBool::new(true);
    let stopped = SearchHooks {
        cancel: Some(&cancelled),
        on_progress: None,
        on_start: None,
    };
    let running = SearchHooks::default();
    let cases: [(&[Miss<'_>], &SearchHooks<'_>); 3] = [
        (&[], &running),
        (&[miss(&depth_only, 1.0, 0)], &running),
        (&[miss(&angle, 1.0, 0)], &stopped),
    ];
    for (case, (misses, hooks)) in cases.into_iter().enumerate() {
        let (ran, passed) = backed_off(&rig, &ctx, f32::MAX, misses, hooks);
        assert!(passed.is_none() && ran == 0, "case {case}");
    }
}

/// When no share passes, a design without concave tiers is returned as it was: the
/// starting measurements and no edit. Fails when a refused state leaks into the result.
#[test]
fn an_exhausted_back_off_returns_the_start_unchanged() {
    let rig = Rig::new();
    let current = turned(&rig.design, &[(C3, 1.0)]);
    let baseline = rig.baseline(score_of(&rig.design));
    let before = full_sweep_runs::count();
    let (result, evidence) = run(
        &rig.context(),
        &baseline,
        &rig.design,
        &current,
        &[],
        1,
        &quiet_summary(),
    )
    .expect("the workers start");
    assert_eq!(full_sweep_runs::count() - before, 1 + BACK_OFF_STEPS);
    assert_eq!((evidence.len(), result.candidates.len()), (0, 0));
    assert!(!result.outcome.cancelled);
    assert_eq!(result.outcome.after, baseline.before);
    assert_eq!(
        result.outcome.after_score.to_bits(),
        baseline.before_score.to_bits()
    );
    assert_eq!(
        result.outcome.after_yield_loss_pct.to_bits(),
        baseline.before_yield_loss_pct.to_bits()
    );
    assert_eq!(result.outcome.changes, [] as [AngleChange; 0]);
    assert_eq!(result.mast_changes, [] as [MastChange; 0]);
}
