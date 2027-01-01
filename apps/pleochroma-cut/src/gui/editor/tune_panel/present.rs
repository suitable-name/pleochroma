//! Copies the Tune view's plain views (`pleochroma_editor::tune_view`) into `TuneModel`.
//!
//! The tier rows, the chart's marks and every sentence are built by the editor crate, which the
//! browser uses too; this module only maps them onto Slint's structs.

use crate::{
    MainWindow, TuneBand, TuneModel, TuneTierRow,
    gui::{
        editor::state::flat_tier_identity,
        model_sync::{RowSync, sync_rows},
    },
};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::{
    sweep::{SweepRow, chart_x_percent},
    tune_view::{ChartMarks, TuneTierRowView, Visibility},
};
use slint::{ComponentHandle as _, ModelRc, VecModel};

/// A position that is not on the chart (the model's "not shown").
const NOT_SHOWN: f32 = -1.0;

fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// One tier row of the design of `epoch` as `TuneModel` holds it.
pub(super) fn tier_row(row: TuneTierRowView, epoch: u64) -> TuneTierRow {
    TuneTierRow {
        tier: row.tier,
        id: row
            .id
            .map_or_else(Default::default, |id| flat_tier_identity(epoch, id))
            .into(),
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

/// Brings the listed tier rows to `rows`, keeping each row by the identity of its tier; `set`
/// is reached only for a list that cannot be changed in place.
pub(super) fn sync_tiers(
    shown: &ModelRc<TuneTierRow>,
    rows: Vec<TuneTierRow>,
    set: impl FnOnce(ModelRc<TuneTierRow>),
) -> RowSync {
    sync_rows(shown, rows, |row| row.id.clone(), set)
}

/// Copies the tier list of the design of `epoch` into the model.
pub(super) fn push_tiers(ui: &MainWindow, epoch: u64, rows: Vec<TuneTierRowView>) {
    let model = ui.global::<TuneModel>();
    let rows = rows.into_iter().map(|row| tier_row(row, epoch)).collect();
    sync_tiers(&model.get_tiers(), rows, |new| model.set_tiers(new));
}

/// Copies the chart's marks into the model.
pub(super) fn push_chart(ui: &MainWindow, marks: &ChartMarks) {
    let model = ui.global::<TuneModel>();
    model.set_plateau(model_of(
        marks
            .plateau
            .iter()
            .map(|&(x, w)| TuneBand {
                x: f64_to_f32(x),
                w: f64_to_f32(w),
            })
            .collect(),
    ));
    let mark = |mark: Option<(f64, f64)>| {
        mark.map_or((NOT_SHOWN, NOT_SHOWN), |(x, y)| {
            (f64_to_f32(x), f64_to_f32(y))
        })
    };
    let (current_x, current_y) = mark(marks.current);
    model.set_current_x(current_x);
    model.set_current_y(current_y);
    let (best_x, best_y) = mark(marks.best);
    model.set_best_x(best_x);
    model.set_best_y(best_y);
    model.set_axis_low(marks.axis_low.as_str().into());
    model.set_axis_high(marks.axis_high.as_str().into());
}

/// Empties the chart (nothing drawn).
pub(super) fn clear_chart(ui: &MainWindow, visible: Visibility) {
    push_chart(ui, &ChartMarks::default());
    super::metrics::push(ui, &[], visible);
    let model = ui.global::<TuneModel>();
    model.set_readout_text("".into());
    model.set_hover_x(NOT_SHOWN);
    model.set_can_jump(false);
}

/// Puts the pointer's guide on the chart (`None` hides it).
pub(super) fn push_hover(ui: &MainWindow, rows: &[SweepRow], hover: Option<usize>) {
    let x = hover
        .filter(|&index| index < rows.len())
        .map_or(NOT_SHOWN, |index| f64_to_f32(chart_x_percent(rows, index)));
    ui.global::<TuneModel>().set_hover_x(x);
}
