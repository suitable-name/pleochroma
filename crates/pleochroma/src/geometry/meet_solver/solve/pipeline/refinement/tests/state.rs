//! What successive sweeps keep about a picked corner and an unsettled row,
//! and when the refinement counts as converged.

use std::{cell::RefCell, collections::BTreeMap};

use glam::DVec3;

use super::{super::*, assert_close, tier};
use crate::geometry::meet_solver::{
    ConstructiveCause, MeetConstraint, MeetPick, MeetPickPlane, MeetTierInput, SolveStrategy,
    SolvedTier, SolvedTierFacts,
};

/// The two walls `x <= 1` and `z <= 1`, at positions 0 and 1 of every fixture here.
fn walls() -> [MeetTierInput; 2] {
    [
        tier(90.0, &[0.0], MeetConstraint::ScaleReference(1.0), "X"),
        tier(90.0, &[1.0], MeetConstraint::ScaleReference(1.0), "Z"),
    ]
}

/// A horizontal anchor: `y <= mast`, or `y >= -mast` for the angle `-0.0`.
fn level(angle_deg: f64, mast: f64) -> MeetTierInput {
    tier(angle_deg, &[], MeetConstraint::ScaleReference(mast), "L")
}

/// A horizontal meet tier.
fn free() -> MeetTierInput {
    tier(0.0, &[], MeetConstraint::MeetExisting, "M")
}

/// A horizontal tier picked to the corner of the two walls and tier `third`, so its mast is
/// the mast of `third`.
fn picked(third: usize) -> MeetTierInput {
    let plane = |tier: usize, index: f64| MeetPickPlane { tier, index };
    MeetTierInput {
        pick: Some(MeetPick {
            planes: [plane(0, 0.0), plane(1, 1.0), plane(third, 0.0)],
        }),
        ..free()
    }
}

/// A context whose walls are exactly `+X` and `+Z`, so every corner is computed exactly.
fn exact(tiers: &[MeetTierInput]) -> SolveContext<'_> {
    let mut ctx = SolveContext::new(4, tiers);
    ctx.normals[0] = vec![DVec3::X];
    ctx.normals[1] = vec![DVec3::Z];
    ctx
}

fn sweep(ctx: &SolveContext<'_>, run: &mut Run) -> bool {
    ctx.refine_sweep(run, &BTreeMap::new(), &SolveControl::default())
        .expect("not cancelled")
}

fn report(ctx: &SolveContext<'_>, run: &Run) -> (Vec<SolvedTier>, Vec<SolvedTierFacts>) {
    ctx.finish(&run.res, &SolveControl::default())
        .expect("not cancelled")
}

const NOTE: &str = "(picked corner not usable: the picked point is out of range)";

/// Fails when a lost pick is still reported as a successful pick, when the diagnostic
/// or the vertex pick of the lost state survives the recovery, or when the phase-one facts
/// are rewritten by a sweep.
#[test]
fn a_picked_corner_is_lost_and_recovered_between_sweeps() {
    const T: usize = 2;
    const M: usize = 4;
    let [x, z] = walls();
    let tiers = vec![x, z, level(0.0, 0.75), level(0.0, 0.5), picked(T)];
    let ctx = exact(&tiers);
    let control = SolveControl::default();
    let mut run = ctx.start_run(&BTreeMap::new());
    ctx.constructive_phase(&mut run, &BTreeMap::new(), &control)
        .expect("not cancelled");
    let history = report(&ctx, &run).1[M].constructive.clone();
    assert_eq!(history.cause, ConstructiveCause::PickedCorner);
    assert_eq!(history.picked_planes, Some([(0, 0), (1, 0), (T, 0)]));

    // (mast of `T`, mast of `M`, its vertex pick, whether the corner is usable)
    let steps = [
        (0.75, 0.75, None, true),
        // Beyond the domination limit: `M` falls back to the one feasible level, 0.5.
        (8.0, 0.5, Some((0, 1)), false),
        (0.75, 0.75, None, true),
        // Not positive, and no other positive level: `M` stays where it was.
        (-0.5, 0.75, None, false),
    ];
    for (step, (source, mast, pick, usable)) in steps.into_iter().enumerate() {
        run.res.mast[T] = source;
        sweep(&ctx, &mut run);
        assert_close(run.res.mast[M], mast);
        assert_eq!(run.res.last_pick[M], pick, "step {step}");
        assert_eq!(
            run.res.pick_cause[M],
            (!usable).then_some(PICK_CAUSE_RANGE),
            "step {step}"
        );
        let (solved, facts) = report(&ctx, &run);
        let detail = &solved[M].detail;
        assert_eq!(detail.starts_with("picked corner ("), usable, "{detail}");
        assert_eq!(detail.ends_with(NOTE), !usable, "{detail}");
        let strategy = if usable {
            SolveStrategy::DependencyOrder
        } else {
            SolveStrategy::JointGroup
        };
        assert_eq!(solved[M].strategy, strategy, "step {step}");
        assert_eq!(facts[M].constructive, history, "step {step}");
    }
}

