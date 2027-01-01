//! Tests for [`super::super::polish::run_polish`] over plain synthetic scoring closures: no
//! [`crate::design::Design`] and no `solve`.
//!
//! See the parent module's "Coordinate descent stalls on diagonal ridges" section for why the stage
//! exists.

use super::super::polish::{self, PolishResult};
use pleochroma::cast::f64_to_f32;
use std::cell::RefCell;

/// A [`PolishResult`] with the best point the simplex scored.
///
/// The run does not return its best point (production keeps the states it adopts through its
/// own scoring closure), so the tests read it the same way: a probe on the closure records the
/// lowest score any scored point had, the start's own included.
struct Probed {
    result: PolishResult,
    point: Vec<f64>,
    score: f32,
}

fn run_probed(
    start: &[f64],
    start_score: f32,
    (start_step, max_evaluations, min_spread): (f64, usize, f64),
    is_cancelled: &dyn Fn() -> bool,
    f: impl Fn(&[f64]) -> f32,
) -> Probed {
    let best = RefCell::new((start.to_vec(), start_score));
    let result = polish::run_polish(
        start,
        start_score,
        start_step,
        max_evaluations,
        min_spread,
        is_cancelled,
        |point| {
            let score = f(point);
            let mut best = best.borrow_mut();
            if score < best.1 {
                *best = (point.to_vec(), score);
            }
            score
        },
    );
    let (point, score) = best.into_inner();
    Probed {
        result,
        point,
        score,
    }
}

/// The Nelder-Mead polish stage closes most of the gap on a diagonal ridge that a
/// coordinate search stalls on.
///
/// `f(a, b) = (a - b)^2 + 0.01 * (a + b - c)^2` has its minimum at `a == b == c / 2`. Its
/// Hessian is ill-conditioned (eigenvalues about 4.02 and 0.02), so axis-aligned moves crawl
/// along the valley. `(0.0, 6.0)` stands in for such a stalled point: not optimal, and not on
/// the ridge line either.
#[test]
fn polish_stage_closes_most_of_the_gap_on_a_diagonal_ridge_from_a_stalled_point() {
    let c = 10.0;
    let f =
        |p: &[f64]| f64_to_f32(0.01f64.mul_add((p[0] + p[1] - c).powi(2), (p[0] - p[1]).powi(2)));
    let start = [0.0, 6.0];
    let start_score = f(&start);

    // The stand-in stalled point is nowhere near the ridge's minimum.
    assert!(
        start_score > 10.0,
        "fixture must actually be far from optimal, got {start_score}"
    );

    let result = run_probed(&start, start_score, (0.5, 300, 1e-6), &|| false, f);

    assert!(
        result.score < start_score / 10.0,
        "polish must substantially improve on the stalled point: start={start_score} end={}",
        result.score
    );
    let midpoint = f64::midpoint(result.point[0], result.point[1]);
    assert!(
        (result.point[0] - result.point[1]).abs() < 0.5,
        "polish should settle close to the ridge line a == b, got {:?}",
        result.point
    );
    assert!(
        (midpoint - c / 2.0).abs() < 0.5,
        "polish should approach the ridge's true minimum near a == b == c/2, got {:?}",
        result.point
    );
}

#[test]
fn polish_stage_is_deterministic_for_identical_inputs() {
    let c = 10.0;
    let f =
        |p: &[f64]| f64_to_f32(0.01f64.mul_add((p[0] + p[1] - c).powi(2), (p[0] - p[1]).powi(2)));
    let start = [0.0, 6.0];
    let run = || run_probed(&start, f(&start), (0.5, 100, 1e-6), &|| false, f);
    let a = run();
    let b = run();
    assert_eq!(a.point, b.point);
    assert_eq!(
        a.score.to_bits(),
        b.score.to_bits(),
        "the same inputs give the same score bit for bit"
    );
    assert_eq!(a.result.evaluations, b.result.evaluations);
    assert_eq!(a.result.cancelled, b.result.cancelled);
}

/// `is_cancelled` is polled at the top of the main loop, so a run cancelled from the start
/// evaluates only the initial simplex, one point per dimension.
#[test]
fn polish_stage_stops_when_cancelled() {
    let f = |p: &[f64]| f64_to_f32(p[1].mul_add(p[1], p[0] * p[0]));
    let start = [10.0, 10.0];
    let result = polish::run_polish(&start, f(&start), 1.0, 1000, 1e-9, &|| true, f);
    assert!(result.cancelled);
    assert_eq!(result.evaluations, start.len());
}

/// `max_evaluations` is a hard cap. A landscape that rejects every point but the start forces
/// a contraction and then a shrink, which re-scores every vertex but the best; the cap must
/// hold through those too. The caps tested are below, at and above the dimension (nine, the
/// free tiers of the multi-start fixture).
#[test]
fn polish_stage_never_evaluates_more_often_than_its_cap() {
    let start = [0.0_f64; 9];
    for cap in [0, 1, 5, 9, 10, 11, 12, 13, 19, 20, 25] {
        let calls = std::cell::Cell::new(0usize);
        let f = |p: &[f64]| {
            calls.set(calls.get() + 1);
            if p.iter().all(|&x| x == 0.0) {
                0.0
            } else {
                f32::INFINITY
            }
        };
        let probed = run_probed(&start, 0.0, (0.5, cap, 1e-6), &|| false, f);
        assert!(
            calls.get() <= cap,
            "{} calls against a cap of {cap}",
            calls.get()
        );
        assert_eq!(probed.result.evaluations, calls.get());
        assert_eq!(
            probed.point, start,
            "nothing but the start is ever accepted"
        );
        assert_eq!(probed.score, 0.0);
    }
}

/// A point the scoring closure rejects (here, anything outside a synthetic `|a|,
/// |b| <= 5` box, scored `f32::INFINITY` -- exactly how
/// `candidate::build_free_angle_candidate` treats an out-of-bounds simplex point,
/// never clamping it back in) must never end up as `run_polish`'s own reported
/// result, even when the unconstrained minimum lies outside that box. The best point the
/// probe saw is inside the box, scores finitely, and is better than the start: the run moved
/// toward the box's corner nearest the minimum instead of settling on a rejected point.
#[test]
fn polish_stage_never_returns_a_point_the_evaluator_rejected() {
    let f = |p: &[f64]| {
        if p[0].abs() > 5.0 || p[1].abs() > 5.0 {
            f32::INFINITY
        } else {
            f64_to_f32((p[1] - 10.0).mul_add(p[1] - 10.0, (p[0] - 10.0).powi(2)))
        }
    };
    let start = [0.0, 0.0];
    let probed = run_probed(&start, f(&start), (1.0, 200, 1e-6), &|| false, f);
    assert!(
        probed.score.is_finite() && probed.point.iter().all(|value| value.abs() <= 5.0),
        "polish must never settle on a rejected (infinite-score) point: {:?}",
        probed.point
    );
    assert!(
        probed.score < f(&start),
        "polish must improve on its own starting point where it can"
    );
}
