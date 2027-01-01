//! The per-tier stages of [`optimize_design_with`], run once or, for a keep-look run whose row
//! stage moved the stone, twice ([`run_from_rows`]).
//!
//! Every state the descents saw carries the number of the start it was seen on, counted the
//! way [`OptimizeResult::best_start`] counts them: the starts of a second descent come after
//! those of the first.

use super::{
    Baseline, OptimizeConfig, OptimizeOptions, SearchContext, SearchHooks, SearchRunSummary,
    SearchStage, effective_starts, multi, result::Rival, rows::RowsStageOutcome, run_single_start,
};
use crate::{design::Design, optimize::pool::CandidatePool};

#[cfg(doc)]
use super::{OptimizeResult, optimize_design_with};

/// What stays the same for every descent of one run.
#[derive(Clone, Copy)]
pub(super) struct Stages<'a> {
    pub(super) options: &'a OptimizeOptions,
    pub(super) ctx: &'a SearchContext<'a>,
    pub(super) baseline: &'a Baseline,
}

/// Where the per-tier stages of a run ended ([`run_from_rows`]).
pub(super) struct RunEnd {
    /// The end point of the run: of two descents, the one with the lower `Fast` score.
    current: Design,
    pool: CandidatePool,
    summary: SearchRunSummary,
    /// The end point of the other descent, when the run descended twice.
    other_end: Option<Design>,
}

impl RunEnd {
    /// The end point, the alternatives to it (best `Fast` score first, each with the start it
    /// was seen on) and the summary.
    ///
    /// The alternatives are the pool's other states over the free tiers `free`. A run that
    /// descended twice reads its other end point first among them.
    pub(super) fn with_rivals(self, free: &[usize]) -> (Design, Vec<Rival>, SearchRunSummary) {
        let Self {
            current,
            pool,
            summary,
            other_end,
        } = self;
        let entries = match &other_end {
            Some(other) => pool.rivals_led_by(&current, other, free),
            None => pool.rivals_for_design(&current, free),
        };
        let rivals = entries
            .into_iter()
            .filter_map(|entry| {
                let (start, screen_score) = (entry.start, entry.score);
                entry.design.map(|design| Rival {
                    design,
                    start,
                    screen_score,
                })
            })
            .collect();
        (current, rivals, summary)
    }
}

/// Evaluations per free tier a second descent must still find in the budget.
///
/// The figure every start of a multi-start run must be able to afford (`effective_starts`),
/// fewer than four sweeps.
const SECOND_DESCENT_PER_TIER: usize = 8;

