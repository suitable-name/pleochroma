//! Putting changed tiers of a refused concave state back, its subset order, its
//! attempt limit and the result cap on every way out.
//!
//! A steeper step loses yield and a flatter one gains it, so which subset passes follows from
//! the hand-worked volume ([`loss`](super::stepped::loss)).

use super::{
    super::record::{Fault, arm_fault},
    stepped::{C2, C3, C4, P2, P3, P4, P5, Rig, concave, moved, run, score_of, stepped, turned},
    *,
};
use crate::design::Design;

/// One pass of the harm of C2 and C4 against the gain of P2: the whole state loses yield, and
/// so does every share of it, but putting C2 or C4 back gains. Putting C4 back gains more.
const TWO_WAYS: [(usize, f64); 3] = [(C2, 0.3), (C4, 0.9), (P2, -0.8)];

fn concave_rig() -> Rig {
    Rig::of(concave(), &OptimizeOptions::default())
}

/// The preconditions of [`TWO_WAYS`], by hand.
fn check_two_ways(design: &Design) {
    let start = score_of(design);
    for share in [1.0, 0.5, 0.25, 0.125] {
        let scaled = TWO_WAYS.map(|(tier, degrees)| (tier, share * degrees));
        assert!(score_of(&turned(design, &scaled)) > start, "share {share}");
    }
    let without = |skipped: usize| {
        let kept: Vec<_> = TWO_WAYS
            .into_iter()
            .filter(|&(tier, _)| tier != skipped)
            .collect();
        score_of(&turned(design, &kept))
    };
    assert!(without(C4) < without(C2) && without(C2) < start);
    assert!(without(P2) > start);
}

/// [`revert_refused`] on `current` and `rivals` with a gate at `before_score`; also the sweeps.
fn reverted(
    rig: &Rig,
    before_score: f32,
    current: &Design,
    rivals: &[Rival],
    keep: usize,
) -> (usize, Vec<Passed>) {
    let ctx = rig.context();
    let baseline = rig.baseline(before_score);
    let gate = Gate {
        design: &rig.design,
        ctx: &ctx,
        baseline: &baseline,
        tone_goal: None,
    };
    let before = full_sweep_runs::count();
    let passed = revert_refused(
        &gate,
        current,
        rivals,
        keep,
        &quiet_summary(),
        &SearchHooks::default(),
    )
    .expect("the workers start");
    (full_sweep_runs::count() - before, passed)
}

fn rival(rig: &Rig, changes: &[(usize, f64)], start: usize) -> Rival {
    Rival {
        design: turned(&rig.design, changes),
        start,
        screen_score: f32::NEG_INFINITY,
    }
}

/// The changes of one case, the tiers the accepted state keeps and the sweeps it takes.
struct FewestCase {
    changes: &'static [(usize, f64)],
    kept: &'static [usize],
    sweeps: usize,
}

/// A set bit of the mask puts that changed tier back, subsets are tried smallest first and
/// no larger one once a size passed. Fails when the mask is read the other way (another tier
/// survives) or a larger subset is swept after a success.
#[test]
fn the_fewest_tiers_are_put_back_first() {
    let rig = Rig::new();
    let start = score_of(&rig.design);
    // Changes, the tiers the accepted state keeps, the sweeps.
    let case = |changes, kept, sweeps| FewestCase {
        changes,
        kept,
        sweeps,
    };
    let cases: [FewestCase; 3] = [
        case(&[(C2, 1.0), (C4, -0.5)], &[C4], 2),
        case(&[(C2, 1.0), (C4, -0.5), (P3, -0.3)], &[C4, P3], 3),
        case(&[(C2, 1.0), (C3, 1.0), (C4, -0.5)], &[C4], 6),
    ];
    for FewestCase {
        changes,
        kept,
        sweeps,
    } in cases
    {
        let current = turned(&rig.design, changes);
        let expected: Vec<_> = changes
            .iter()
            .copied()
            .filter(|(tier, _)| kept.contains(tier))
            .collect();
        assert!(score_of(&turned(&rig.design, &expected)) < start);
        assert!(score_of(&current) > start);
        let (ran, passed) = reverted(&rig, start, &current, &[], 4);
        assert_eq!(ran, sweeps, "{changes:?}");
        assert_eq!(passed.len(), 1, "{changes:?}");
        assert_eq!(moved(&passed[0].candidate), kept);
    }
}

