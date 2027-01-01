//! The row of the small sweep of Tune.

use super::super::{CAUSE, Row, run_row};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, MainWindow, TuneModel};
use slint::ComponentHandle;

/// The small sweep of Tune: the refusal stands where the chart would be.
pub(super) fn tune_sweep(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let tune = ui.global::<TuneModel>();
    editor.set_inspector_tab(2);
    tune.set_active(true);
    tune.invoke_mode_changed();
    editor.set_selected_tier_index(5);
    pump(600);
    let row = Row {
        thread: "tune-mini-sweep",
        start: &|| tune.invoke_redraw(),
        told: &|| {
            let note = tune.get_sweep_note();
            note.contains("The sweep could not start") && note.contains(CAUSE)
        },
        free: &|| tune.get_sweep_state() != 1,
        again: &|| tune.get_sweep_state() == 2,
    };
    run_row(ctx, &row)
}
