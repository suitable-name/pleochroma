//! Decision-by-decision tests of the simplex: exact probe points, kept vertices and counts.
//!
//! The 2D simplex used throughout is the start `(0, 0)` with step 1, so the other two vertices
//! are `(1, 0)` and `(0, -1)`. Scored `5` (start), `1` and `9`, its best two are `(1, 0)` and
//! `(0, 0)`, their centroid is `(0.5, 0)` and the reflection of the worst is `(1, 1)`. Every
//! expected point below is worked by hand from that, and all of them are exact in binary.

use super::{PolishResult, Vertex, iterate, run_polish};
use std::cell::Cell;

/// Runs the simplex on scripted scores: call `n` returns `scores[n]`, and a call past the
/// script fails the test. Returns every point scored, in order, and the result.
fn scripted(
    start: &[f64],
    start_step: f64,
    (max_evaluations, min_spread): (usize, f64),
    is_cancelled: &dyn Fn() -> bool,
    scores: &[f32],
) -> (Vec<Vec<f64>>, PolishResult) {
    let mut probes: Vec<Vec<f64>> = Vec::new();
    let result = run_polish(
        start,
        5.0,
        start_step,
        max_evaluations,
        min_spread,
        is_cancelled,
        |point| {
            let score = scores[probes.len()];
            probes.push(point.to_vec());
            score
        },
    );
    (probes, result)
}

/// The 2D run with `scores` after the initial `1` and `9`, capped at the script's length.
fn run_2d(after_initial: &[f32]) -> Vec<Vec<f64>> {
    let scores: Vec<f32> = [1.0, 9.0].iter().chain(after_initial).copied().collect();
    let (probes, result) = scripted(&[0.0, 0.0], 1.0, (scores.len(), 1e-9), &|| false, &scores);
    assert_eq!(result.evaluations, scores.len());
    assert!(!result.cancelled);
    probes
}

fn points(rows: &[[f64; 2]]) -> Vec<Vec<f64>> {
    rows.iter().map(|row| row.to_vec()).collect()
}

/// The initial vertices step `+` on even and `-` on odd axes; fails when the signs do not
/// alternate or an offset is applied to the wrong axis.
#[test]
fn the_initial_simplex_alternates_the_offset_sign_by_axis() {
    let (probes, result) = scripted(
        &[10.0, 20.0, 30.0],
        0.5,
        (3, 1e-9),
        &|| false,
        &[1.0, 2.0, 3.0],
    );
    assert_eq!(
        probes,
        vec![
            vec![10.5, 20.0, 30.0],
            vec![10.0, 19.5, 30.0],
            vec![10.0, 20.0, 30.5],
        ]
    );
    assert_eq!(result.evaluations, 3);
}

/// A zero or truncated budget scores only the vertices it can pay for; fails when the
/// initial simplex ignores the cap or the loop starts another step on a spent budget.
#[test]
fn a_zero_or_truncated_budget_scores_only_what_it_can_pay_for() {
    let expected = points(&[[1.0, 0.0], [0.0, -1.0]]);
    for budget in 0..=2 {
        let (probes, result) = scripted(&[0.0, 0.0], 1.0, (budget, 1e-9), &|| false, &[1.0, 9.0]);
        assert_eq!(probes, expected[..budget], "budget {budget}");
        assert_eq!(result.evaluations, budget);
        assert!(!result.cancelled);
    }
}

/// An expansion that beats the reflection is kept; fails when the centroid includes the
/// worst vertex or the reflected point is kept instead. The next reflection tells which.
#[test]
fn an_improving_expansion_replaces_the_worst_vertex() {
    assert_eq!(
        run_2d(&[0.5, 0.25, 100.0]),
        points(&[[1.0, 0.0], [0.0, -1.0], [1.0, 1.0], [1.5, 2.0], [2.5, 2.0],])
    );
}

/// An expansion that only ties or is worse leaves the reflected point in; fails when
/// `<` becomes `<=` or the expansion is kept regardless.
#[test]
fn a_tied_or_worse_expansion_keeps_the_reflected_point() {
    for expansion in [0.5, 0.75] {
        assert_eq!(
            run_2d(&[0.5, expansion, 100.0]),
            points(&[[1.0, 0.0], [0.0, -1.0], [1.0, 1.0], [1.5, 2.0], [2.0, 1.0],]),
            "expansion scored {expansion}"
        );
    }
}

