//! One refinement sweep is a simultaneous update, and the level a tier
//! moves to follows the eligibility, named and nearest rules.

use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_1_SQRT_2, SQRT_2},
};

use glam::DVec3;

use super::*;
use crate::geometry::meet_solver::{MeetConstraint, MeetTierInput, work_probe::measure};

/// A tier with one optional name and no pick.
pub(super) fn tier(
    angle_deg: f64,
    indices: &[f64],
    constraint: MeetConstraint,
    name: &str,
) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: vec![name.to_string()],
        pick: None,
    }
}

/// `actual` equals the hand-worked `expected` up to the rounding of the wall normals.
#[track_caller]
pub(super) fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-12,
        "{actual} differs from {expected}"
    );
}

/// Walls `|x|, |z| <= 1`, a culet at `y >= -0.6`, a horizontal tier `T1` (`y <= a`) and a
/// 45 degree crown tier `C1` at index 0.5 that names `T1`, so `n . v = (x + z) / 2 + y /
/// sqrt(2)`. `order` lists the rows 0 = walls, 1 = culet, 2 = `T1`, 3 = `C1`.
fn coupled_rows(order: [usize; 4], fixed: bool) -> Vec<MeetTierInput> {
    let moving = |constraint: MeetConstraint| {
        if fixed {
            MeetConstraint::ScaleReference(0.6)
        } else {
            constraint
        }
    };
    let rows = [
        tier(
            90.0,
            &[0.0, 1.0, 2.0, 3.0],
            MeetConstraint::ScaleReference(1.0),
            "walls",
        ),
        tier(-0.0, &[], MeetConstraint::ScaleReference(0.6), "base"),
        tier(0.0, &[], moving(MeetConstraint::MeetExisting), "T1"),
        tier(
            45.0,
            &[0.5],
            moving(MeetConstraint::MeetNamed(vec!["T1".to_string()])),
            "C1",
        ),
    ];
    order.iter().map(|&row| rows[row].clone()).collect()
}

/// The result of one sweep of [`coupled_rows`] from masts `a = 0.6`, `b = 0.6`, then of a
/// second sweep, with `a` and `b` at the positions `order` gives them.
fn check_coupled_sweeps(order: [usize; 4]) {
    let at = |row: usize| order.iter().position(|&r| r == row).expect("a row of four");
    let (walls, base, a_row, b_row) = (at(0), at(1), at(2), at(3));
    let tiers = coupled_rows(order, false);
    let ctx = SolveContext::new(4, &tiers);
    assert_eq!(ctx.resolved_named[b_row], [a_row]);
    assert_eq!(ctx.normals[a_row][0], DVec3::Y);

    let control = SolveControl::default();
    let overrides = BTreeMap::new();
    let mut run = ctx.start_run(&BTreeMap::new());
    run.res.mast[a_row] = 0.6;
    run.res.mast[b_row] = 0.6;
    let (converged, work) = measure(|| {
        ctx.refine_sweep(&mut run, &overrides, &control)
            .expect("not cancelled")
    });
    assert!(!converged);
    // Seven real planes: every triple of them is solved once.
    assert_eq!(work.rebuilt_triples, 35);
    // `T1` from the old vector: the vertex of `C1` (at 0.6) with the walls x = 1, z = -1.
    assert_close(run.res.mast[a_row], 0.6 * SQRT_2);
    // `C1` from the old vector: the corner (1, 0.6, 1), incident to `T1` at its old mast.
    // Reading the new `T1` mast would leave no named level (mast 1 - 0.6 / sqrt(2)); a
    // rebuilt arrangement would give 1.6.
    assert_close(run.res.mast[b_row], 0.6_f64.mul_add(FRAC_1_SQRT_2, 1.0));
    assert_eq!(run.res.mast[walls].to_bits(), 1.0_f64.to_bits());
    assert_eq!(run.res.mast[base].to_bits(), 0.6_f64.to_bits());

    // The witness of the sequential answer: with the new `T1` mast in the arrangement the
    // corner (1, 0.6 * sqrt(2), 1) gives `C1` the mast 1.6.
    ctx.refine_sweep(&mut run, &overrides, &control)
        .expect("not cancelled");
    assert_close(run.res.mast[b_row], 1.6);
}

/// Fails when a sweep reads a mast it has already written, or rebuilds the candidate
/// triples between tiers (`C1` then gets 0.5757 or 1.6 instead of 1.4243), also with the
/// rows and references remapped.
#[test]
fn a_sweep_updates_coupled_tiers_from_the_masts_it_started_with() {
    check_coupled_sweeps([0, 1, 2, 3]);
    check_coupled_sweeps([3, 0, 2, 1]);
}

/// Control: fails when a schedule of anchors only enumerates the arrangement, or moves
/// an anchor mast.
#[test]
fn a_sweep_of_anchors_only_does_no_work() {
    let tiers = coupled_rows([0, 1, 2, 3], true);
    let ctx = SolveContext::new(4, &tiers);
    let mut run = ctx.start_run(&BTreeMap::new());
    let before: Vec<u64> = run.res.mast.iter().map(|m| m.to_bits()).collect();
    let (converged, work) = measure(|| {
        ctx.refine_sweep(&mut run, &BTreeMap::new(), &SolveControl::default())
            .expect("not cancelled")
    });
    assert!(converged);
    assert_eq!(work.rebuilt_triples, 0);
    let after: Vec<u64> = run.res.mast.iter().map(|m| m.to_bits()).collect();
    assert_eq!(after, before);
}

/// The moving tier of [`level_rows`].
const MOVING: usize = 1;

