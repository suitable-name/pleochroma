//! What a run would search: the kept search space, the ranges table that lists it and the time
//! estimate for it.

use super::{
    Hinges, rows,
    state::{MeasuredRate, RangeTable, SearchSpace, range_signature},
    with_panel,
};
use super::super::{auto_solve, state::EditorState};
use crate::{EditorModel, MainWindow, OptimizeModel};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, OptimizeConfig, OptimizeOptions};
use pleochroma_editor::{
    optimize_view::{
        CUSTOM_PRESET_INDEX, DEFAULT_BUDGET, DEFAULT_CANDIDATES, DEFAULT_STARTS, EstimateRequest,
        LIVELY_PRESET_INDEX, MeasuredRate as RunRate, RangeRow, RunDraft, estimate_pattern_text,
        estimate_run_seconds, estimate_text, estimated_movable_tiers, fill_anchor_hinges,
        measured_hinges, optimize_availability, parse_budget, parse_starts, range_rows,
        range_summary,
    },
    retarget::plan::tier_display_names,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    collections::BTreeSet,
    rc::Rc,
    sync::{PoisonError, atomic::Ordering},
};

/// Whether the tab's aim scores a pattern term: the "Lively" tile, or "Custom" with a Lively
/// weight above zero.
fn pattern_term_active(ui: &MainWindow) -> bool {
    match usize::try_from(ui.global::<OptimizeModel>().get_preset_index()).unwrap_or(0) {
        LIVELY_PRESET_INDEX => true,
        CUSTOM_PRESET_INDEX => ui.global::<EditorModel>().get_optimize_weight_lively() > 0.0,
        _ => false,
    }
}

/// Pushes the one-line summary above the ranges table, and rebuilds the table's rows when
/// the table is open and either `force` is set or the tiers it lists changed.
///
/// The rows are a fresh model each time (never edited in place), so the fields rebuild with
/// the typed texts instead of keeping a stale binding. A change in the listed tiers drops
/// what was typed: the ranges described other tiers.
pub(super) fn sync_ranges(ui: &MainWindow, design: &Design, space: &SearchSpace, force: bool) {
    let model = ui.global::<OptimizeModel>();
    let tiers = space.rows.as_slice();
    model.set_range_summary(range_summary(tiers).into());
    if !model.get_ranges_open() {
        return;
    }
    let signature = range_signature(design, tiers);
    let typed = with_panel(|panel| {
        let same = panel
            .ranges
            .as_ref()
            .is_some_and(|table| table.signature == signature);
        if !same {
            // The typed bounds are keyed by tier identity: those of a tier that is still
            // there at the angle they were typed for carry over, the rest are dropped.
            let kept = panel.ranges.as_ref().map_or_default(RangeTable::entries);
            panel.ranges = Some(RangeTable::new(signature, design, tiers, kept));
        }
        (force || !same).then(|| {
            panel
                .ranges
                .as_ref()
                .map_or_default(RangeTable::listed_inputs)
        })
    });
    if let Some(typed) = typed {
        let names = tier_display_names(design);
        let shown: Vec<_> = tiers
            .iter()
            .map(|tier| {
                rows::range_row(
                    tier,
                    typed.iter().find(|input| input.tier == tier.tier),
                    names
                        .get(tier.tier)
                        .map_or(tier.name.as_str(), String::as_str),
                )
            })
            .collect();
        model.set_range_rows(ModelRc::new(VecModel::from(shown)));
    }
}

/// The rows of the ranges table for `design` under `options`; none when the search options
/// name a tier the design does not have.
pub(super) fn listed_range_rows(design: &Design, options: &OptimizeOptions) -> Vec<RangeRow> {
    range_rows(design, options).unwrap_or_default()
}