/// One changed tier and more than six are left alone, six are taken apart up to the
/// sixteen attempts, and a rival's accepted state keeps the rival's start. Fails when the tier
/// limits or the cap move, or the start of the end point is credited.
#[test]
fn the_tier_count_limits_and_the_attempt_cap_hold() {
    let rig = Rig::new();
    let harm = |tiers: &[usize]| {
        let changes: Vec<_> = tiers.iter().map(|&tier| (tier, 0.1)).collect();
        turned(&rig.design, &changes)
    };
    let cases: [(&[usize], usize); 3] = [
        (&[C4], 0),
        (&[C2, C3, C4, P2, P3, P4], 16),
        (&[C2, C3, C4, P2, P3, P4, P5], 0),
    ];
    for (tiers, sweeps) in cases {
        let (ran, passed) = reverted(&rig, -1.0, &harm(tiers), &[], 1);
        assert_eq!(ran, sweeps, "{} changes", tiers.len());
        assert_eq!(passed.len(), 0);
    }
    let rivals = [rival(&rig, &[(C2, 1.0), (C4, -0.5)], 5)];
    let current = turned(&rig.design, &[(C4, 0.5)]);
    let (ran, passed) = reverted(&rig, score_of(&rig.design), &current, &rivals, 1);
    assert_eq!(ran, 2, "the end point's single change is not taken apart");
    assert_eq!(passed.len(), 1);
    assert_eq!(passed[0].start, 5);
}

/// The sixteen attempts are shared by the end point and the rivals, and a subset refused
/// before scoring spends one. Fails when each state gets its own count (nine sweeps) or a
/// refusal is free.
#[test]
fn the_attempts_are_shared_across_states_and_count_early_refusals() {
    let start = Rig::new();
    let from = start.design.tiers[C3].angle_deg;
    let options = OptimizeOptions {
        angle_bounds: BTreeMap::from([(C3, (from - 0.01, from + 0.01))]),
        ..OptimizeOptions::default()
    };
    let rig = Rig::of(start.design, &options);
    let harm = |degrees| [(C2, degrees), (C3, degrees), (C4, degrees)];
    let rivals = [rival(&rig, &harm(0.5), 1), rival(&rig, &harm(0.2), 2)];
    let current = turned(&rig.design, &harm(0.3));
    let (ran, passed) = reverted(&rig, -1.0, &current, &rivals, 1);
    // Of each state's six subsets the three that put C3 back are scored; the third state has
    // four attempts left, two of them refused early.
    assert_eq!(ran, 3 + 3 + 2);
    assert_eq!(passed.len(), 0);
}

/// One run of the reversion and what it must give.
struct ConcaveCase<'a> {
    rig: &'a Rig,
    changes: &'a [(usize, f64)],
    fault: Option<Fault>,
    sweeps: usize,
    kept: usize,
}

/// Only a concave design with no earlier pass and no cancellation reverts. Fails when a
/// flat design reverts, or a passing or cancelled run does.
#[test]
fn only_a_concave_design_without_a_pass_reverts() {
    let flat = Rig::new();
    let carved = concave_rig();
    check_two_ways(&stepped());
    // The rig, the changes, the fault, the sweeps and the candidates.
    let of = |rig, changes, fault, sweeps, kept| ConcaveCase {
        rig,
        changes,
        fault,
        sweeps,
        kept,
    };
    let cases: [ConcaveCase<'_>; 4] = [
        of(&flat, &TWO_WAYS, None, 4, 0),
        of(&carved, &TWO_WAYS, None, 7, 1),
        of(&carved, &[(C4, -0.5)], None, 1, 1),
        of(&carved, &TWO_WAYS, Some(Fault::CancelBeforeSweep), 0, 0),
    ];
    for (case, expected) in cases.into_iter().enumerate() {
        let ConcaveCase {
            rig,
            changes,
            fault,
            sweeps,
            kept,
        } = expected;
        let cancel = AtomicBool::new(false);
        let ctx = SearchContext {
            cancel: Some(&cancel),
            ..rig.context()
        };
        if let Some(fault) = fault {
            arm_fault(0, fault);
        }
        let before = full_sweep_runs::count();
        let (result, _) = run(
            &ctx,
            &rig.baseline(score_of(&rig.design)),
            &rig.design,
            &turned(&rig.design, changes),
            &[],
            1,
            &quiet_summary(),
        )
        .expect("the workers start");
        assert_eq!(full_sweep_runs::count() - before, sweeps, "case {case}");
        assert_eq!(result.candidates.len(), kept, "case {case}");
    }
}

fn moves_in(candidates: &[OptimizeCandidate]) -> Vec<Vec<usize>> {
    candidates.iter().map(moved).collect()
}

