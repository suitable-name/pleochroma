//! The row search of a keep-look run, end to end: its budget, its progress reports and its
//! determinism, and that a run that did not ask for it, or has no look guard, never reports it.
//!
//! The runs score yield only (all three optical weights zero), like `look`: yield is pure
//! geometry, so a run is certain to want to move. The maps and the points the stage builds are
//! tested beside it, in `search/rows/tests.rs`.

use super::{
    anchored::anchored_options,
    fixtures::{imported_rbc, yield_only_weights},
    stand_ins::{imported, on_each},
};
use crate::{
    design::{Design, DesignSolveError},
    optimize::{
        OptimizeConfig, OptimizeOptions, OptimizeResult, RowSearch, SearchHooks, SearchStage,
        free_tier_indices_with, inclusive_max_evaluations_for, optimize_design_with,
    },
};
use pleochroma::{geometry::meet_solver::SolveError, optics::materials::GemMaterial};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, Ordering},
};

fn config(max_evaluations: usize) -> OptimizeConfig {
    OptimizeConfig {
        weights: yield_only_weights(),
        seed: 7,
        starts: 1,
        max_evaluations,
        polish_start_step_deg: Some(0.5),
        ..OptimizeConfig::default()
    }
}

/// The options of a free run over `design` that may turn its anchored tiers.
fn free_options(design: &Design) -> OptimizeOptions {
    OptimizeOptions {
        keep_candidates: 2,
        ..anchored_options(design)
    }
}

/// The options of a keep-look run over `design` that asks for the row search, which
/// keep-look mode alone leaves off.
fn row_options(design: &Design) -> OptimizeOptions {
    OptimizeOptions {
        row_search: Some(RowSearch::DEFAULT),
        ..free_options(design).with_look_mode(true)
    }
}

/// Runs `design` and returns the result with every progress report in order.
fn run_logged(
    design: &Design,
    options: &OptimizeOptions,
    config: &OptimizeConfig,
) -> (OptimizeResult, Vec<(usize, SearchStage)>) {
    let log = RefCell::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        log.borrow_mut().push((evaluations, stage));
    };
    let hooks = SearchHooks {
        cancel: None,
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(design, &GemMaterial::diamond(), config, options, &hooks)
        .expect("the design must solve");
    (result, log.into_inner())
}