/// A reflection between the best and the second worst, or one tying the best, is taken
/// with no expansion call; fails when the best boundary is `<=`.
#[test]
fn a_reflection_below_the_second_worst_is_taken_without_expanding() {
    for reflection in [3.0, 1.0] {
        assert_eq!(
            run_2d(&[reflection, 100.0]),
            points(&[[1.0, 0.0], [0.0, -1.0], [1.0, 1.0], [2.0, 1.0]]),
            "reflection scored {reflection}"
        );
    }
}

/// Cancellation is read at the head of each step; fails when a step is started after the
/// predicate turned true, or when a spent budget hides the cancellation.
#[test]
fn cancellation_is_read_before_each_step() {
    let polls = Cell::new(0);
    let second_poll = || {
        polls.set(polls.get() + 1);
        polls.get() == 2
    };
    let (probes, result) = scripted(
        &[0.0, 0.0],
        1.0,
        (100, 1e-9),
        &second_poll,
        &[1.0, 9.0, 3.0],
    );
    assert_eq!(probes, points(&[[1.0, 0.0], [0.0, -1.0], [1.0, 1.0]]));
    assert_eq!(result.evaluations, 3);
    assert!(result.cancelled);
    assert_eq!(polls.get(), 2);

    let (probes, result) = scripted(&[0.0, 0.0], 1.0, (2, 1e-9), &|| true, &[1.0, 9.0]);
    assert_eq!(probes.len(), 2);
    assert!(result.cancelled, "cancellation is read before the budget");
}

/// The spread cutoff is strict and reads the largest single axis; fails when `<` becomes
/// `<=` or the axis ranges are added up. The initial spread is exactly 1 on either axis.
#[test]
fn the_spread_cutoff_is_strict_and_per_axis() {
    let at = |min_spread| {
        let (probes, result) = scripted(
            &[0.0, 0.0],
            1.0,
            (3, min_spread),
            &|| false,
            &[1.0, 9.0, 100.0],
        );
        assert_eq!(result.evaluations, probes.len());
        probes.len()
    };
    assert_eq!(at(1.0), 3, "a spread equal to the cutoff still steps");
    assert_eq!(at(1.0_f64.next_up()), 2);
    assert_eq!(at(1.5), 2, "the ranges of the two axes are not added");
}

/// Vertices as `(point, score)` pairs.
type State = Vec<(Vec<f64>, f32)>;

fn simplex_state() -> State {
    vec![
        (vec![1.0, 0.0], 1.0),
        (vec![0.0, 0.0], 5.0),
        (vec![0.0, -1.0], 9.0),
    ]
}

/// What one step did to the sorted simplex above.
struct Step {
    went_on: bool,
    vertices: State,
    probes: Vec<Vec<f64>>,
    evaluations: usize,
}

/// One [`iterate`] of the simplex above with the two initial evaluations already spent.
fn step(max_evaluations: usize, scores: &[f32]) -> Step {
    let mut vertices: Vec<Vertex> = simplex_state()
        .into_iter()
        .map(|(point, score)| Vertex { point, score })
        .collect();
    let mut probes: Vec<Vec<f64>> = Vec::new();
    let mut evaluations = 2;
    let went_on = iterate(
        &mut vertices,
        &mut |point: &[f64]| {
            let score = scores[probes.len()];
            probes.push(point.to_vec());
            score
        },
        &mut evaluations,
        max_evaluations,
    );
    Step {
        went_on,
        vertices: vertices.into_iter().map(|v| (v.point, v.score)).collect(),
        probes,
        evaluations,
    }
}

/// The simplex above with its worst vertex replaced.
fn with_worst(point: [f64; 2], score: f32) -> State {
    let mut state = simplex_state();
    state[2] = (point.to_vec(), score);
    state
}

