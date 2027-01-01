//! The multi-metric legend in `TuneModel`. It only reads completed rows; changing visibility
//! never starts, cancels or invalidates a sweep. The rows and the visibility rule are the
//! editor crate's.

use crate::{MainWindow, TuneMetricRow, TuneModel, gui::model_sync::push_rows};
use pleochroma_editor::{
    sweep::SweepRow,
    tune_view::{Visibility, metric_row_views},
};
use slint::ComponentHandle as _;

/// The legend's rows as `TuneModel` holds them.
pub(super) fn rows(rows: &[SweepRow], visible: Visibility) -> Vec<TuneMetricRow> {
    metric_row_views(rows, visible)
        .into_iter()
        .map(|row| TuneMetricRow {
            index: row.index,
            range_text: row.range_text.into(),
            commands: row.commands.into(),
            shown: row.shown,
        })
        .collect()
}

pub(super) fn push(ui: &MainWindow, measured: &[SweepRow], visible: Visibility) {
    let model = ui.global::<TuneModel>();
    let updated = rows(measured, visible);
    // Keep repeated legend controls alive so Space/Enter toggles retain keyboard focus.
    push_rows(&model.get_metrics(), updated, |rows| model.set_metrics(rows));
}