/// One sweep of the walls, a horizontal anchor at mast 0.5 and the unsettled tier `M`
/// (mast 0.9, origin `before`), then the report of `M`.
fn sweep_unsettled(anchor_angle: f64, before: Origin) -> (f64, SolvedTier, ConstructiveCause) {
    const M: usize = 3;
    let [x, z] = walls();
    let tiers = vec![x, z, level(anchor_angle, 0.5), free()];
    let ctx = exact(&tiers);
    let mut run = ctx.start_run(&BTreeMap::new());
    run.res.mast[M] = 0.9;
    run.res.origin[M] = before;
    sweep(&ctx, &mut run);
    assert_eq!(run.res.pick_cause[M], None);
    let (mut solved, facts) = report(&ctx, &run);
    (
        run.res.mast[M],
        solved.swap_remove(M),
        facts[M].constructive.cause,
    )
}

/// Fails when an estimated or unset row on a supported vertex is not promoted to a
/// joint group, or one without a positive candidate is.
#[test]
fn an_unsettled_row_is_promoted_only_by_a_supported_vertex() {
    let cases = [
        (Origin::Estimated, SolveStrategy::LeastSquaresFallback, 0.9),
        (Origin::Unset, SolveStrategy::Failed, 0.0_f64),
    ];
    for (before, unsupported, published) in cases {
        // `y <= 0.5`: the corner (1, 0.5, 1) is a supported level.
        let (mast, solved, cause) = sweep_unsettled(0.0, before);
        assert_close(mast, 0.5);
        assert_eq!(solved.strategy, SolveStrategy::JointGroup);
        assert!(solved.detail.contains("level 0 of 1"), "{}", solved.detail);
        assert_eq!(cause, ConstructiveCause::Unsettled);

        // `y >= -0.5`: the only corner is at y = -0.5, not a positive level.
        let (mast, solved, cause) = sweep_unsettled(-0.0, before);
        assert_eq!(mast.to_bits(), 0.9_f64.to_bits());
        assert_eq!(solved.strategy, unsupported);
        assert_eq!(solved.mast.to_bits(), published.to_bits());
        assert_eq!(cause, ConstructiveCause::Unsettled);
    }
}

/// Positions of the two tiers that pick each other, and of the level tier, in [`swapping`].
const P: usize = 2;
const Q: usize = 3;
const N: usize = 4;

/// The refinement phase on two tiers picked to each other's corner (every sweep swaps their
/// masts) and a level tier under both, from the given masts.
struct PhaseRun {
    masts: [f64; 3],
    sweeps: usize,
    converged: bool,
    progress: Vec<(u32, u32, u32, u32)>,
    detail: String,
}

fn swapping(p: f64, q: f64) -> PhaseRun {
    let [x, z] = walls();
    let tiers = vec![x, z, picked(Q), picked(P), free()];
    let ctx = exact(&tiers);
    let seen = RefCell::new(Vec::new());
    let record = |r: SolveProgress| {
        assert_eq!(r.phase, SolvePhase::Refine);
        seen.borrow_mut()
            .push((r.sweep, r.max_sweeps, r.blocks_done, r.blocks_total));
    };
    let control = SolveControl::with_progress(&record);
    let mut run = ctx.start_run(&BTreeMap::new());
    run.res.mast[P] = p;
    run.res.mast[Q] = q;
    run.res.mast[N] = p.min(q);
    ctx.refine_phase(&mut run, &BTreeMap::new(), &control)
        .expect("not cancelled");
    let detail = report(&ctx, &run).0.swap_remove(N).detail;
    PhaseRun {
        masts: [run.res.mast[P], run.res.mast[Q], run.res.mast[N]],
        sweeps: run.res.refine_sweeps,
        converged: run.res.converged,
        progress: seen.into_inner(),
        detail,
    }
}

/// The progress of `sweeps` sweeps over five tiers: a start and an end report each.
fn pairs(sweeps: u32) -> Vec<(u32, u32, u32, u32)> {
    (1..=sweeps)
        .flat_map(|s| [(s, 4, 0, 5), (s, 4, 5, 5)])
        .collect()
}

