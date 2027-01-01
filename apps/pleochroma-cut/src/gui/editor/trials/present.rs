//! The push of the shared Trials view (`pleochroma_editor::trials::TrialsView`) into
//! `TrialsModel`. What the view shows, row by row, is decided in the editor crate.

use crate::{
    MainWindow, TrialCellItem, TrialFigureGroup, TrialFigureRow, TrialRow, TrialsModel,
    gui::{
        editor::stone_preview::PreviewStatus,
        model_sync::{RowSync, push_rows, sync_rows},
    },
};
use pleochroma_editor::trials::{
    COLUMNS, FigureGroup, LEGEND_TEXT, PICKED_HINT, PICKED_SHOWN_HINT, PREVIEW_OTHER_VIEW_TEXT,
    PREVIEW_SHOWN_TEXT, PREVIEW_SOLVING_TEXT, RowView, SORTS, TrialsView,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

/// The row of `row` over the model of its cells.
fn to_slint(row: &RowView, cells: ModelRc<TrialCellItem>) -> TrialRow {
    TrialRow {
        number: row.number,
        label: row.label.as_str().into(),
        note: row.note.as_str().into(),
        origin: row.origin.as_str().into(),
        starred: row.starred,
        has_metrics: row.has_metrics,
        cells,
    }
}

fn cell_items(row: &RowView) -> Vec<TrialCellItem> {
    row.cells
        .iter()
        .map(|cell| TrialCellItem {
            text: cell.text.as_str().into(),
            change_text: cell.change_text.as_str().into(),
            tone: cell.tone,
            best: cell.best,
            tooltip: cell.tooltip.as_str().into(),
        })
        .collect()
}

/// The rows for `views`: a trial that is listed already keeps the model of its cells.
fn trial_rows(shown: &ModelRc<TrialRow>, views: &[RowView]) -> Vec<TrialRow> {
    views
        .iter()
        .map(|view| {
            let items = cell_items(view);
            let kept = shown.iter().find(|row| row.number == view.number);
            let cells = match kept {
                Some(row) => {
                    let mut replaced = None;
                    push_rows(&row.cells, items, |new| replaced = Some(new));
                    replaced.unwrap_or(row.cells)
                }
                None => ModelRc::new(VecModel::from(items)),
            };
            to_slint(view, cells)
        })
        .collect()
}

/// Brings the listed trials to `views`, keeping each row by the trial's number; `set` is
/// reached only for a list that cannot be changed in place.
fn sync_trials(
    shown: &ModelRc<TrialRow>,
    views: &[RowView],
    set: impl FnOnce(ModelRc<TrialRow>),
) -> RowSync {
    let rows = trial_rows(shown, views);
    sync_rows(shown, rows, |row| row.number, set)
}

/// The Baseline's line for `view`, keeping the model of the cells of `shown`.
fn baseline_row(shown: TrialRow, view: &RowView) -> Option<TrialRow> {
    let listed = ModelRc::new(VecModel::from(vec![shown]));
    trial_rows(&listed, std::slice::from_ref(view)).pop()
}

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

fn strings(items: impl IntoIterator<Item = &'static str>) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(
        items
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    ))
}

/// The parts of `TrialsModel` that never change: the column names and the sort entries.
pub(super) fn push_static(ui: &MainWindow) {
    let model = ui.global::<TrialsModel>();
    model.set_columns(strings(COLUMNS.iter().map(|figure| figure.short_label())));
    model.set_sort_options(strings(SORTS.iter().map(|&(name, _)| name)));
    model.set_legend_text(LEGEND_TEXT.into());
    push_preview(ui, PreviewStatus::Off);
}

