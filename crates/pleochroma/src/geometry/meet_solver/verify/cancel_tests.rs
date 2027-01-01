//! A stopped verified search returns `Cancelled` and nothing else.
//!
//! The repair used throughout: box with table 0.6 and culet 0.6, printed `H/W` that of
//! the culet at `0.6 * 1.035`. It takes the plain run, four coarse trials and the fine
//! steps 0.93, 0.965 and the accepted 1.035: eight pipeline runs.

use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    search_fixtures::{anchor, assert_close, box_tiers, solve_counted, targets},
    *,
};
use crate::geometry::meet_solver::{SolvePhase, SolveProgress};

const RUNS: usize = 8;

/// Where the cancel flag is raised, counting pipeline runs from 1.
#[derive(Debug, Clone, Copy)]
enum Point {
    /// Inside run `n`, after its constructive phase.
    Solving(usize),
    /// At the last report of run `n`: the run completes, its scoring must not.
    Solved(usize),
}

/// Runs `operation` under a control that raises its cancel flag at `point`. Also returns
/// the runs started and the reports that arrived after the flag was raised.
fn cancelled_at<T>(
    point: Point,
    operation: impl FnOnce(&SolveControl<'_>) -> T,
) -> (T, usize, usize) {
    let flag = AtomicBool::new(false);
    let runs = Cell::new(0_usize);
    let late = Cell::new(0_usize);
    let report = |progress: SolveProgress| {
        if flag.load(Ordering::Relaxed) {
            late.set(late.get() + 1);
        }
        if progress.phase == SolvePhase::LeastSquares {
            runs.set(runs.get() + 1);
        }
        let hit = match point {
            Point::Solving(run) => progress.phase == SolvePhase::LeastSquares && runs.get() == run,
            Point::Solved(run) => {
                progress.phase == SolvePhase::Refine
                    && progress.blocks_done == progress.blocks_total
                    && runs.get() == run
            }
        };
        if hit {
            flag.store(true, Ordering::Relaxed);
        }
    };
    let control = SolveControl::with_progress(&report).cancelling(&flag);
    let result = operation(&control);
    (result, runs.get(), late.get())
}

fn printed() -> ExternalProportions {
    targets(f64::midpoint(0.6, 0.6 * 1.035), None)
}

/// The retry after a cancellation reaches the known winner.
fn assert_retry_wins(tiers: &[MeetTierInput]) {
    let (solved, report, runs) = solve_counted(4, tiers, &printed(), &[2]);
    assert!(report.accepted, "{report:?}");
    assert_close(report.final_score, 0.0);
    assert_eq!((report.pipeline_runs, runs), (RUNS, RUNS));
    assert_eq!(solved[2].mast.to_bits(), (0.6_f64 * 1.035).to_bits());
}

/// Fails when a stop during or right after any trial is swallowed, returns the
/// incumbent, or lets another run start, on either controlled verified entry point.
#[test]
fn both_controlled_entries_stop_at_every_point_of_the_search() {
    let tiers = box_tiers(0.6, 0.6);
    let before = format!("{tiers:?}");
    let points = [
        Point::Solved(1),
        Point::Solving(3),
        Point::Solved(3),
        Point::Solving(7),
        Point::Solved(7),
        Point::Solving(RUNS),
        Point::Solved(RUNS),
    ];
    let mut checked = 0;
    for point in points {
        let (Point::Solving(expected) | Point::Solved(expected)) = point;
        let (plain, runs, late) = cancelled_at(point, |control| {
            solve_meet_points_verified_with(4, &tiers, &printed(), &[2], control).map(|_| ())
        });
        assert_eq!(plain, Err(SolveError::Cancelled), "{point:?}");
        assert_eq!((runs, late), (expected, 0), "{point:?}");
        let (facts, runs, late) = cancelled_at(point, |control| {
            solve_meet_points_verified_with_facts(4, &tiers, &printed(), &[2], control).map(|_| ())
        });
        assert_eq!(facts, Err(SolveError::Cancelled), "{point:?}");
        assert_eq!((runs, late), (expected, 0), "{point:?}");
        assert_eq!(format!("{tiers:?}"), before);
        assert_retry_wins(&tiers);
        checked += 1;
    }
    assert_eq!(checked, 7);
}

/// Fails when the winning trial is committed although the stop arrived before its
/// scoring.
#[test]
fn a_stop_before_scoring_leaves_the_winning_trial_uncommitted() {
    let tiers = box_tiers(0.6, 0.6);
    let ctx = SolveContext::new(4, &tiers);
    let printed = printed();
    let ((), runs, _) = cancelled_at(Point::Solved(RUNS), |control| {
        let mut search =
            VerifiedSearch::start(&ctx, &printed, &[2], control).expect("the flag is raised later");
        assert_eq!(search.run(control), Err(SolveError::Cancelled));
        assert_eq!(search.anchor_moves, 0);
        assert_eq!(search.anchor_values, BTreeMap::from([(2, 0.6)]));
    });
    assert_eq!(runs, RUNS);
}

/// Fails when a stop that arrives after the last scoring still publishes a report.
#[test]
fn a_stop_at_publication_returns_no_report() {
    let tiers = box_tiers(0.6, 0.6);
    let ctx = SolveContext::new(4, &tiers);
    let printed = printed();
    let control = SolveControl::default();
    let mut search = VerifiedSearch::start(&ctx, &printed, &[2], &control)
        .expect("an unused control never cancels");
    search
        .run(&control)
        .expect("an unused control never cancels");
    assert_eq!(search.runs, RUNS);
    let stop = AtomicBool::new(true);
    assert_eq!(
        search
            .publish(&SolveControl::with_cancel(&stop))
            .map(|_| ()),
        Err(SolveError::Cancelled)
    );

    // Through the public entry: stop on the very last poll of a complete solve.
    let polls = Cell::new(0_usize);
    let limit = Cell::new(usize::MAX);
    let stop_at = || {
        polls.set(polls.get() + 1);
        polls.get() >= limit.get()
    };
    let control = SolveControl::with_stop(&stop_at);
    solve_meet_points_verified_with_facts(4, &tiers, &printed, &[2], &control)
        .expect("never stopped");
    limit.set(polls.replace(0));
    assert_eq!(
        solve_meet_points_verified_with_facts(4, &tiers, &printed, &[2], &control).map(|_| ()),
        Err(SolveError::Cancelled)
    );
    assert_eq!(polls.get(), limit.get());
}

/// Fails when a solid that cannot be measured, with nothing stopping the search,
/// ends it early or turns into an error. Without a culet the box is open.
#[test]
fn an_unmeasurable_solid_without_a_stop_is_searched_to_the_end() {
    let mut tiers = box_tiers(0.6, 0.6);
    tiers.truncate(1);
    tiers.push(anchor(0.0, vec![], 0.6));
    let (_, report, runs) = solve_counted(4, &tiers, &targets(0.6, None), &[1]);
    assert_eq!(
        report.scores.final_score.proportions.coverage.status,
        ObservationStatus::Unavailable(ObservationReason::NoGeometry)
    );
    assert!(!report.accepted);
    assert_eq!(report.final_score.to_bits(), f64::INFINITY.to_bits());
    assert_eq!(report.anchor_moves_applied, 0);
    // The plain run, four coarse trials and one round of four fine steps.
    assert_eq!((report.pipeline_runs, runs), (9, 9));
}
