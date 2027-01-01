//! Pushing the Tune view's plain views (`pleochroma_editor::tune_view`) into `TuneModel`.
//!
//! [`tier_row`] and the chart pushes map the editor's plain structs onto Slint's row, band and
//! metric structs; [`apply_rebuild`] and [`apply_sweep`] copy a computed view into the model.

use super::{RebuildOut, SweepOut};
use crate::{AppWindow, TuneBand, TuneMetricRow, TuneModel, TuneTierRow};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::{
    sweep::{SweepRow, chart_x_percent},
    tune_view::{
        ChartMarks, FIGURES, TuneTierRowView, Visibility, figure_names as editor_figure_names,
        metric_row_views, readout,
    },
};
use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};

/// A position that is not on the chart (the model's "not shown").
const NOT_SHOWN: f32 = -1.0;

/// A Slint model from `items`.
pub(super) fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A float for a Slint property.
fn to_f32(value: f64) -> f32 {
    f64_to_f32(value)
}

/// The figure combo's entries: the labels of `FIGURES`, in its order.
pub(super) fn figure_names() -> Vec<SharedString> {
    editor_figure_names()
        .into_iter()
        .map(SharedString::from)
        .collect()
}

/// The figure index on screen, kept inside the figures the chart has.
pub(super) fn figure_of(model: &TuneModel<'_>) -> usize {
    usize::try_from(model.get_figure_index())
        .unwrap_or(0)
        .min(FIGURES.len() - 1)
}

/// One row of the tier list.
fn tier_row(row: TuneTierRowView) -> TuneTierRow {
    TuneTierRow {
        tier: row.tier,
        code: row.code.into(),
        name: row.name.into(),
        angle: row.angle.into(),
        change: row.change.into(),
        note: row.note.into(),
        accepted: row.accepted,
        selectable: row.selectable,
        selected: row.selected,
        can_up: row.moves.up,
        can_down: row.moves.down,
    }
}

/// Copies a rebuilt tier list and the picked tier's panel into the model.
pub(super) fn apply_rebuild(ui: &AppWindow, out: RebuildOut) {
    let model = ui.global::<TuneModel>();
    model.set_has_design(out.has_design);
    model.set_tiers(model_of(out.tiers.into_iter().map(tier_row).collect()));
    model.set_status_text(out.status.as_str().into());
    let selection = out.selection;
    model.set_has_selection(selection.has_selection);
    model.set_title(selection.title.as_str().into());
    model.set_angle_text(selection.angle_text.as_str().into());
    model.set_can_accept(selection.buttons.can_accept);
    model.set_can_revert(selection.buttons.can_revert);
    model.set_can_next(selection.buttons.can_next);
    model.set_pair_names(model_of(
        selection
            .pair_names
            .into_iter()
            .map(SharedString::from)
            .collect(),
    ));
    model.set_pair_index(0);
}

/// Copies the sweep's state and, when it changed, its chart into the model.
pub(super) fn apply_sweep(ui: &AppWindow, out: SweepOut) {
    let model = ui.global::<TuneModel>();
    model.set_sweep_state(out.state);
    model.set_sweep_progress(out.progress);
    model.set_sweep_stale(out.stale);
    model.set_can_jump(out.can_jump);
    if out.clear_chart {
        clear_chart(ui, out.visible);
    }
    if let Some(chart) = out.chart {
        push_chart(ui, &chart.marks);
        push_metrics(ui, &chart.rows, chart.visible);
        let figure = figure_of(&model);
        model.set_hover_x(NOT_SHOWN);
        model.set_readout_text(readout(&chart.rows, figure, None, chart.visible).into());
    }
}

/// Copies the chart's marks into the model.
pub(super) fn push_chart(ui: &AppWindow, marks: &ChartMarks) {
    let model = ui.global::<TuneModel>();
    model.set_chart_commands(marks.commands.as_str().into());
    model.set_plateau(model_of(
        marks
            .plateau
            .iter()
            .map(|&(x, w)| TuneBand {
                x: to_f32(x),
                w: to_f32(w),
            })
            .collect(),
    ));
    let mark = |mark: Option<(f64, f64)>| {
        mark.map_or((NOT_SHOWN, NOT_SHOWN), |(x, y)| (to_f32(x), to_f32(y)))
    };
    let (current_x, current_y) = mark(marks.current);
    model.set_current_x(current_x);
    model.set_current_y(current_y);
    let (best_x, best_y) = mark(marks.best);
    model.set_best_x(best_x);
    model.set_best_y(best_y);
    model.set_axis_low(marks.axis_low.as_str().into());
    model.set_axis_high(marks.axis_high.as_str().into());
    model.set_range_text(marks.range_text.as_str().into());
}

/// Empties the chart (nothing drawn).
pub(super) fn clear_chart(ui: &AppWindow, visible: Visibility) {
    push_chart(ui, &ChartMarks::default());
    push_metrics(ui, &[], visible);
    let model = ui.global::<TuneModel>();
    model.set_readout_text("".into());
    model.set_hover_x(NOT_SHOWN);
    model.set_can_jump(false);
}

/// The pointer's guide position in percent of the plot, or the model's "not shown".
pub(super) fn hover_x(rows: &[SweepRow], hover: Option<usize>) -> f32 {
    hover
        .filter(|&index| index < rows.len())
        .map_or(NOT_SHOWN, |index| to_f32(chart_x_percent(rows, index)))
}

/// The legend's rows: each figure's range, its independently scaled path and whether it shows.
pub(super) fn metric_rows(rows: &[SweepRow], visible: Visibility) -> Vec<TuneMetricRow> {
    metric_row_views(rows, visible)
        .into_iter()
        .map(|row| TuneMetricRow {
            index: row.index,
            label: row.label.into(),
            range_text: row.range_text.into(),
            commands: row.commands.into(),
            shown: row.shown,
        })
        .collect()
}

/// Pushes the legend rows, keeping the existing row objects while the count is the same so
/// Space and Enter keep the keyboard focus on a toggle.
pub(super) fn push_metrics(ui: &AppWindow, measured: &[SweepRow], visible: Visibility) {
    let model = ui.global::<TuneModel>();
    let updated = metric_rows(measured, visible);
    let current = model.get_metrics();
    if let Some(current) = current.as_any().downcast_ref::<VecModel<TuneMetricRow>>() {
        if current.row_count() == updated.len() {
            for (index, row) in updated.into_iter().enumerate() {
                if current.row_data(index).is_none_or(|old| old != row) {
                    current.set_row_data(index, row);
                }
            }
        } else {
            current.set_vec(updated);
        }
    } else {
        model.set_metrics(model_of(updated));
    }
    model.set_no_metrics_shown(visible.selected().is_empty());
    model.set_objective_shown(visible.shown(figure_of(&model)));
}