/// Runs `run` with hooks whose progress counts are raised by `offset`.
///
/// A caller's counter then keeps climbing from one stage of the run to the next. With no
/// offset `hooks` are handed on as they are.
fn with_shifted_progress<T>(
    hooks: &SearchHooks<'_>,
    offset: usize,
    run: impl FnOnce(&SearchHooks<'_>) -> T,
) -> T {
    if offset == 0 {
        return run(hooks);
    }
    let shifted_progress = |evaluations: usize, stage: SearchStage| {
        hooks.report(evaluations + offset, stage);
    };
    let shifted = SearchHooks {
        cancel: hooks.cancel,
        on_progress: hooks
            .on_progress
            .map(|_| &shifted_progress as &dyn Fn(usize, SearchStage)),
        on_start: hooks.on_start,
    };
    run(&shifted)
}

/// One descent of the per-tier stages from `start`, whose `Fast` score is `start_score`.
///
/// The single descent, or the multi-start search when [`effective_starts`] of `config` is
/// above one. A multi-start run builds its own pools, so `pool` is offered into the merged
/// one afterwards. The starts of this descent are numbered from `start_offset` (the starts
/// of the descent before it), so every state of the returned pool carries the number of the
/// start it was seen on; the states of `pool` keep theirs.
pub(super) fn descend(
    stages: &Stages<'_>,
    config: &OptimizeConfig,
    hooks: &SearchHooks<'_>,
    start: &Design,
    start_score: f32,
    pool: CandidatePool,
    start_offset: usize,
) -> (Design, CandidatePool, SearchRunSummary) {
    let Stages {
        options,
        ctx,
        baseline,
    } = *stages;
    let starts = effective_starts(config, baseline.free.len());
    if starts <= 1 {
        return run_single_start(
            start,
            config,
            ctx,
            baseline,
            pool.offering_on_start(start_offset),
            hooks,
            start_score,
        );
    }
    let (current, merged, summary) = multi::run_multi_start(
        &multi::MultiRun {
            design: start,
            config,
            options,
            ctx,
            baseline,
            starts,
            start_score,
        },
        hooks,
    );
    let mut merged = merged.shifted_starts(start_offset);
    for entry in pool.into_entries() {
        merged.offer_entry(entry);
    }
    (current, merged, summary)
}

/// The summary of a run that descended twice, and whether the second end point is the run's.
///
/// `first` already holds every evaluation up to the second descent, `second` is the second
/// descent alone. The end point with the lower `Fast` score wins, the first one on equal
/// scores. The starts
/// of both descents count, the second's after the first's, so
/// [`OptimizeResult::best_start`] still names the descent the end point came from.
fn merged_descents(
    first: &SearchRunSummary,
    second: &SearchRunSummary,
) -> (SearchRunSummary, bool) {
    let second_wins = second.end_score.total_cmp(&first.end_score).is_lt();
    let winner = if second_wins { second } else { first };
    let summary = SearchRunSummary {
        evaluations: first.evaluations + second.evaluations,
        cancelled: second.cancelled,
        polish_evaluations: first.polish_evaluations + second.polish_evaluations,
        polish_improvement: winner.polish_improvement,
        starts_run: first.starts_run + second.starts_run,
        best_start: if second_wins {
            first.starts_run + second.best_start
        } else {
            first.best_start
        },
        end_score: winner.end_score,
    };
    (summary, second_wins)
}

/// The per-tier stages of [`optimize_design_with`], run from where the row stage ended.
///
/// A cancelled row stage ends the run there. Otherwise the descent starts from the row
/// stage's design and `Fast` score with the budget the rows left
/// ([`OptimizeConfig::max_evaluations`] minus the row evaluations), and its progress counts
/// continue from the row evaluations, so a caller's counter keeps climbing from the first
/// stage to the last. The summary's evaluations include the rows.
///
/// # The second descent
///
/// A row stage that moved the stone sends the descent into the basin it found, which is not
/// always the better one: on the Portuguese design the run
/// with the row stage ended 0.57 points below the run without it, on the stand-in of the
/// day before 1.23 points above. A keep-look run converges on a fraction of its budget (a
/// quarter on both), so when the rows moved the stone, the run was not cancelled and at
/// least [`SECOND_DESCENT_PER_TIER`] evaluations per free tier are left of
/// [`OptimizeConfig::max_evaluations`], the per-tier stages run a second time from the
/// starting design itself with what is left. Both descents feed one candidate pool. The end
/// point with the lower `Fast` score is the run's ([`merged_descents`]), and the other one
/// is handed back so the `Full` gate reads it first among the alternatives.
///
/// A run whose row stage spent nothing (every free run, and every keep-look run that did not
/// ask for the row search) takes `config` and `hooks` as they are and never descends twice.
pub(super) fn run_from_rows(
    stages: &Stages<'_>,
    config: &OptimizeConfig,
    hooks: &SearchHooks<'_>,
    design: &Design,
    rows: RowsStageOutcome,
) -> RunEnd {
    let RowsStageOutcome {
        design: row_design,
        score: row_score,
        evaluations: offset,
        cancelled: rows_cancelled,
        pool: row_pool,
    } = rows;
    if rows_cancelled {
        let summary = SearchRunSummary {
            evaluations: offset,
            cancelled: true,
            polish_evaluations: 0,
            polish_improvement: 0.0,
            starts_run: 1,
            best_start: 0,
            end_score: row_score,
        };
        return RunEnd {
            current: row_design,
            pool: row_pool,
            summary,
            other_end: None,
        };
    }
    let before_fast = stages.baseline.before_score_fast;
    let after_rows = OptimizeConfig {
        max_evaluations: config.max_evaluations.saturating_sub(offset),
        ..*config
    };
    let (first_end, pool, mut first) = with_shifted_progress(hooks, offset, |run_hooks| {
        descend(
            stages,
            &after_rows,
            run_hooks,
            &row_design,
            row_score,
            row_pool,
            0,
        )
    });
    first.evaluations += offset;

    // The row stage hands on the starting design and its score when no point improved on it.
    let rows_moved = row_score < before_fast;
    let left = config.max_evaluations.saturating_sub(first.evaluations);
    let needed = SECOND_DESCENT_PER_TIER * stages.baseline.free.len().max(1);
    if !rows_moved || first.cancelled || left < needed {
        return RunEnd {
            current: first_end,
            pool,
            summary: first,
            other_end: None,
        };
    }
    let second_config = OptimizeConfig {
        max_evaluations: left,
        ..*config
    };
    let (second_end, pool, second) = with_shifted_progress(hooks, first.evaluations, |run_hooks| {
        descend(
            stages,
            &second_config,
            run_hooks,
            design,
            before_fast,
            pool,
            first.starts_run,
        )
    });
    let (summary, second_wins) = merged_descents(&first, &second);
    let (current, other) = if second_wins {
        (second_end, first_end)
    } else {
        (first_end, second_end)
    };
    RunEnd {
        current,
        pool,
        summary,
        other_end: Some(other),
    }
}

#[cfg(test)]
mod descent_tests;
#[cfg(test)]
mod run_tests;