/// The card text and the row hint of the picked trial for what the stone shows of it.
pub(super) const fn preview_texts(status: PreviewStatus) -> (&'static str, &'static str) {
    match status {
        PreviewStatus::Shown => (PREVIEW_SHOWN_TEXT, PICKED_SHOWN_HINT),
        PreviewStatus::Solving => (PREVIEW_SOLVING_TEXT, PICKED_HINT),
        PreviewStatus::OtherView => (PREVIEW_OTHER_VIEW_TEXT, PICKED_HINT),
        PreviewStatus::Off => ("", PICKED_HINT),
    }
}

/// Puts the two texts of `status` into `TrialsModel.selected_preview` and `selected_hint`.
pub(super) fn push_preview(ui: &MainWindow, status: PreviewStatus) {
    let (card, hint) = preview_texts(status);
    let model = ui.global::<TrialsModel>();
    model.set_selected_preview(card.into());
    model.set_selected_hint(hint.into());
}

/// Puts `view` into `TrialsModel`, setting only what differs from `last` (replacing the rows
/// would send the list back to the top).
pub(super) fn push(ui: &MainWindow, view: &TrialsView, last: Option<&TrialsView>) {
    let model = ui.global::<TrialsModel>();
    if last.is_none_or(|last| last.rows != view.rows) {
        sync_trials(&model.get_rows(), &view.rows, |new| model.set_rows(new));
    }
    if last.is_none_or(|last| last.baseline != view.baseline)
        && let Some(row) = baseline_row(model.get_baseline_row(), &view.baseline)
    {
        model.set_baseline_row(row);
    }
    if last.is_none_or(|last| last.selected != view.selected) {
        model.set_selected(view.selected);
    }
    if last.is_none_or(|last| last.selected_label != view.selected_label) {
        model.set_selected_label(view.selected_label.as_str().into());
    }
    if last.is_none_or(|last| last.selected_note != view.selected_note) {
        model.set_selected_note(view.selected_note.as_str().into());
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

#[cfg(test)]
mod tests {
    use super::{
        PreviewStatus, RowSync, preview_texts, push, push_preview, push_static, sync_trials,
        trial_rows,
    };
    use crate::{MainWindow, TrialRow, TrialsModel};
    use pleochroma_editor::trials::{
        CellView, LEGEND_TEXT, RowView, TrialsView, VS_BASELINE, VS_START,
    };
    use slint::{ComponentHandle, Model, ModelRc, VecModel};
    use std::rc::Rc;

    const UNSHOWN_HINT: &str = "Selected. Click it again to clear the selection.";
    const SHOWN_HINT: &str =
        "Selected. The stone shows this trial. Click it again to put the design back.";

    /// The row of trial `number` with five cells reading `text`.
    fn view(number: i32, text: &str) -> RowView {
        RowView {
            number,
            label: format!("Trial {number}"),
            cells: (0..5)
                .map(|_| CellView {
                    text: text.to_owned(),
                    change_text: String::new(),
                    tone: 0,
                    best: false,
                    tooltip: String::new(),
                })
                .collect(),
            ..RowView::default()
        }
    }

    /// The first cell's text of each listed row.
    fn texts(model: &VecModel<TrialRow>) -> Vec<String> {
        model
            .iter()
            .map(|row| {
                row.cells
                    .row_data(0)
                    .map_or_default(|cell| cell.text.to_string())
            })
            .collect()
    }

    #[test]
    fn one_changed_trial_writes_one_row() {
        let mut views = vec![view(1, "a"), view(2, "a"), view(3, "a")];
        let model = Rc::new(VecModel::<TrialRow>::default());
        let shown = ModelRc::from(Rc::clone(&model));
        let sync = |views: &[RowView]| {
            sync_trials(&shown, views, |_| unreachable!("the model is changed in place"))
        };
        sync(&views);
        let cells_of = |number: i32| {
            model
                .iter()
                .find(|row| row.number == number)
                .map(|row| row.cells)
        };
        let kept = [cells_of(1), cells_of(2), cells_of(3)];
        let counts = |written: usize, inserted: usize, removed: usize| RowSync {
            written,
            inserted,
            removed,
            refilled: false,
        };

        views[1] = view(2, "b");
        assert_eq!(sync(&views), counts(0, 0, 0));
        assert_eq!(cells_of(2), kept[1]);
        assert_eq!(texts(&model), ["a", "b", "a"]);

        views[1].starred = true;
        assert_eq!(sync(&views), counts(1, 0, 0));

        views = vec![views[2].clone(), views[0].clone(), views[1].clone()];
        let moved = sync(&views);
        assert_eq!((moved.written, moved.refilled), (0, false));
        assert_eq!(moved.inserted, moved.removed);
        assert_eq!([cells_of(1), cells_of(2), cells_of(3)], kept);

        views.push(view(4, "a"));
        assert_eq!(sync(&views), counts(0, 1, 0));

        views.retain(|row| row.number != 1);
        assert_eq!(sync(&views), counts(0, 0, 1));
        assert_eq!(sync(&views), counts(0, 0, 0));

        views[0].cells.truncate(4);
        assert_eq!(sync(&views), counts(0, 0, 0));
        assert_eq!(cells_of(3), kept[2]);
        assert_eq!(cells_of(3).map(|cells| cells.row_count()), Some(4));
    }

    #[test]
    fn the_baselines_line_keeps_its_cells() {
        let first = trial_rows(&ModelRc::default(), &[view(0, "a")]);
        let cells = first[0].cells.clone();
        let listed = ModelRc::new(VecModel::from(first));
        let second = trial_rows(&listed, &[view(0, "b")]);
        assert_eq!(second[0].cells, cells);
        assert_eq!(
            cells.row_data(0).map(|cell| cell.text.to_string()),
            Some("b".to_owned())
        );
    }

    #[test]
    fn the_card_names_what_the_stone_shows() {
        assert_eq!(
            preview_texts(PreviewStatus::Shown),
            ("shown on the stone", SHOWN_HINT)
        );
        assert_eq!(
            preview_texts(PreviewStatus::Solving),
            ("being solved", UNSHOWN_HINT)
        );
        assert_eq!(
            preview_texts(PreviewStatus::OtherView),
            ("shown in the Solid view and the Diagram", UNSHOWN_HINT)
        );
        assert_eq!(preview_texts(PreviewStatus::Off), ("", UNSHOWN_HINT));
    }

    #[test]
    fn the_push_sets_the_heading_only_when_it_changed() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<TrialsModel>();
            push_static(&ui);
            assert_eq!(model.get_legend_text().as_str(), LEGEND_TEXT);

            let of = |against| TrialsView {
                against,
                ..TrialsView::default()
            };
            let (start, baseline) = (of(VS_START), of(VS_BASELINE));
            push(&ui, &start, None);
            assert_eq!(model.get_figures_against().as_str(), "VS START");
            model.set_figures_against("x".into());
            push(&ui, &start, Some(&start));
            assert_eq!(model.get_figures_against().as_str(), "x", "not written again");
            push(&ui, &baseline, Some(&start));
            assert_eq!(model.get_figures_against().as_str(), "VS BASELINE");
        });
    }

    #[test]
    fn the_model_gets_the_card_text_and_the_row_hint_of_the_status() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let model = ui.global::<TrialsModel>();
            let texts = || {
                (
                    model.get_selected_preview().to_string(),
                    model.get_selected_hint().to_string(),
                )
            };
            let pair = |card: &str, hint: &str| (card.to_owned(), hint.to_owned());

            push_static(&ui);
            assert_eq!(texts(), pair("", UNSHOWN_HINT));
            push_preview(&ui, PreviewStatus::Shown);
            assert_eq!(texts(), pair("shown on the stone", SHOWN_HINT));
            push_preview(&ui, PreviewStatus::Off);
            assert_eq!(texts(), pair("", UNSHOWN_HINT));
        });
    }
}
