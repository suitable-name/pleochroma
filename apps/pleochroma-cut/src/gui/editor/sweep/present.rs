//! Copies the Angle Sweep dialog's views (`pleochroma_editor::sweep`) into `SweepModel`.
//!
//! The table rows, the chart lines, the readout and the status lines are built by the editor
//! crate, which the browser uses too; this module only maps them onto Slint's structs.

use crate::{
    MainWindow, SweepCellItem, SweepColumnItem, SweepLegendItem, SweepModel, SweepPathItem,
    SweepRowItem,
    gui::model_sync::{patch_rows, push_rows, sync_rows},
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::sweep::{
    DEFAULT_PLOT_PX, DESIGN_MOVED_ON, SweepDialog, SweepRow, SweepRowView, axis_labels, chart_x,
    column_views, current_x_percent, legend_views, path_views, readout, result_title, table_views,
    TwoTierDialog, use_label, use_refusal,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

/// A position that is not on the chart (the model's "not shown").
const NOT_SHOWN: f32 = -1.0;

fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// The number the model (and `SweepStyle`) knows a figure by.
fn series_of(series: usize) -> i32 {
    i32::try_from(series).unwrap_or(0)
}

/// One row of the table as the Slint struct.
fn row_item(row: &SweepRowView) -> SweepRowItem {
    SweepRowItem {
        angle: row.angle.as_str().into(),
        status: row.status.into(),
        is_current: row.is_current,
        is_valid: row.is_valid,
        cells: model_of(
            row.cells
                .iter()
                .map(|cell| SweepCellItem {
                    text: cell.text.as_str().into(),
                    best: cell.best,
                })
                .collect(),
        ),
        notes: row.notes.as_str().into(),
    }
}

/// What the line above old results says; empty while they can be used.
pub(super) fn stale_text(old: bool) -> SharedString {
    if old {
        DESIGN_MOVED_ON.into()
    } else {
        SharedString::default()
    }
}

/// The status line of the mode on screen.
pub(super) fn push_status(ui: &MainWindow, one: &SweepDialog, two: &TwoTierDialog) {
    let model = ui.global::<SweepModel>();
    let line = if model.get_mode() == 1 {
        &two.status
    } else {
        &one.status
    };
    model.set_status_text(line.as_str().into());
}

/// The identity of a table row: its angle as the table shows it.
fn row_key(row: &SweepRowItem) -> SharedString {
    row.angle.clone()
}

/// The design's own angle on the chart, or the model's "not shown".
fn current_x(rows: &[SweepRow]) -> f32 {
    current_x_percent(rows).map_or(NOT_SHOWN, f64_to_f32)
}

/// Copies everything the results show into the model: the table, the chart and the pointer.
/// `old` says that the rows describe an earlier design. The list models stay, so that the
/// keyboard keeps its row.
pub(super) fn push_results(ui: &MainWindow, dialog: &SweepDialog, old: bool) {
    let model = ui.global::<SweepModel>();
    model.set_stale_text(stale_text(old));
    let Some(outcome) = &dialog.outcome else {
        model.set_has_results(false);
        sync_rows(&model.get_rows(), Vec::new(), row_key, |new| {
            model.set_rows(new);
        });
        push_rows(&model.get_columns(), Vec::new(), |new| {
            model.set_columns(new);
        });
        push_rows(&model.get_paths(), Vec::new(), |new| model.set_paths(new));
        push_rows(&model.get_legend(), Vec::new(), |new| model.set_legend(new));
        push_pointer(ui, dialog, old);
        return;
    };
    let columns = dialog.columns();
    model.set_has_results(true);
    model.set_result_title(result_title(outcome).into());
    let rows: Vec<SweepRowItem> = table_views(outcome, &columns)
        .iter()
        .map(row_item)
        .collect();
    sync_rows(&model.get_rows(), rows, row_key, |new| model.set_rows(new));
    let (low, high) = axis_labels(&outcome.rows);
    model.set_axis_low(low.into());
    model.set_axis_high(high.into());
    model.set_current_x(current_x(&outcome.rows));
    push_lines(ui, dialog);
    // The pointer and "Use" always come from the current results.
    push_pointer(ui, dialog, old);
}

/// After "Use": which row is the design's own angle now. The figures of the rows did not
/// change.
pub(super) fn push_marks(ui: &MainWindow, dialog: &SweepDialog, old: bool) {
    let Some(outcome) = &dialog.outcome else {
        return;
    };
    let model = ui.global::<SweepModel>();
    patch_rows(
        &model.get_rows(),
        &table_views(outcome, &dialog.columns()),
        |item: &mut SweepRowItem, view: &SweepRowView| {
            let status = SharedString::from(view.status);
            if item.status == status && item.is_current == view.is_current {
                return false;
            }
            item.status = status;
            item.is_current = view.is_current;
            true
        },
    );
    model.set_current_x(current_x(&outcome.rows));
    push_pointer(ui, dialog, old);
}

/// The plot's size in pixels as the chart last reported it, or the default before it has.
fn plot_px(model: &SweepModel<'_>) -> (f64, f64) {
    let (width, height) = (model.get_plot_width(), model.get_plot_height());
    if width > 0.0 && height > 0.0 {
        (f64::from(width), f64::from(height))
    } else {
        DEFAULT_PLOT_PX
    }
}

/// Copies the chart lines, their legend and the column toggles (after a pill was clicked).
pub(super) fn push_lines(ui: &MainWindow, dialog: &SweepDialog) {
    let model = ui.global::<SweepModel>();
    let lines = dialog.lines();
    let columns: Vec<SweepColumnItem> = column_views(&dialog.columns(), &dialog.shown)
        .iter()
        .map(|column| SweepColumnItem {
            title: column.title.as_str().into(),
            series: series_of(column.series),
            shown: column.shown,
        })
        .collect();
    push_rows(&model.get_columns(), columns, |new| model.set_columns(new));
    let paths: Vec<SweepPathItem> = path_views(dialog.rows(), &lines, plot_px(&model))
        .iter()
        .map(|path| SweepPathItem {
            commands: path.commands.as_str().into(),
            series: series_of(path.series),
        })
        .collect();
    push_rows(&model.get_paths(), paths, |new| model.set_paths(new));
    let legend: Vec<SweepLegendItem> = legend_views(dialog.rows(), &lines)
        .iter()
        .map(|entry| SweepLegendItem {
            text: entry.text.as_str().into(),
            series: series_of(entry.series),
        })
        .collect();
    push_rows(&model.get_legend(), legend, |new| model.set_legend(new));
    model.set_readout_text(readout(dialog).into());
}

/// Copies the selected and hovered rows: their guides on the chart, the readout and the
/// state of "Use this angle", which is off while the rows are `old`.
pub(super) fn push_pointer(ui: &MainWindow, dialog: &SweepDialog, old: bool) {
    let model = ui.global::<SweepModel>();
    let rows = dialog.rows();
    model.set_selected_row(row_number(dialog.selected));
    model.set_hover_row(row_number(dialog.hover));
    model.set_selected_x(x_of(rows, dialog.selected));
    model.set_hover_x(x_of(rows, dialog.hover));
    model.set_readout_text(readout(dialog).into());
    model.set_selected_usable(!old && dialog.pick().is_some());
    model.set_use_reason(use_refusal(dialog).into());
    model.set_use_label(use_label(dialog).into());
}

/// A row index as the model's `int`, `-1` for none.
fn row_number(row: Option<usize>) -> i32 {
    row.and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// A row's x position on the chart in percent, or the model's "not shown".
fn x_of(rows: &[SweepRow], row: Option<usize>) -> f32 {
    chart_x(rows, row).map_or(NOT_SHOWN, f64_to_f32)
}

/// The tier combo's entries.
pub(super) fn tier_names(labels: Vec<String>) -> ModelRc<SharedString> {
    model_of(labels.into_iter().map(SharedString::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::{
        editor::sweep::tests::{outcome_of_rows, three_rows},
        model_sync::watch::watch,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{EditorSession, ResultBasis, sweep::SweepOutcome};
    use slint::Model;

    fn dialog_with(outcome: SweepOutcome) -> SweepDialog {
        let mut dialog = SweepDialog::new();
        dialog.outcome = Some(outcome);
        dialog
    }

    fn basis() -> ResultBasis {
        ResultBasis::of(&EditorSession::with_history(
            pleochroma_cut_core::Design::new(
                pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
                pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
                pleochroma_cut_core::ConstraintTier::standard_round_brilliant(),
            ),
            pleochroma_cut_core::History::new(),
        ))
    }

    #[test]
    fn the_status_line_belongs_to_the_mode_on_screen() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut one = SweepDialog::new();
            let mut two = TwoTierDialog::new();
            one.status = "Done: 21 angles, 18 valid.".to_owned();
            let model = ui.global::<SweepModel>();
            let shown = |mode: i32, one: &SweepDialog, two: &TwoTierDialog| {
                model.set_mode(mode);
                push_status(&ui, one, two);
                model.get_status_text().to_string()
            };
            assert_eq!(shown(0, &one, &two), "Done: 21 angles, 18 valid.");
            assert_eq!(shown(1, &one, &two), "");
            two.status = "Done: 81 angle pairs, 80 valid.".to_owned();
            assert_eq!(shown(1, &one, &two), "Done: 81 angle pairs, 80 valid.");
            assert_eq!(shown(0, &one, &two), "Done: 21 angles, 18 valid.");
        });
    }

    #[test]
    fn row_numbers_and_positions_use_minus_one_for_none() {
        assert_eq!(row_number(None), -1);
        assert_eq!(row_number(Some(3)), 3);
        assert_eq!(x_of(&[], Some(0)), NOT_SHOWN);
    }

    #[test]
    fn using_an_angle_changes_two_rows_of_the_table() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut dialog = dialog_with(outcome_of_rows(three_rows()));
            push_results(&ui, &dialog, false);
            let model = ui.global::<SweepModel>();
            let rows = model.get_rows();
            let columns = model.get_columns();
            let paths = model.get_paths();
            let legend = model.get_legend();
            let cells = rows.row_data(0).expect("a row").cells;
            let notes = watch(&rows);
            assert!(dialog.select(2));
            dialog.mark_applied(2, basis());
            push_marks(&ui, &dialog, false);
            assert_eq!(model.get_rows(), rows);
            assert_eq!(model.get_columns(), columns);
            assert_eq!(model.get_paths(), paths);
            assert_eq!(model.get_legend(), legend);
            assert_eq!(model.get_rows().row_data(0).expect("a row").cells, cells);
            assert_eq!(notes.changed.borrow().len(), 2);
            assert_eq!(notes.added.get(), 0);
            assert_eq!(notes.removed.get(), 0);
            assert_eq!(notes.resets.get(), 0);
            let applied = rows.row_data(2).expect("a row");
            assert!(applied.is_current);
            assert_eq!(applied.status.as_str(), "Current");
            let before = rows.row_data(1).expect("a row");
            assert!(!before.is_current);
            assert_eq!(before.status.as_str(), "");
            assert!(!model.get_selected_usable());
        });
    }

    #[test]
    fn the_current_guide_follows_the_used_angle() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut dialog = dialog_with(outcome_of_rows(three_rows()));
            push_results(&ui, &dialog, false);
            let model = ui.global::<SweepModel>();
            assert!((model.get_current_x() - 50.0).abs() < 1e-3);
            assert!(dialog.select(2));
            dialog.mark_applied(2, basis());
            push_marks(&ui, &dialog, false);
            assert!((model.get_current_x() - 98.0).abs() < 1e-3);
            assert!((model.get_selected_x() - 98.0).abs() < 1e-3);
        });
    }

    #[test]
    fn marks_without_a_change_write_nothing() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut dialog = dialog_with(outcome_of_rows(three_rows()));
            assert!(dialog.select(2));
            push_results(&ui, &dialog, false);
            let model = ui.global::<SweepModel>();
            let notes = watch(&model.get_rows());
            push_marks(&ui, &dialog, false);
            assert!(notes.changed.borrow().is_empty());
            push_marks(&ui, &SweepDialog::new(), false);
            assert!(notes.changed.borrow().is_empty());
            assert!(model.get_selected_usable());
            model.set_stale_text("left alone".into());
            push_marks(&ui, &dialog, true);
            assert!(!model.get_selected_usable());
            assert_eq!(model.get_stale_text().as_str(), "left alone");
        });
    }

    #[test]
    fn new_results_keep_the_models_of_the_table() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("a window");
            let mut dialog = dialog_with(outcome_of_rows(three_rows()));
            push_results(&ui, &dialog, false);
            let model = ui.global::<SweepModel>();
            let rows = model.get_rows();
            let columns = model.get_columns();
            let paths = model.get_paths();
            let legend = model.get_legend();
            let same = || {
                model.get_rows() == rows
                    && model.get_columns() == columns
                    && model.get_paths() == paths
                    && model.get_legend() == legend
            };

            let mut four = three_rows();
            let mut first = four[0].clone();
            first.angle_deg = -39.0;
            four.insert(0, first);
            dialog.outcome = Some(outcome_of_rows(four));
            push_results(&ui, &dialog, false);
            assert!(same());
            assert_eq!(rows.row_count(), 4);

            let mut changed = three_rows();
            if let Some(metrics) = &mut changed[1].metrics {
                metrics.brilliance_pct = 66.0;
            }
            dialog.outcome = Some(outcome_of_rows(changed));
            push_results(&ui, &dialog, false);
            assert!(same());
            assert_eq!(rows.row_count(), 3);
            let middle = rows.row_data(1).expect("a row");
            assert_eq!(middle.angle.as_str(), "41.00");
            assert_eq!(
                middle.cells.row_data(0).expect("a cell").text.as_str(),
                "66.00"
            );

            dialog.toggle(pleochroma_editor::sweep::SweepMetric::Brilliance);
            push_lines(&ui, &dialog);
            assert!(same());
            assert!(model.get_has_results());

            dialog.clear_results();
            push_results(&ui, &dialog, false);
            assert!(same());
            assert_eq!(rows.row_count(), 0);
            assert!(!model.get_has_results());
        });
    }
}