/// Fails when a fixed point takes more than one sweep or is not called converged, when
/// a changing geometry stops early (after three sweeps the two masts are swapped) or is
/// called converged.
#[test]
fn a_fixed_point_ends_after_one_sweep_and_a_swap_runs_all_four() {
    let fixed = swapping(0.75, 0.75);
    assert_eq!((fixed.sweeps, fixed.converged), (1, true));
    assert_eq!(fixed.progress, pairs(1));
    fixed
        .masts
        .iter()
        .for_each(|&mast| assert_close(mast, 0.75));
    assert!(
        fixed.detail.contains("after 1 sweep(s) (converged)"),
        "{}",
        fixed.detail
    );

    let swap = swapping(0.5, 0.75);
    assert_eq!((swap.sweeps, swap.converged), (4, false));
    assert_eq!(swap.progress, pairs(4));
    assert_close(swap.masts[0], 0.5);
    assert_close(swap.masts[1], 0.75);
    assert_close(swap.masts[2], 0.5);
    assert!(
        swap.detail.contains("after 4 sweep(s) (sweep cap)"),
        "{}",
        swap.detail
    );
}

/// One sweep in which only `M` can move, from mast `old` to the mast `new` of the anchor it
/// is picked to, with a spare anchor whose working mast is `spare`. Returns whether the
/// sweep counted as converged.
fn converges(old: f64, new: f64, spare: f64) -> bool {
    const T: usize = 2;
    const M: usize = 3;
    const SPARE: usize = 4;
    let [x, z] = walls();
    let tiers = vec![x, z, level(0.0, 1.0), picked(T), level(-0.0, 0.5)];
    let ctx = exact(&tiers);
    let mut run = ctx.start_run(&BTreeMap::new());
    run.res.mast[T] = new;
    run.res.mast[M] = old;
    run.res.mast[SPARE] = spare;
    let converged = sweep(&ctx, &mut run);
    assert_eq!(run.res.mast[M].to_bits(), new.to_bits());
    converged
}

/// A pair `(old, new)` near 1.0 whose relative change is exactly the threshold `1e-12`.
fn exactly_at_threshold() -> (f64, f64) {
    (4504_u32..4600)
        .flat_map(|ulps| (-4_i64..=4).map(move |nudge| (ulps, nudge)))
        .find_map(|(ulps, nudge)| {
            let change = f64::from(ulps) * f64::EPSILON;
            let old = f64::from_bits((change / 1e-12).to_bits().wrapping_add_signed(nudge));
            let new = old + change;
            let exact = (new - old).to_bits() == change.to_bits()
                && ((new - old) / old).to_bits() == 1e-12_f64.to_bits();
            exact.then_some((old, new))
        })
        .expect("the quotient steps by less than one ulp of 1e-12, so it is hit")
}

/// Fails when the threshold is not strict (`<=` calls the exact 1e-12 pair converged),
/// or another threshold is used.
#[test]
fn the_convergence_threshold_is_strict() {
    let (old, new) = exactly_at_threshold();
    assert!(!converges(old, new, 0.5), "{old} -> {new}");
    assert!(converges(old, new.next_down(), 0.5));
    // 4503 and 4504 units of 2^-52 bracket 1e-12 at mast 1.0.
    assert!(converges(1.0, 4503.0_f64.mul_add(f64::EPSILON, 1.0), 0.5));
    assert!(!converges(1.0, 4504.0_f64.mul_add(f64::EPSILON, 1.0), 0.5));
    // A mast below the denominator floor 1e-9 is measured against the floor.
    let below = 1e-9_f64.next_down();
    assert!(converges(below, below + 0.5e-21, 0.5));
    assert!(!converges(below, below + 2e-21, 0.5));
}

/// Fails without the denominator floor (a zero mast gives 0 / 0), or when a NaN change
/// is dropped from the maximum. No input of a solve produces a non-finite mast (inputs are
/// validated, and both rules accept only finite values), so the run state is set directly.
#[test]
fn a_zero_mast_converges_and_a_non_finite_change_does_not() {
    assert!(converges(1.0, 1.0, 0.0));
    assert!(!converges(1.0, 1.0, f64::NAN));
    assert!(!converges(1.0, 1.0, f64::INFINITY));
    assert!(!converges(f64::NAN, 1.0, 0.5));
    assert!(!converges(f64::INFINITY, 1.0, 0.5));
}
