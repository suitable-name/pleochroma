//! What the browser's Angle Sweep dialog shows: the shared dialog views
//! (`pleochroma_editor::sweep`) mapped onto the Slint structs and copied into `SweepModel`.
//!
//! The builders map plain data and return Slint's plain structs (no window needed); the
//! `push_*` functions copy their results into the model.

use crate::{
    AppWindow, SweepCellItem, SweepColumnItem, SweepLegendItem, SweepModel, SweepPathItem,
    SweepRowItem,
};
use pleochroma_editor::sweep::{
    Checked, DEFAULT_PLOT_PX, DESIGN_MOVED_ON, Fields, SweepCellView, SweepDialog, SweepMetric,
    SweepOutcome, SweepRow, SweepRowView, TwoTierDialog, axis_labels, chart_x, column_views,
    current_x_percent, legend_views, path_views, readout, result_title, table_views, use_label,
    use_refusal,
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

/// One cell of the table as the Slint struct.
fn cell_item(cell: &SweepCellView) -> SweepCellItem {
    SweepCellItem {
        text: cell.text.as_str().into(),
        best: cell.best,
    }
}

/// One row of the table as the Slint struct.
fn row_item(row: &SweepRowView) -> SweepRowItem {
    SweepRowItem {
        angle: row.angle.as_str().into(),
        status: row.status.into(),
        is_current: row.is_current,
        is_valid: row.is_valid,
        cells: model_of(row.cells.iter().map(cell_item).collect()),
        notes: row.notes.as_str().into(),
    }
}

/// The table: a row per angle, a cell per column, the best figure of each column marked.
pub(super) fn table_items(outcome: &SweepOutcome, columns: &[SweepMetric]) -> Vec<SweepRowItem> {
    table_views(outcome, columns).iter().map(row_item).collect()
}

/// The column titles, each telling whether the figure's line is on the chart.
pub(super) fn column_items(columns: &[SweepMetric], shown: &[SweepMetric]) -> Vec<SweepColumnItem> {
    column_views(columns, shown)
        .iter()
        .map(|column| SweepColumnItem {
            title: column.title.as_str().into(),
            series: series_of(column.series),
            shown: column.shown,
        })
        .collect()
}

/// The chart lines for `lines`; a figure with no value anywhere draws nothing. Dashed
/// figures come as dash segments for a plot of `plot_px` (width, height) pixels.
pub(super) fn path_items(
    rows: &[SweepRow],
    lines: &[SweepMetric],
    plot_px: (f64, f64),
) -> Vec<SweepPathItem> {
    path_views(rows, lines, plot_px)
        .iter()
        .map(|path| SweepPathItem {
            commands: path.commands.as_str().into(),
            series: series_of(path.series),
        })
        .collect()
}

/// What each drawn line's height means (its lowest and highest value).
pub(super) fn legend_items(rows: &[SweepRow], lines: &[SweepMetric]) -> Vec<SweepLegendItem> {
    legend_views(rows, lines)
        .iter()
        .map(|entry| SweepLegendItem {
            text: entry.text.as_str().into(),
            series: series_of(entry.series),
        })
        .collect()
}

/// A row index as the model's `int`, `-1` for none.
fn row_number(row: Option<usize>) -> i32 {
    row.and_then(|index| i32::try_from(index).ok())
        .unwrap_or(-1)
}

/// A row's x position on the chart in percent, or the model's "not shown".
fn x_of(rows: &[SweepRow], row: Option<usize>) -> f32 {
    chart_x(rows, row).map_or(NOT_SHOWN, pleochroma::cast::f64_to_f32)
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

/// The tier combo's entries.
pub(super) fn tier_names(labels: Vec<String>) -> ModelRc<SharedString> {
    model_of(labels.into_iter().map(SharedString::from).collect())
}

/// Shows what the form comes to under it: the summary line, or why it cannot run.
pub(super) fn push_check(ui: &AppWindow, checked: &Checked) {
    let model = ui.global::<SweepModel>();
    match checked {
        Checked::Ready { summary, .. } => {
            model.set_summary(summary.as_str().into());
            model.set_form_ok(true);
        }
        Checked::Refused(message) => {
            model.set_summary(message.as_str().into());
            model.set_form_ok(false);
        }
    }
}

/// Puts a tier's range into the three number fields.
pub(super) fn push_fields(ui: &AppWindow, fields: &Fields) {
    let model = ui.global::<SweepModel>();
    model.set_from_text(fields.from.as_str().into());
    model.set_to_text(fields.to.as_str().into());
    model.set_step_text(fields.step.as_str().into());
}

/// The status line of the mode on screen.
pub(super) fn push_status(ui: &AppWindow, one: &SweepDialog, two: &TwoTierDialog) {
    let model = ui.global::<SweepModel>();
    let line = if model.get_mode() == 1 {
        &two.status
    } else {
        &one.status
    };
    model.set_status(line.as_str().into());
}

/// What the line above old results says; empty while they can be used.
pub(super) fn stale_text(old: bool) -> SharedString {
    if old {
        DESIGN_MOVED_ON.into()
    } else {
        SharedString::default()
    }
}

/// Copies everything the results show into the model: the table, the chart and the pointer.
/// `old` says that the rows describe an earlier design.
pub(super) fn push_results(ui: &AppWindow, dialog: &SweepDialog, old: bool) {
    let model = ui.global::<SweepModel>();
    model.set_stale_text(stale_text(old));
    let Some(outcome) = &dialog.outcome else {
        model.set_has_results(false);
        model.set_rows(model_of(Vec::new()));
        model.set_columns(model_of(Vec::new()));
        model.set_paths(model_of(Vec::new()));
        model.set_legend(model_of(Vec::new()));
        push_pointer(ui, dialog, old);
        return;
    };
    let columns = dialog.columns();
    model.set_has_results(true);
    model.set_result_title(result_title(outcome).into());
    model.set_rows(model_of(table_items(outcome, &columns)));
    let (low, high) = axis_labels(&outcome.rows);
    model.set_axis_low(low.into());
    model.set_axis_high(high.into());
    let current_x =
        current_x_percent(&outcome.rows).map_or(NOT_SHOWN, pleochroma::cast::f64_to_f32);
    model.set_current_x(current_x);
    push_lines(ui, dialog);
    // The pointer and "Use" always come from the current results, also when the results were
    // replaced or marked applied in place.
    push_pointer(ui, dialog, old);
}

/// Copies the chart lines, their legend and the column toggles (after a pill was clicked).
pub(super) fn push_lines(ui: &AppWindow, dialog: &SweepDialog) {
    let model = ui.global::<SweepModel>();
    let lines = dialog.lines();
    let plot_px = plot_px(&model);
    model.set_columns(model_of(column_items(&dialog.columns(), &dialog.shown)));
    model.set_paths(model_of(path_items(dialog.rows(), &lines, plot_px)));
    model.set_legend(model_of(legend_items(dialog.rows(), &lines)));
    model.set_readout_text(readout(dialog).into());
}

/// Copies the selected and hovered rows: their guides on the chart, the readout and the
/// state of "Use this angle", which is off while the rows are `old`.
pub(super) fn push_pointer(ui: &AppWindow, dialog: &SweepDialog, old: bool) {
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