/// Runs `design` only until a stage after the row stage reports, and returns the reports so far.
///
/// The baseline scoring reports first, then the row stage when it runs, then the coordinate
/// stage. Whether the rows ran is known at the first report of a stage that comes after them,
/// so the run is stopped there instead of being searched to its end. A run stopped like this
/// ends as a cancelled solve (`SearchHooks::cancel`), unless it had finished already.
fn run_until_past_the_rows(
    design: &Design,
    options: &OptimizeOptions,
    config: &OptimizeConfig,
) -> Vec<(usize, SearchStage)> {
    let log = RefCell::new(Vec::new());
    let stop = AtomicBool::new(false);
    let on_progress = |evaluations: usize, stage: SearchStage| {
        log.borrow_mut().push((evaluations, stage));
        if matches!(
            stage,
            SearchStage::Coordinate | SearchStage::Polish | SearchStage::FinalFull
        ) {
            stop.store(true, Ordering::Relaxed);
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&stop),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let ended = optimize_design_with(design, &GemMaterial::diamond(), config, options, &hooks);
    assert!(
        matches!(
            ended,
            Ok(_) | Err(DesignSolveError::Solve(SolveError::Cancelled))
        ),
        "a run stopped after its row stage ends finished or cancelled: {:?}",
        ended.err()
    );
    log.into_inner()
}

/// How many times `stage` was reported, and the largest count it reported.
fn reports_of(log: &[(usize, SearchStage)], stage: SearchStage) -> (usize, usize) {
    let counts: Vec<usize> = log
        .iter()
        .filter(|&&(_, reported)| reported == stage)
        .map(|&(evaluations, _)| evaluations)
        .collect();
    (counts.len(), counts.into_iter().max().unwrap_or(0))
}

#[test]
fn the_row_stage_spends_at_most_its_share_and_the_run_stays_inside_its_total() {
    on_each(imported(), imported_rbc(), check_row_share);
}

fn check_row_share(design: &Design) {
    let options = row_options(design);
    let config = config(100);
    let (result, log) = run_logged(design, &options, &config);

    assert!(result.outcome.evaluations > 0, "the run searched");
    assert!(result.keep_look);
    let (reports, largest) = reports_of(&log, SearchStage::Rows);
    assert!(reports > 0, "the stage ran: {log:?}");
    assert!(largest <= 15, "15 % of 100 evaluations, got {largest}");
    assert_eq!(
        reports, largest,
        "one report per evaluation, counting from one"
    );

    let free = free_tier_indices_with(design, &options).len();
    // The coordinate stage's own soft cap may pass its budget by one candidate pair.
    let total = inclusive_max_evaluations_for(&config, options.keep_candidates, free) + 2;
    assert!(
        result.outcome.evaluations <= total,
        "{} evaluations against a total of {total}",
        result.outcome.evaluations
    );
    assert!(
        result.outcome.evaluations >= largest,
        "the rows count in the run's evaluations"
    );
}

#[test]
fn two_identical_keep_look_runs_give_equal_results() {
    on_each(imported(), imported_rbc(), check_identical_runs);
}

fn check_identical_runs(design: &Design) {
    let options = row_options(design);
    let config = config(80);
    let (first, first_log) = run_logged(design, &options, &config);
    let (second, second_log) = run_logged(design, &options, &config);

    assert!(first.outcome.evaluations > 0, "the run searched");
    assert!(
        reports_of(&first_log, SearchStage::Rows).0 > 0,
        "the row stage is part of what is compared: {first_log:?}"
    );
    assert_eq!(first_log, second_log);
    assert_eq!(first.outcome.changes, second.outcome.changes);
    assert_eq!(first.outcome.evaluations, second.outcome.evaluations);
    assert_eq!(
        first.outcome.after_score.to_bits(),
        second.outcome.after_score.to_bits()
    );
    assert_eq!(first.mast_changes, second.mast_changes);
    assert_eq!(first.candidates.len(), second.candidates.len());
    for (a, b) in first.candidates.iter().zip(&second.candidates) {
        assert_eq!(a.changes, b.changes);
        assert_eq!(a.mast_changes, b.mast_changes);
        assert_eq!(a.score.to_bits(), b.score.to_bits());
    }
}

#[test]
fn only_a_keep_look_run_that_asks_for_it_reports_the_row_stage() {
    on_each(imported(), imported_rbc(), check_who_reports_rows);
}

fn check_who_reports_rows(design: &Design) {
    // The budget at which the row stage is known to run when it is asked for (the first test of
    // this file), so a stage that ran against the rule would show. The runs are stopped as soon
    // as they are past where it would have reported.
    let config = config(100);
    let free = free_options(design);
    let badged = free.clone().with_look_mode(false);
    let kept = free.clone().with_look_mode(true);
    assert_eq!(
        kept.row_search, None,
        "keep-look mode asks for no row search"
    );
    let rows_without_guard = OptimizeOptions {
        row_search: Some(RowSearch::DEFAULT),
        ..free.clone()
    };
    for (name, options) in [
        ("default options", &free),
        ("look badges", &badged),
        ("keep-look as the mode sets it", &kept),
        ("a row search without a look guard", &rows_without_guard),
    ] {
        let log = run_until_past_the_rows(design, options, &config);
        assert!(
            log.iter().any(|&(evaluations, _)| evaluations > 0),
            "{name}: the run evaluates: {log:?}"
        );
        assert_eq!(
            reports_of(&log, SearchStage::Rows).0,
            0,
            "{name}: no row report"
        );
    }
    // The same stop on a run that asks for the rows does see them, so the check above is not
    // empty.
    let asked = run_until_past_the_rows(design, &row_options(design), &config);
    assert!(
        reports_of(&asked, SearchStage::Rows).0 > 0,
        "a keep-look run that asks for the row search reports it: {asked:?}"
    );
}

#[test]
fn the_evaluation_counter_never_falls_from_the_rows_to_the_polish() {
    on_each(imported(), imported_rbc(), check_counter);
}

fn check_counter(design: &Design) {
    let options = row_options(design);
    let (result, log) = run_logged(design, &options, &config(100));
    assert!(result.outcome.evaluations > 0, "the run searched");

    let stages = [
        SearchStage::Rows,
        SearchStage::Coordinate,
        SearchStage::Polish,
    ];
    let counts: Vec<(usize, SearchStage)> = log
        .iter()
        .copied()
        .filter(|(_, stage)| stages.contains(stage))
        .collect();
    assert!(
        counts.iter().any(|&(_, stage)| stage == SearchStage::Rows),
        "the stage ran: {log:?}"
    );
    for pair in counts.windows(2) {
        assert!(
            pair[0].0 <= pair[1].0,
            "the counter fell from {:?} to {:?}",
            pair[0],
            pair[1]
        );
    }
    let last_row = counts
        .iter()
        .rposition(|&(_, stage)| stage == SearchStage::Rows)
        .expect("a row report");
    let first_other = counts
        .iter()
        .position(|&(_, stage)| stage != SearchStage::Rows);
    if let Some(first_other) = first_other {
        assert!(
            last_row < first_other,
            "the rows run before the other stages"
        );
    }
}
