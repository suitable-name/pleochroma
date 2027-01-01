//! What the Optimize tab does with a finished run: showing it ([`show_run`]), picking a
//! candidate ([`select_candidate`]), forgetting it ([`clear_results`]) and applying the picked
//! candidate ([`apply_pending`]).
//!
//! Beside the tab's glue in `mod.rs` so each file stays within the size limit.

use super::{
    pattern_job, push_result_state, rows,
    state::{MeasuredRate, StoredRun, candidate_for_outcome, with_panel},
};
use crate::{
    CompareModel, EditorModel, MainWindow, OptimizeCandidateRow, OptimizeChangeRow, OptimizeModel,
    OptimizeResultRow, OptimizeToneSwatches,
    gui::{
        editor::{
            state::EditorState,
            view::{
                RowMarks, clear_explore_paths_offer, optimize_change_rows, optimize_result_rows,
                pattern_result_rows, refresh_row_marks, result_row, show_explore_paths_offer,
                show_pattern_rows_note,
            },
        },
        tutorial_events::raise,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, OptimizeCandidate, OptimizeOutcome, OptimizeResult};
use pleochroma_editor::{
    EditorSession, ResultBasis,
    guide::solving_events::OPTIMIZE_CANDIDATE_PICKED,
    optimize_view::{
        apply_candidate, attach_look_badges, baseline_line, candidate_lines,
        measured_ms_per_evaluation, tone_lighting_label, tone_result_rows, tone_text,
    },
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::{Arc, Mutex, PoisonError};

/// A finished run, as [`show_run`] needs it.
pub(in crate::gui::editor) struct FinishedRun {
    /// What the search found.
    pub result: OptimizeResult,
    /// The design the run started from.
    pub design: Arc<Design>,
    /// The designs this run describes.
    pub basis: ResultBasis,
    /// The design was edited while the run was going: its candidates can no longer apply.
    pub stale: bool,
    /// Wall time of the run, for the next time estimate.
    pub elapsed_secs: f32,
    /// How many lanes the run used.
    pub lanes: usize,
    /// Whether every try carried the pattern term.
    pub pattern_term: bool,
    /// The custom materials the search rated with.
    pub custom_materials: Arc<Vec<GemMaterial>>,
}

/// Shows a finished run: the starting stone's row, the candidate rows, the best candidate
/// picked (its figures and changed tiers in the shared result tables, Apply and Compare
/// ready), and the next time estimate learned from it. Returns the picked outcome, if any
/// candidate was found.
///
/// `pending` receives the picked outcome, also of a run that is outdated: an Undo can make it
/// current again, and Apply must then find it. The proposed angles in the tier table show for a
/// current run only. The caller writes what this means for the screen with
/// [`super::push_result_state`].
pub(in crate::gui::editor) fn show_run(
    ui: &MainWindow,
    pending: &Arc<Mutex<Option<(OptimizeOutcome, ResultBasis)>>>,
    run: FinishedRun,
) -> Option<OptimizeOutcome> {
    let FinishedRun {
        result,
        design,
        basis,
        stale,
        elapsed_secs,
        lanes,
        pattern_term,
        custom_materials,
    } = run;
    let model = ui.global::<OptimizeModel>();
    let mut lines = candidate_lines(&result, &design);
    attach_look_badges(&mut lines, &result, &design);
    model.set_baseline_row(rows::candidate_row(&baseline_line(&result)));
    model.set_candidate_rows(ModelRc::new(VecModel::from(
        lines.iter().map(rows::candidate_row).collect::<Vec<_>>(),
    )));
    model.set_has_results(true);
    let selected = (!result.candidates.is_empty()).then_some(0);
    model.set_selected_candidate(selected.map_or(-1, |_| 0));
    if let Some(ms_per_evaluation) = measured_ms_per_evaluation(
        f64::from(elapsed_secs),
        result.outcome.evaluations,
        result.candidates.len(),
    ) {
        with_panel(|panel| {
            panel.measured = Some(MeasuredRate {
                tier_count: design.tiers.len(),
                ms_per_evaluation,
                lanes,
                pattern_term,
            });
        });
    }
    // The pattern figures of the starting stone and of the first candidate are measured off this
    // thread; the rows below wait for them (and the offer waits for no one).
    pattern_job::begin(ui, &result, &design, &custom_materials, selected, stale);
    let stored = StoredRun {
        result,
        design,
        basis,
        selected,
    };
    let outcome = stored.selected_outcome();
    let (result_rows, changes, pattern_shown) = outcome.as_ref().map_or_else(
        || (Vec::new(), ChangeTable::default(), false),
        |picked| {
            let (rows, pattern_shown) = picked_result_rows(picked, &stored.result, stored.selected);
            (
                rows,
                ChangeTable::from(optimize_change_rows(picked, &stored.design)),
                pattern_shown,
            )
        },
    );
    push_result_tables(ui, result_rows, changes);
    pattern_job::show_note(ui, pattern_shown, selected);
    if stale {
        clear_explore_paths_offer(ui);
    } else {
        show_explore_paths_offer(ui, &stored.result);
    }
    model.set_tone_swatches(tone_swatches(&stored.result, stored.selected));
    *pending.lock().unwrap_or_else(PoisonError::into_inner) = outcome
        .clone()
        .map(|picked| (picked, stored.basis.clone()));
    with_panel(|panel| panel.run = Some(stored));
    // The marks the table shows now with the proposal of this run laid over them, so the column
    // of a new result shows also while the editor state is held.
    refresh_row_marks(
        ui,
        &RowMarks::live(ui).with_proposal(outcome.as_ref().filter(|_| !stale)),
    );
    outcome
}

/// The candidate at position `selected` of `result`, if one is picked.
fn picked_candidate(
    result: &OptimizeResult,
    selected: Option<usize>,
) -> Option<&OptimizeCandidate> {
    selected.and_then(|position| result.candidates.get(position))
}

/// The result table of the picked candidate: the objective rows, the tone rows when the run
/// measured the color, then the pattern rows once the measurement has landed.
///
/// The flag says whether the table ends in the pattern rows, which is when the line under them
/// shows.
fn picked_result_rows(
    picked: &OptimizeOutcome,
    result: &OptimizeResult,
    selected: Option<usize>,
) -> (Vec<OptimizeResultRow>, bool) {
    let mut rows = optimize_result_rows(picked);
    if let Some(candidate) = picked_candidate(result, selected) {
        rows.extend(
            tone_result_rows(result, candidate)
                .into_iter()
                .map(result_row),
        );
    }
    let pattern_rows = pattern_result_rows(pattern_job::figures_for(selected).as_ref());
    let pattern_shown = !pattern_rows.is_empty();
    rows.extend(pattern_rows);
    (rows, pattern_shown)
}

/// Redraws a current pick's result table and note after a pattern observation lands.
pub(super) fn refresh_pattern_rows(ui: &MainWindow) {
    if ui.global::<OptimizeModel>().get_results_stale() {
        return;
    }
    let shown = with_panel(|panel| {
        let run = panel.run.as_ref()?;
        let picked = run.selected_outcome()?;
        let table = picked_result_rows(&picked, &run.result, run.selected);
        Some((table, run.selected))
    });
    let Some(((rows, pattern_shown), selected)) = shown else {
        return;
    };
    ui.global::<EditorModel>()
        .set_optimize_result_rows(ModelRc::new(VecModel::from(rows)));
    pattern_job::show_note(ui, pattern_shown, selected);
}

/// The before and after tone swatches of the picked candidate, as the screen shows the light.
/// `has` is false without a measured color on either side or without a pick.
pub(super) fn tone_swatches(
    result: &OptimizeResult,
    selected: Option<usize>,
) -> OptimizeToneSwatches {
    let (Some(before), Some(after)) = (
        result.tone_before,
        picked_candidate(result, selected).and_then(|candidate| candidate.tone),
    ) else {
        return OptimizeToneSwatches::default();
    };
    OptimizeToneSwatches {
        has: true,
        before: rows::srgb_color(before.srgb),
        after: rows::srgb_color(after.srgb),
        before_text: tone_text(Some(&before)).into(),
        after_text: tone_text(Some(&after)).into(),
        lighting: tone_lighting_label().into(),
    }
}

/// The list of tiers the picked candidate changes, or the sentence that stands in its place.
/// The default is nothing picked: no row and nothing to explain.
#[derive(Default)]
pub(super) struct ChangeTable {
    /// One row per changed tier.
    pub(super) rows: Vec<OptimizeChangeRow>,
    /// Why there is no list; empty when there is one or nothing is picked.
    pub(super) note: String,
}

impl From<Result<Vec<OptimizeChangeRow>, String>> for ChangeTable {
    fn from(listed: Result<Vec<OptimizeChangeRow>, String>) -> Self {
        match listed {
            Ok(rows) => Self {
                rows,
                note: String::new(),
            },
            Err(note) => Self {
                rows: Vec::new(),
                note,
            },
        }
    }
}

/// Writes the picked candidate's figures and changed tiers into the shared result tables.
fn push_result_tables(
    ui: &MainWindow,
    result_rows: Vec<OptimizeResultRow>,
    changes: ChangeTable,
) {
    let editor = ui.global::<EditorModel>();
    editor.set_optimize_result_rows(ModelRc::new(VecModel::from(result_rows)));
    editor.set_optimize_change_rows(ModelRc::new(VecModel::from(changes.rows)));
    ui.global::<OptimizeModel>()
        .set_change_note(changes.note.into());
}

/// The one verdict applied to a pick: a run that no longer describes
/// the design (`current` is false) shows no outcome, no tables and no ghost, and the list says
/// it is stale. Returns `(results_stale, outcome, tables)`.
pub(super) fn gate_pick<O, T: Default>(
    current: bool,
    outcome: Option<O>,
    tables: Option<T>,
) -> (bool, Option<O>, T) {
    (
        !current,
        outcome.filter(|_| current),
        tables.filter(|_| current).unwrap_or_default(),
    )
}

/// A click on the candidate list: `index` is a candidate, `-1` the starting stone (nothing
/// picked). Makes the pick the pending Optimize outcome, so Preview, Compare and Apply act
/// on it, and refreshes the tables beside the list.
pub(super) fn select_candidate(ui: &MainWindow, state: &EditorState, index: i32) {
    let wanted = usize::try_from(index).ok();
    let picked = with_panel(|panel| {
        let run = panel.run.as_mut()?;
        run.selected = wanted.filter(|&candidate| candidate < run.result.candidates.len());
        let outcome = run.selected_outcome();
        let tables = outcome.as_ref().map(|picked| {
            let (rows, pattern_shown) = picked_result_rows(picked, &run.result, run.selected);
            (
                rows,
                ChangeTable::from(optimize_change_rows(picked, &run.design)),
                pattern_shown,
            )
        });
        let swatches = tone_swatches(&run.result, run.selected);
        let current = run.is_current(&state.current_design_id());
        Some((
            run.selected,
            run.basis.clone(),
            outcome,
            tables,
            swatches,
            current,
        ))
    });
    let Some((selected, basis, outcome, tables, swatches, current)) = picked else {
        return;
    };
    ui.global::<OptimizeModel>().set_tone_swatches(swatches);
    // The one verdict on the run (`StoredRun::is_current`): the pending outcome, the ghost angles
    // and the tables below follow it.
    let (_, outcome, (result_rows, changes, pattern_shown)) = gate_pick(current, outcome, tables);
    ui.global::<OptimizeModel>().set_selected_candidate(
        selected.map_or(-1, |candidate| i32::try_from(candidate).unwrap_or(-1)),
    );
    push_result_tables(ui, result_rows, changes);
    let current_pick = selected.filter(|_| current);
    pattern_job::show_note(ui, pattern_shown, current_pick);
    if let Some(candidate) = current_pick {
        pattern_job::request_candidate(ui, candidate);
    }
    *state
        .pending_optimize
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = outcome.map(|picked| (picked, basis));
    push_result_state(ui, state);
    // The guard of the statement that wrote the pending outcome is gone, so `of` can lock it.
    refresh_row_marks(ui, &RowMarks::of(state));
    if selected.is_some() {
        raise(ui, OPTIMIZE_CANDIDATE_PICKED);
    }
}

/// The picked candidate's place in the list, counted from one, and the length of the list.
/// `None` without a run or without a pick.
#[must_use]
pub(in crate::gui::editor) fn picked_place() -> Option<(usize, usize)> {
    with_panel(|panel| {
        let run = panel.run.as_ref()?;
        Some((run.selected? + 1, run.result.candidates.len()))
    })
}

/// Forgets the last run and empties the list: a new run is starting, the design was
/// replaced, or the candidate was applied.
pub(in crate::gui::editor) fn clear_results(ui: &MainWindow) {
    with_panel(|panel| panel.run = None);
    clear_results_ui(ui);
}

/// The list's properties back to "no run yet".
pub(super) fn clear_results_ui(ui: &MainWindow) {
    invalidate_inline_comparison(ui);
    let model = ui.global::<OptimizeModel>();
    model.set_has_results(false);
    model.set_selected_candidate(-1);
    model.set_baseline_row(OptimizeCandidateRow::default());
    model.set_candidate_rows(ModelRc::new(VecModel::from(
        Vec::<OptimizeCandidateRow>::new(),
    )));
    model.set_progress(0.0);
    model.set_tone_swatches(OptimizeToneSwatches::default());
    model.set_change_note("".into());
    // The offer, the note under the pattern rows and the measurement go with the result.
    clear_explore_paths_offer(ui);
    show_pattern_rows_note(ui, false);
    pattern_job::reset();
}

/// The candidate is gone or out of date: closes its comparison in the main window and ends its
/// preview on the stone. The Preview handler retries a held editor borrow, so Apply and
/// replacement can call this during a refresh.
pub(super) fn invalidate_inline_comparison(ui: &MainWindow) {
    let compare = ui.global::<CompareModel>();
    if compare.get_optimizer_inline_open() {
        compare.invoke_close();
    }
    // The callback, not `stone_preview::end`: it waits out a held editor state.
    if ui.global::<OptimizeModel>().get_previewing() {
        ui.global::<EditorModel>()
            .invoke_optimize_preview_toggled(false);
    }
}

/// Applies the picked candidate to `session` as one undo step.
///
/// A candidate of the last run is applied with its masts and with the tiers that follow a
/// relation moved along ([`apply_candidate`]); a portable outcome carries the same
/// certified depths and source identity. Uncertified outcomes are refused.
///
/// # Errors
///
/// A plain-English message; nothing changes on `Err`.
pub(in crate::gui::editor) fn apply_pending(
    session: &mut EditorSession,
    outcome: &OptimizeOutcome,
) -> Result<usize, String> {
    match candidate_for_outcome(outcome) {
        Some(candidate) => apply_candidate(session, &candidate),
        None => session
            .apply_optimize_outcome(outcome)
            .map_err(|error| error.to_string()),
    }
}
