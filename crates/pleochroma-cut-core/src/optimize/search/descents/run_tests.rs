//! [`run_from_rows`] on scripted row outcomes: when the second descent runs, where each descent
//! starts, which end point is the run's and how progress adds up.
//!
//! A row design that changed an authoring field (the girdle width) has every proposal of its
//! descent refused, so that descent's count is known by hand: with one step size, four axial
//! stretches and a pair for each of the five free tiers. The axial log witnesses the design each
//! descent starts from.

use super::{
    super::{
        rows::RowsStageOutcome,
        sweep::seam::take_axial,
        test_support::{Rig, anchored_options},
    },
    *,
};
use crate::optimize::tests::fixtures::{brilliant, yield_only_weights};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};

/// The evaluations the rows are scripted to have spent.
const ROWS: usize = 7;
/// One sweep over five free tiers: four axial stretches and five pairs.
const SWEEP: usize = 14;
/// What a second descent needs: eight evaluations per free tier.
const NEEDED: usize = 40;

fn rig() -> Rig {
    let design = brilliant();
    let options = anchored_options(&design);
    let config = OptimizeConfig {
        weights: yield_only_weights(),
        initial_step_deg: 1.0,
        min_step_deg: 1.0,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    let rig = Rig::new(design, config, options);
    assert_eq!(rig.baseline.free, [1, 2, 3, 5, 6], "premise");
    rig
}

/// The start with another girdle width (refused by every projection) and a turned
/// pavilion main (so the witness tells the two starts apart).
fn row_design(rig: &Rig) -> Design {
    let mut design = rig.design.clone();
    design.girdle_diameter_mm = Some(7.0);
    design.tiers[5].angle_deg = -41.5;
    design
}

fn angles(design: &Design) -> Vec<f64> {
    design.tiers.iter().map(|tier| tier.angle_deg).collect()
}

/// A row outcome that spent [`ROWS`] evaluations, with the start offered to its pool.
fn rows_ending(rig: &Rig, score: f32, cancelled: bool) -> RowsStageOutcome {
    let design = row_design(rig);
    let mut pool = CandidatePool::new(rig.options.pool_capacity(), 0.125);
    pool.offer_design(&design, &rig.baseline.free, 2000.0);
    RowsStageOutcome {
        design,
        score,
        evaluations: ROWS,
        cancelled,
        pool,
    }
}

struct Run {
    end: RunEnd,
    reports: Vec<(usize, SearchStage)>,
    /// The starting angles of every axial try, in order.
    starts: Vec<Vec<f64>>,
}

fn run(rig: &Rig, config: &OptimizeConfig, rows: RowsStageOutcome, stop_at_report: bool) -> Run {
    let cancel = AtomicBool::new(false);
    let reports = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        reports.borrow_mut().push((evaluations, stage));
        if stop_at_report {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let ctx = rig.ctx(Some(&cancel));
    let stages = Stages {
        options: &rig.options,
        ctx: &ctx,
        baseline: &rig.baseline,
    };
    drop(take_axial());
    let end = run_from_rows(&stages, config, &hooks, &rig.design, rows);
    Run {
        end,
        reports: reports.into_inner(),
        starts: take_axial().into_iter().map(|(_, from, _)| from).collect(),
    }
}

fn budget(rig: &Rig, max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        max_evaluations,
        ..rig.config
    }
}

/// Every report climbs by what one decision can spend, from the rows' count to the summary's.
fn assert_one_ledger(run: &Run) {
    let counts: Vec<usize> = run.reports.iter().map(|&(count, _)| count).collect();
    assert_eq!(counts.first(), Some(&(ROWS + 4)), "{counts:?}");
    assert!(
        counts.windows(2).all(|p| p[1] >= p[0] && p[1] - p[0] <= 4),
        "{counts:?}"
    );
    assert_eq!(counts.last(), Some(&run.end.summary.evaluations));
}

/// One evaluation short of eight per free tier gives no second descent; exactly that
/// many gives one, from the original design. Fails on another threshold, or when the second
/// descent restarts at the row design.
#[test]
fn the_second_descent_needs_eight_evaluations_per_tier_and_starts_at_the_original() {
    let rig = rig();
    let unbeatable = -1.0;

    let below = run(
        &rig,
        &budget(&rig, ROWS + SWEEP + NEEDED - 1),
        rows_ending(&rig, unbeatable, false),
        false,
    );
    assert!(below.end.other_end.is_none());
    assert_eq!(below.end.summary.evaluations, ROWS + SWEEP);
    assert_eq!(below.end.summary.starts_run, 1);
    assert_eq!(below.starts, vec![angles(&row_design(&rig)); 4]);
    assert_one_ledger(&below);

    let at = run(
        &rig,
        &budget(&rig, ROWS + SWEEP + NEEDED),
        rows_ending(&rig, unbeatable, false),
        false,
    );
    assert!(at.end.other_end.is_some());
    assert_eq!(at.end.summary.starts_run, 2);
    assert_eq!(at.starts[0], angles(&row_design(&rig)));
    assert_eq!(at.starts[4], angles(&rig.design), "the original design");
    let first: Vec<usize> = at.reports.iter().take(7).map(|&(count, _)| count).collect();
    assert_eq!(
        first,
        [11, 13, 15, 17, 19, 21, 25],
        "the second goes on from 21"
    );
    assert_one_ledger(&at);
    // The first descent's end point scores lowest, so it stays the run's.
    assert_eq!(at.end.current, row_design(&rig));
    assert_eq!(at.end.summary.best_start, 0);
    assert_eq!(at.end.summary.end_score.to_bits(), unbeatable.to_bits());
}

/// When the second descent ends lower it is the run's, the first end point is handed
/// back and the second's states carry start 1. Fails when the first starts are not counted.
#[test]
fn a_winning_second_descent_is_the_runs_and_is_numbered_after_the_first() {
    let mut rig = rig();
    // Scripted: any real stone scores far below both.
    rig.baseline.before_score_fast = 1000.0;

    let run = run(
        &rig,
        &budget(&rig, ROWS + SWEEP + NEEDED),
        rows_ending(&rig, 999.0, false),
        false,
    );

    assert_eq!(run.end.summary.starts_run, 2);
    assert_eq!(run.end.summary.best_start, 1);
    assert!(run.end.summary.end_score < 999.0);
    assert_eq!(run.end.other_end, Some(row_design(&rig)));
    assert_ne!(run.end.current, row_design(&rig));
    assert_one_ledger(&run);
    let (_, rivals, _) = run.end.with_rivals(&rig.baseline.free);
    let starts: Vec<usize> = rivals.iter().map(|rival| rival.start).collect();
    assert!(starts.contains(&1), "{starts:?}");
    for rival in &rivals {
        let from_rows = rival.design == row_design(&rig);
        assert_eq!(rival.start, usize::from(!from_rows), "{starts:?}");
    }
}

/// The polish evaluations of both descents add up once each, and the counter runs on
/// through them. Fails when one descent's polish is dropped or counted twice.
#[test]
fn both_polishes_are_counted_once() {
    let rig = rig();
    let config = OptimizeConfig {
        polish_start_step_deg: Some(2.0),
        polish_max_evaluations: Some(4),
        ..budget(&rig, ROWS + SWEEP + 100)
    };

    let run = run(&rig, &config, rows_ending(&rig, -1.0, false), false);

    let polish_reports = run
        .reports
        .iter()
        .filter(|&&(_, stage)| stage == SearchStage::Polish)
        .count();
    assert_eq!(run.end.summary.starts_run, 2);
    assert_eq!(run.end.summary.polish_evaluations, polish_reports);
    assert_eq!(polish_reports, 8, "four for each descent");
    assert_one_ledger(&run);
}

/// A row stage that spent evaluations without moving the stone, and one that was
/// skipped, descend once. Fails when an unmoved row stage descends twice.
#[test]
fn an_unmoved_or_skipped_row_stage_descends_once() {
    let rig = rig();
    let config = budget(&rig, 200);
    let score = rig.baseline.before_score_fast;

    let unmoved = run(&rig, &config, rows_ending(&rig, score, false), false);
    assert!(unmoved.end.other_end.is_none());
    assert_eq!(unmoved.end.summary.starts_run, 1);
    assert_eq!(unmoved.end.summary.evaluations, ROWS + SWEEP);

    let pool = CandidatePool::new(rig.options.pool_capacity(), 0.125);
    let skipped = run(
        &rig,
        &config,
        RowsStageOutcome::skipped(&rig.design, score, pool),
        false,
    );
    assert!(skipped.end.other_end.is_none());
    assert_eq!(skipped.end.summary.starts_run, 1);
    assert_eq!(skipped.starts[0], angles(&rig.design));
    assert_eq!(skipped.reports.first().map(|&(count, _)| count), Some(4));
}

/// A cancelled row stage ends the run with its own design and count, and a cancel in the
/// first descent leaves out the second. Fails when a cancelled run descends on.
#[test]
fn a_cancel_ends_the_run_where_it_stands() {
    let rig = rig();
    let config = budget(&rig, 200);

    let in_rows = run(&rig, &config, rows_ending(&rig, -1.0, true), false);
    assert!(in_rows.end.summary.cancelled);
    assert_eq!(in_rows.end.summary.evaluations, ROWS);
    assert_eq!(in_rows.end.current, row_design(&rig));
    assert!(in_rows.end.other_end.is_none());
    assert_eq!(in_rows.reports, []);
    assert_eq!(in_rows.starts.len(), 0);

    let in_descent = run(&rig, &config, rows_ending(&rig, -1.0, false), true);
    assert!(in_descent.end.summary.cancelled);
    assert_eq!(in_descent.end.summary.evaluations, ROWS + 4);
    assert!(in_descent.end.other_end.is_none());
    assert_eq!(in_descent.starts.len(), 4);
}