/// The public result of a capped run: one candidate, the better pass, with aligned evidence.
fn assert_best_only(rig: &Rig, result: &OptimizeResult, evidence: &RankedCandidates, start: usize) {
    assert_eq!(moves_in(&result.candidates), [vec![C2, P2]], "keep the best one");
    assert_eq!(evidence.len(), 1);
    assert_eq!(result.best_start, start);
    assert_eq!(evidence[0].2, start);
    let best = turned(&rig.design, &[(C2, 0.3), (P2, -0.8)]);
    for tier in [C2, C4, P2] {
        assert!((evidence[0].0.tiers[tier].angle_deg - best.tiers[tier].angle_deg).abs() < 1e-9);
    }
    assert!((result.outcome.after_score - score_of(&best)).abs() < 1e-3);
    assert_eq!(result.outcome.changes, result.candidates[0].changes);
}

/// A cancel between two subsets of one size, with two passes already found,
/// publishes neither; without one the run returns the best alone. Fails when a cancelled run
/// returns the passes it had, or the cap is lost.
#[test]
fn a_cancel_during_reversion_publishes_no_candidate() {
    let rig = concave_rig();
    check_two_ways(&stepped());
    let current = turned(&rig.design, &TWO_WAYS);
    let baseline = rig.baseline(score_of(&rig.design));
    // The end point, three back-off shares, then the two passing subsets: cancel on the second.
    for (fault, sweeps) in [(Some(5), 6), (None, 7)] {
        let cancel = AtomicBool::new(false);
        let ctx = SearchContext {
            cancel: Some(&cancel),
            ..rig.context()
        };
        if let Some(scoring) = fault {
            arm_fault(scoring, Fault::CancelAfterSweep);
        }
        let before = full_sweep_runs::count();
        let (result, evidence) = run(
            &ctx,
            &baseline,
            &rig.design,
            &current,
            &[],
            1,
            &quiet_summary(),
        )
        .expect("the workers start");
        assert_eq!(full_sweep_runs::count() - before, sweeps);
        assert_eq!(result.outcome.cancelled, fault.is_some());
        if fault.is_some() {
            assert_eq!(result.candidates.len(), 0);
            assert_eq!(evidence.len(), 0);
            assert_eq!(result.outcome.changes, []);
        } else {
            assert_best_only(&rig, &result, &evidence, 0);
        }
    }
    let (_, both) = reverted(&rig, score_of(&rig.design), &current, &[], 2);
    assert_eq!(both.len(), 2);
    assert_eq!(moved(&both[0].candidate), [C2, P2]);
    assert_eq!(moved(&both[1].candidate), [C4, P2]);
}

/// Running out of attempts with two passes found returns at most `keep` states, best
/// first. Fails when the attempt-limit exit returns the passes unsorted and uncut.
#[test]
fn the_attempt_limit_keeps_the_result_cap() {
    let rig = concave_rig();
    check_two_ways(&stepped());
    let harm = |degrees| [(C2, degrees), (C3, degrees), (C4, degrees)];
    // Six, six and two attempts without a pass, then the two passes as attempts 15 and 16.
    let current = turned(&rig.design, &harm(0.3));
    let rivals = [
        rival(&rig, &harm(0.5), 1),
        rival(&rig, &[(C2, 0.6), (C4, 0.6)], 2),
        rival(&rig, &TWO_WAYS, 3),
    ];
    let start = score_of(&rig.design);
    let nearest = score_of(&rivals[2].design);
    for state in [&current, &rivals[0].design, &rivals[1].design] {
        assert!(start < nearest && nearest < score_of(state));
    }
    let before = full_sweep_runs::count();
    let (result, evidence) = run(
        &rig.context(),
        &rig.baseline(start),
        &rig.design,
        &current,
        &rivals,
        1,
        &quiet_summary(),
    )
    .expect("the workers start");
    // Four states, three back-off shares and sixteen reverted states.
    assert_eq!(full_sweep_runs::count() - before, 4 + 3 + 16);
    assert!(!result.outcome.cancelled);
    assert_best_only(&rig, &result, &evidence, 3);

    // Keep both real passes from the same boundary. They were found in the opposite order.
    let (attempts, passes) = reverted(&rig, start, &current, &rivals, 2);
    assert_eq!(attempts, 16);
    let mut candidates: Vec<_> = passes.into_iter().map(|pass| pass.candidate).collect();
    assert_eq!(moves_in(&candidates), [vec![C2, P2], vec![C4, P2]]);
    assert_ne!(
        moves_in(&candidates),
        [vec![C2, P2]],
        "returning both passes fails the same check even after sorting"
    );
    candidates.reverse();
    assert_ne!(
        moves_in(&candidates[..1]),
        [vec![C2, P2]],
        "cutting the passes before sorting keeps the wrong one"
    );
}