/// With the last evaluation spent on a new best reflection there is no expansion call and
/// the reflected point stays; fails when the cap is not checked before expanding.
#[test]
fn a_budget_spent_on_the_reflection_keeps_it_without_expanding() {
    let done = step(3, &[0.5]);
    assert!(done.went_on);
    assert_eq!(done.evaluations, 3);
    assert_eq!(done.probes, points(&[[1.0, 1.0]]));
    assert_eq!(done.vertices, with_worst([1.0, 1.0], 0.5));
}

/// A reflection below the worst (the second worst included) contracts toward itself and
/// is accepted on a tie with the reflection; fails when the outside test is `<` or the
/// boundary to the plain reflection is `<=`.
#[test]
fn an_outside_contraction_may_tie_the_reflection() {
    for (reflection, contracted) in [(7.0, 7.0), (5.0, 4.0)] {
        let done = step(10, &[reflection, contracted]);
        assert!(done.went_on);
        assert_eq!(done.evaluations, 4);
        assert_eq!(done.probes, points(&[[1.0, 1.0], [0.75, 0.5]]));
        assert_eq!(done.vertices, with_worst([0.75, 0.5], contracted));
    }
}

/// A reflection that does not beat the worst (a tie included) contracts toward the worst
/// vertex and is accepted only when it beats it; fails when a tie with the worst counts as
/// outside.
#[test]
fn an_inside_contraction_is_taken_when_it_beats_the_worst() {
    for (reflection, contracted) in [(9.0, 8.5), (12.0, 8.999)] {
        let done = step(10, &[reflection, contracted]);
        assert!(done.went_on);
        assert_eq!(done.evaluations, 4);
        assert_eq!(done.probes, points(&[[1.0, 1.0], [0.25, -0.5]]));
        assert_eq!(done.vertices, with_worst([0.25, -0.5], contracted));
    }
}

/// A failed contraction of either kind shrinks every vertex but the best halfway to it;
/// fails when an inside contraction tying the worst, or one merely beating the reflection, is
/// accepted, or an outside one above the reflection is.
#[test]
fn a_failed_contraction_shrinks_every_vertex_but_the_best() {
    let shrunk: State = vec![
        (vec![1.0, 0.0], 1.0),
        (vec![0.5, 0.0], 2.0),
        (vec![0.5, -0.5], 3.0),
    ];
    let cases = [
        (7.0, 7.5, [0.75, 0.5]),
        (12.0, 9.0, [0.25, -0.5]),
        (12.0, 10.0, [0.25, -0.5]),
    ];
    for (reflection, contracted, probe) in cases {
        let done = step(6, &[reflection, contracted, 2.0, 3.0]);
        assert!(done.went_on);
        assert_eq!(done.evaluations, 6, "exactly enough to shrink");
        assert_eq!(
            done.probes,
            points(&[[1.0, 1.0], probe, [0.5, 0.0], [0.5, -0.5]]),
            "{reflection} {contracted}"
        );
        assert_eq!(done.vertices, shrunk);
    }
}

/// A shrink one evaluation short rewrites nothing; fails when only a prefix of the
/// vertices is shrunk.
#[test]
fn a_shrink_that_cannot_be_paid_leaves_every_vertex() {
    let done = step(5, &[12.0, 10.0]);
    assert!(!done.went_on);
    assert_eq!(done.evaluations, 4);
    assert_eq!(done.probes, points(&[[1.0, 1.0], [0.25, -0.5]]));
    assert_eq!(done.vertices, simplex_state());
}

/// With no evaluation left after the reflection there is no contraction; fails when the
/// contraction ignores the cap.
#[test]
fn a_contraction_that_cannot_be_paid_leaves_every_vertex() {
    let done = step(3, &[12.0]);
    assert!(!done.went_on);
    assert_eq!(done.evaluations, 3);
    assert_eq!(done.probes, points(&[[1.0, 1.0]]));
    assert_eq!(done.vertices, simplex_state());
}

/// A refused shrink ends the run; fails when the loop takes another step (the call would
/// pass the script).
#[test]
fn a_refused_shrink_ends_the_run() {
    let (probes, result) = scripted(
        &[0.0, 0.0],
        1.0,
        (5, 1e-9),
        &|| false,
        &[1.0, 9.0, 12.0, 10.0],
    );
    assert_eq!(probes.len(), 4);
    assert_eq!(result.evaluations, 4);
    assert!(!result.cancelled);
}
