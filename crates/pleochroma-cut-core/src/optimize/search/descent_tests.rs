//! The pieces of a keep-look run that descends twice: which end point is the run's, how the
//! counts of the two descents add up, and that the second descent's progress counts go on
//! from the first's.

use super::*;
use std::cell::RefCell;

/// A summary with the figures the merge reads; `gain` stands for the polish improvement.
fn summary(end_score: f32, gain: f32, starts_run: usize, best_start: usize) -> SearchRunSummary {
    SearchRunSummary {
        evaluations: 100,
        cancelled: false,
        polish_evaluations: 10,
        polish_improvement: gain,
        starts_run,
        best_start,
        end_score,
    }
}

#[test]
fn the_end_point_with_the_lower_fast_score_is_the_runs() {
    let first = summary(40.0, 0.25, 1, 0);
    let second = summary(39.5, 0.5, 1, 0);
    let (merged, second_wins) = merged_descents(&first, &second);
    assert!(second_wins, "39.5 is below 40.0");
    assert_eq!(merged.evaluations, 200, "the evaluations of both descents");
    assert_eq!(merged.polish_evaluations, 20);
    assert_eq!(merged.starts_run, 2, "each descent is a start");
    assert_eq!(
        merged.best_start, 1,
        "the second descent comes after the first"
    );
    assert_eq!(merged.end_score.to_bits(), 39.5_f32.to_bits());
    assert_eq!(
        merged.polish_improvement.to_bits(),
        0.5_f32.to_bits(),
        "the polish gain of the descent that won"
    );
    assert!(!merged.cancelled, "neither descent was cancelled");
}

#[test]
fn equal_scores_keep_the_first_descent() {
    let first = summary(40.0, 0.25, 3, 2);
    let second = summary(40.0, 0.5, 2, 1);
    let (merged, second_wins) = merged_descents(&first, &second);
    assert!(!second_wins, "a tie stays with the descent from the rows");
    assert_eq!(merged.starts_run, 5);
    assert_eq!(merged.best_start, 2, "the first descent's own best start");
    assert_eq!(merged.end_score.to_bits(), 40.0_f32.to_bits());
    assert_eq!(merged.polish_improvement.to_bits(), 0.25_f32.to_bits());
}

#[test]
fn the_starts_of_the_second_descent_are_counted_after_the_firsts() {
    let first = summary(40.0, 0.25, 3, 2);
    let second = summary(38.0, 0.5, 2, 1);
    let (merged, second_wins) = merged_descents(&first, &second);
    assert!(second_wins, "38.0 is below 40.0");
    assert_eq!(merged.starts_run, 5);
    assert_eq!(
        merged.best_start, 4,
        "three starts of the first descent, then the second's start 1"
    );
}

#[test]
fn a_cancelled_second_descent_marks_the_run_cancelled() {
    let first = summary(40.0, 0.25, 1, 0);
    let mut second = summary(41.0, 0.0, 1, 0);
    second.cancelled = true;
    let (merged, second_wins) = merged_descents(&first, &second);
    assert!(!second_wins, "the cut-short descent ended above the first");
    assert!(merged.cancelled, "the run was cut short");
    assert_eq!(merged.best_start, 0);
}

#[test]
fn shifted_progress_adds_the_offset_and_no_offset_hands_the_hooks_on() {
    let log = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        log.borrow_mut().push((evaluations, stage));
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let answer = with_shifted_progress(&hooks, 40, |shifted| {
        shifted.report(2, SearchStage::Coordinate);
        7
    });
    with_shifted_progress(&hooks, 0, |same| same.report(5, SearchStage::Polish));
    assert_eq!(answer, 7, "the run's own answer comes back");
    assert_eq!(
        *log.borrow(),
        vec![(42, SearchStage::Coordinate), (5, SearchStage::Polish)]
    );
}

#[test]
fn hooks_without_a_progress_callback_stay_without_one_when_shifted() {
    let hooks = SearchHooks::default();
    let had_callback = with_shifted_progress(&hooks, 9, |shifted| shifted.on_progress.is_some());
    assert!(!had_callback, "a shift adds no callback of its own");
}