/// A reference wall `R` (`x <= 1`) and a horizontal meet tier `M`, so `n . v` of `M` is `y`.
fn level_rows(named: bool) -> Vec<MeetTierInput> {
    let constraint = if named {
        MeetConstraint::MeetNamed(vec!["R".to_string()])
    } else {
        MeetConstraint::MeetExisting
    };
    vec![
        tier(90.0, &[], MeetConstraint::ScaleReference(1.0), "R"),
        tier(0.0, &[], constraint, "M"),
    ]
}

/// A hand-made candidate vertex at `(x, y, 0)`.
const fn point(x: f64, y: f64, violated: Option<usize>, owners: [usize; 3]) -> CandidateVertex {
    CandidateVertex {
        v: DVec3::new(x, y, 0.0),
        violated,
        owners,
    }
}

/// What `refine_tier` did to `M`: the written mast (`None` when nothing was written), the
/// pick and the origin.
struct Outcome {
    mast: Option<f64>,
    pick: Option<(usize, usize)>,
    origin_is_refined: bool,
    origin_is_estimated: bool,
}

/// One `refine_tier` of `M` at mast 1.0, estimated before.
fn refine_moving(named: bool, overridden: bool, cands: &[CandidateVertex]) -> Outcome {
    const SENTINEL: f64 = -123.0;
    let tiers = level_rows(named);
    let mut ctx = SolveContext::new(4, &tiers);
    ctx.normals[0] = vec![DVec3::X];
    assert_eq!(ctx.normals[MOVING], [DVec3::Y]);
    assert_eq!(ctx.resolved_named[MOVING].len(), usize::from(named));
    let mut run = ctx.start_run(&BTreeMap::new());
    run.res.mast[MOVING] = 1.0;
    run.res.origin[MOVING] = Origin::Estimated;
    let overrides = if overridden {
        BTreeMap::from([(MOVING, 0)])
    } else {
        BTreeMap::new()
    };
    let mut new_mast = vec![1.0, SENTINEL];
    let mut usable = Vec::new();
    ctx.refine_tier(
        MOVING,
        cands,
        &mut run,
        &mut new_mast,
        &mut usable,
        &overrides,
    );
    Outcome {
        mast: (new_mast[MOVING].to_bits() != SENTINEL.to_bits()).then_some(new_mast[MOVING]),
        pick: run.res.last_pick[MOVING],
        origin_is_refined: run.res.origin[MOVING] == Origin::Refined,
        origin_is_estimated: run.res.origin[MOVING] == Origin::Estimated,
    }
}

#[track_caller]
fn assert_moved(outcome: &Outcome, mast: f64, pick: (usize, usize)) {
    assert_eq!(outcome.mast.map(f64::to_bits), Some(mast.to_bits()));
    assert_eq!(outcome.pick, Some(pick));
    assert!(outcome.origin_is_refined);
}

/// Ownership and violation of every point, levels descending 1.5, 1.25, 0.875, 0.5; only
/// 1.5 and 0.5 lie on `R`.
fn level_table() -> Vec<CandidateVertex> {
    vec![
        // Owned by `M` itself, at its own mast: never eligible.
        point(0.0, 1.0, None, [0, 0, MOVING]),
        // Clean.
        point(0.0, 1.25, None, [0, 0, 0]),
        // Violates only `M`: eligible.
        point(0.0, 0.875, Some(MOVING), [0, 0, 0]),
        // Violates another tier: not eligible.
        point(0.0, 1.0625, Some(0), [0, 0, 0]),
        // Fully named, farther from 1.0 than 0.875.
        point(1.0, 1.5, None, [0, 0, 0]),
        point(1.0, 0.5, None, [0, 0, 0]),
    ]
}

/// Fails when a self-owned or other-violating point is admitted or a self-only
/// violation is rejected (another mast and level count), when the override is ignored (1.5),
/// or when the deeper named level wins over the shallowest (0.5).
#[test]
fn eligible_levels_follow_the_named_override_and_nearest_rules() {
    let cands = level_table();
    assert_moved(&refine_moving(true, false, &cands), 1.5, (0, 4));
    assert_moved(&refine_moving(true, true, &cands), 0.875, (2, 4));
    assert_moved(&refine_moving(false, false, &cands), 0.875, (2, 4));
}

/// Fails when a tier moves although there is no usable point, no level above the
/// positive floor, or only a level beyond the domination limit 4.
#[test]
fn a_tier_without_a_usable_positive_level_does_not_move() {
    let cases = [
        (
            "no usable point",
            vec![
                point(0.0, 1.0, None, [0, 0, MOVING]),
                point(0.0, 1.0625, Some(0), [0, 0, 0]),
            ],
        ),
        (
            "no positive level",
            vec![
                point(0.0, 0.0, None, [0, 0, 0]),
                point(0.0, -1.0, None, [0, 0, 0]),
                point(0.0, MIN_NORMALIZED_MAST, None, [0, 0, 0]),
            ],
        ),
        ("beyond the limit", vec![point(0.0, 8.0, None, [0, 0, 0])]),
    ];
    for (label, cands) in cases {
        let outcome = refine_moving(false, false, &cands);
        assert_eq!(outcome.mast, None, "{label}");
        assert_eq!(outcome.pick, None, "{label}");
        assert!(outcome.origin_is_estimated, "{label}");
    }
}

/// Fails when the tie of two levels 0.25 (binary exact) from the current mast 1.0 goes
/// to the deeper one, whatever order the points come in.
#[test]
fn an_exact_distance_tie_takes_the_shallower_level() {
    let low = || point(0.0, 0.75, None, [0, 0, 0]);
    let high = || point(0.0, 1.25, None, [0, 0, 0]);
    assert_moved(&refine_moving(false, false, &[low(), high()]), 1.25, (0, 2));
    assert_moved(&refine_moving(false, false, &[high(), low()]), 1.25, (0, 2));
}

mod state;