#[cfg(test)]
thread_local! {
    /// How many search spaces this test thread has built.
    pub(super) static SPACE_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the tab's ticks let a search move in the open design: the kept answer when it serves,
/// else the options and rows built once and kept.
pub(super) fn search_space(state: &EditorState, vary: bool, hinges: Hinges<'_>) -> Rc<SearchSpace> {
    let design = state.current_design_id();
    let solve_at_hand = !matches!(hinges, Hinges::Unknown);
    let kept = with_panel(|panel| {
        panel
            .space
            .as_ref()
            .filter(|space| space.serves(&design, vary, solve_at_hand))
            .cloned()
    });
    if let Some(space) = kept {
        return space;
    }
    #[cfg(test)]
    SPACE_BUILDS.with(|builds| builds.set(builds.get() + 1));
    let options = panel_options(&state.design, vary, hinges);
    let rows = listed_range_rows(&state.design, &options);
    let space = Rc::new(SearchSpace::new(
        design,
        vary,
        !vary || solve_at_hand,
        options,
        rows,
    ));
    with_panel(|panel| panel.space = Some(Rc::clone(&space)));
    space
}

/// Whether a search in `space`, limited to `scope`, has an angle to change, and the hint.
/// The ranges table keeps listing every tier; the estimate counts this scope.
pub(super) fn scoped_availability(
    design: &Design,
    budget: usize,
    space: &SearchSpace,
    scope: Option<&BTreeSet<usize>>,
) -> (bool, String) {
    let mut options = space.options.clone();
    options.only_tiers = scope.cloned();
    optimize_availability(design, budget, &options)
}

/// How many of the movable rows are in `scope` (`None`: every tier).
pub(super) fn movable_in(rows: &[RangeRow], scope: Option<&BTreeSet<usize>>) -> usize {
    rows.iter()
        .filter(|row| row.movable() && scope.is_none_or(|selected| selected.contains(&row.tier)))
        .count()
}

/// Why a run cannot start, as far as that is known without a solve.
pub(in crate::gui::editor) fn refusal_before_solve(
    design: &Design,
    draft: &RunDraft,
) -> Option<String> {
    let scope = draft.options.only_tiers.as_ref();
    (estimated_movable_tiers(design, draft.options.vary_anchored, scope) == 0)
        .then(|| optimize_availability(design, draft.config.max_evaluations, &draft.options).1)
}

/// The measured speed that carries over to a run on a design of `tier_count` tiers with
/// (`pattern`) or without the pattern term, which adds a stack to every evaluation.
pub(super) fn usable_rate(
    measured: Option<MeasuredRate>,
    tier_count: usize,
    pattern: bool,
) -> Option<MeasuredRate> {
    measured.filter(|rate| rate.tier_count == tier_count && rate.pattern_term == pattern)
}

/// The search options of the tab's ticks alone: no selection, and the anchored tiers' hinges
/// measured from `solved` when "Vary anchored tiers" is on and a solve is at hand.
/// Explicit pins wait for their hinges. Target tiers need no hinge. With the switch off the
/// hinges are not looked at.
pub(super) fn panel_options(design: &Design, vary: bool, hinges: Hinges<'_>) -> OptimizeOptions {
    let mut options = OptimizeOptions {
        vary_anchored: vary,
        ..OptimizeOptions::default()
    };
    if vary {
        // Without a selection nothing is missing, so filling the hinges cannot fail; a solve
        // that cannot give hinges leaves the options without them.
        match hinges {
            Hinges::Unknown => {}
            Hinges::Solve(solved) => {
                #[cfg(feature = "ui-harness")]
                crate::harness_support::note_stone_measured();
                if let Ok(points) = measured_hinges(design, solved) {
                    let _ = fill_anchor_hinges(&mut options, design, &points, None);
                }
            }
            Hinges::Measured(points) => {
                let _ = fill_anchor_hinges(&mut options, design, points, None);
            }
        }
    }
    options
}

/// Reads the solve kept for the current design generation, when one is cached (a Slint callback
/// has no solve result at hand).
pub(super) fn with_cached_masts<R>(
    state: &EditorState,
    read: impl FnOnce(&[SolvedTier]) -> R,
) -> Option<R> {
    let cache = auto_solve::solid_last_solved()?;
    let held = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let answer = held
        .as_ref()
        .filter(|kept| {
            kept.generation == state.generation.load(Ordering::Relaxed)
                && kept.masts.len() == state.design.tiers.len()
        })
        .map(|kept| read(&kept.masts));
    drop(held);
    answer
}

/// A copy of the solve kept for the current design generation.
pub(super) fn cached_solve(state: &EditorState) -> Option<Vec<SolvedTier>> {
    with_cached_masts(state, <[SolvedTier]>::to_vec)
}

/// The line under the budget box: the time of the run the button starts, so it counts the tiers
/// of `scope` only.
pub(super) fn set_estimate(
    ui: &MainWindow,
    design: &Design,
    space: &SearchSpace,
    scope: Option<&BTreeSet<usize>>,
) {
    let model = ui.global::<OptimizeModel>();
    let editor = ui.global::<EditorModel>();
    let movable = movable_in(&space.rows, scope);
    if movable == 0 {
        model.set_estimate_text(SharedString::new());
        return;
    }
    let defaults = OptimizeConfig::default();
    let config = OptimizeConfig {
        max_evaluations: parse_budget(&editor.get_optimize_budget_text()).unwrap_or(DEFAULT_BUDGET),
        polish_start_step_deg: if editor.get_optimize_polish_enabled() {
            defaults.polish_start_step_deg
        } else {
            None
        },
        ..defaults
    };
    let candidates = usize::try_from(model.get_candidates()).unwrap_or(DEFAULT_CANDIDATES);
    let starts = parse_starts(&model.get_starts_text()).unwrap_or(DEFAULT_STARTS);
    let config = OptimizeConfig { starts, ..config };
    // A rate measured under the other kind of aim (with or without the pattern term) does not
    // carry over: the term adds a stack to every evaluation.
    let pattern = pattern_term_active(ui);
    let measured = usable_rate(
        with_panel(|panel| panel.measured),
        design.tiers.len(),
        pattern,
    );
    let request = EstimateRequest {
        tier_count: design.tiers.len(),
        free_tiers: movable,
        config: &config,
        candidates,
        available_threads: std::thread::available_parallelism()
            .map_or(1, std::num::NonZeroUsize::get),
        measured: measured.map(|rate| RunRate {
            ms_per_evaluation: rate.ms_per_evaluation,
            lanes: rate.lanes,
        }),
        pattern_term: pattern,
    };
    let seconds = estimate_run_seconds(&request);
    let text = if pattern {
        estimate_pattern_text(seconds, measured.is_some())
    } else {
        estimate_text(seconds, measured.is_some())
    };
    model.set_estimate_text(text.into());
}
