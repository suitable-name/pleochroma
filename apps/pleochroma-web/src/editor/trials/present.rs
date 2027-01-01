//! What the Trials view shows, pushed into `TrialsModel`: the rows with their figures and the
//! selected trial's figure groups. The view itself is built by `pleochroma_editor::trials`
//! (`TrialsView`); this module only converts it to the Slint types and sets what changed.

use crate::{AppWindow, TrialCellItem, TrialFigureGroup, TrialFigureRow, TrialRow, TrialsModel};
use pleochroma_editor::trials::{
    COLUMNS, FigureGroup, LEGEND_TEXT, PICKED_HINT, PICKED_SHOWN_HINT, PREVIEW_OTHER_VIEW_TEXT,
    PREVIEW_SHOWN_TEXT, PREVIEW_SOLVING_TEXT, RowView, SORTS, TrialsView,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// One row of the table (or the Baseline's) as `TrialsModel` takes it.
fn to_slint(row: &RowView) -> TrialRow {
    let cells: Vec<TrialCellItem> = row
        .cells
        .iter()
        .map(|cell| TrialCellItem {
            text: cell.text.as_str().into(),
            change_text: cell.change_text.as_str().into(),
            tone: cell.tone,
            best: cell.best,
            tooltip: cell.tooltip.as_str().into(),
        })
        .collect();
    TrialRow {
        number: row.number,
        label: row.label.as_str().into(),
        note: row.note.as_str().into(),
        origin: row.origin.as_str().into(),
        starred: row.starred,
        has_metrics: row.has_metrics,
        cells: ModelRc::new(VecModel::from(cells)),
    }
}

/// One captioned group of the figures block as `TrialsModel` takes it.
fn group_to_slint(group: &FigureGroup) -> TrialFigureGroup {
    let rows: Vec<TrialFigureRow> = group
        .rows
        .iter()
        .map(|row| TrialFigureRow {
            label: row.label.as_str().into(),
            value: row.value.as_str().into(),
            change: row.change.as_str().into(),
            tone: row.tone,
            tooltip: row.tooltip.as_str().into(),
        })
        .collect();
    TrialFigureGroup {
        title: group.title.as_str().into(),
        rows: ModelRc::new(VecModel::from(rows)),
    }
}

/// A string list as a Slint model.
fn strings(items: impl IntoIterator<Item = &'static str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The parts of `TrialsModel` that never change: the column names and the sort entries.
pub(super) fn push_static(ui: &AppWindow) {
    let model = ui.global::<TrialsModel>();
    model.set_columns(strings(COLUMNS.iter().map(|figure| figure.short_label())));
    model.set_sort_options(strings(SORTS.iter().map(|&(name, _)| name)));
    model.set_legend_text(LEGEND_TEXT.into());
    push_preview(ui, PreviewStatus::Off);
}

/// What the stone shows of the selected trial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PreviewStatus {
    /// No preview stands.
    Off,
    /// The trial's design is being solved for the stone.
    Solving,
    /// The view on screen draws the trial.
    Shown,
    /// The view on screen draws the open design.
    OtherView,
}

/// Puts the card text and the row hint of `status` into `selected-preview` and
/// `selected-hint`.
pub(super) fn push_preview(ui: &AppWindow, status: PreviewStatus) {
    let (card, hint) = match status {
        PreviewStatus::Shown => (PREVIEW_SHOWN_TEXT, PICKED_SHOWN_HINT),
        PreviewStatus::Solving => (PREVIEW_SOLVING_TEXT, PICKED_HINT),
        PreviewStatus::OtherView => (PREVIEW_OTHER_VIEW_TEXT, PICKED_HINT),
        PreviewStatus::Off => ("", PICKED_HINT),
    };
    let model = ui.global::<TrialsModel>();
    if model.get_selected_preview() != card {
        model.set_selected_preview(card.into());
    }
    if model.get_selected_hint() != hint {
        model.set_selected_hint(hint.into());
    }
}

/// What the note field shows.
///
/// A text the field has already is not written, so the caret stays.
pub(super) fn push_note(ui: &AppWindow, text: &str, problem: &str) {
    let model = ui.global::<TrialsModel>();
    if model.get_note_text() != text {
        model.set_note_text(text.into());
    }
    if model.get_note_problem() != problem {
        model.set_note_problem(problem.into());
    }
}

/// Puts `view` into `TrialsModel`, setting only what differs from `last` (replacing the rows
/// would send the list back to the top).
pub(super) fn push(ui: &AppWindow, view: &TrialsView, last: Option<&TrialsView>) {
    let model = ui.global::<TrialsModel>();
    if last.is_none_or(|last| last.rows != view.rows) {
        let rows: Vec<TrialRow> = view.rows.iter().map(to_slint).collect();
        model.set_rows(ModelRc::new(VecModel::from(rows)));
    }
    if last.is_none_or(|last| last.baseline != view.baseline) {
        model.set_baseline_row(to_slint(&view.baseline));
    }
    if last.is_none_or(|last| last.selected != view.selected) {
        model.set_selected(view.selected);
    }
    if last.is_none_or(|last| last.selected_label != view.selected_label) {
        model.set_selected_label(view.selected_label.as_str().into());
    }
    if last.is_none_or(|last| last.empty_text != view.empty_text) {
        model.set_empty_text(view.empty_text.as_str().into());
    }
    if last.is_none_or(|last| last.design_open != view.design_open) {
        model.set_design_open(view.design_open);
    }
    if last.is_none_or(|last| last.rescore.rescore_needed != view.rescore.rescore_needed) {
        model.set_rescore_needed(view.rescore.rescore_needed);
    }
    if last.is_none_or(|last| last.rescore.rescoring != view.rescore.rescoring) {
        model.set_rescoring(view.rescore.rescoring);
    }
    if last.is_none_or(|last| last.figures != view.figures) {
        model.set_selected_figures(ModelRc::new(VecModel::from(
            view.figures.iter().map(group_to_slint).collect::<Vec<_>>(),
        )));
    }
    if last.is_none_or(|last| last.against != view.against) {
        model.set_figures_against(view.against.into());
    }
    if last.is_none_or(|last| last.pattern.pattern_missing != view.pattern.pattern_missing) {
        model.set_pattern_missing(view.pattern.pattern_missing);
    }
    if last.is_none_or(|last| last.pattern.pattern_measuring != view.pattern.pattern_measuring) {
        model.set_pattern_measuring(view.pattern.pattern_measuring);
    }
}
