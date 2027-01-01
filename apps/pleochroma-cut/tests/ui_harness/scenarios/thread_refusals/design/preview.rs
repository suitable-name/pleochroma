//! The row of the worker that plans a preview.

use super::{Row, run_row, toast_says};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{EditorModel, MainWindow, TrialsModel, VariantsModel, harness_support};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// A press on a trial whose plan thread does not start leaves the design on the stone and says
/// why; the next press shows the trial. Runs before any other preview of the window: a planner
/// that has started is not started again.
pub(super) fn preview_plan(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let tab = ui.global::<EditorModel>().get_inspector_tab();
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    let trials = ui.global::<TrialsModel>();
    let before = trials.get_rows().row_count();
    trials.invoke_keep_trial();
    if !ctx.wait_for("a trial is kept", Duration::from_secs(10), || {
        trials.get_rows().row_count() > before
    }) {
        return false;
    }
    let newest = trials
        .get_rows()
        .iter()
        .map(|row| row.number)
        .max()
        .unwrap_or_default();
    let what = format!("Trial {newest} cannot be shown. ");
    let row = Row {
        thread: "preview-plan",
        start: &|| {
            // A press on the picked row clears the pick, so it takes a second one.
            if trials.get_selected() == newest {
                trials.invoke_select(newest);
            }
            trials.invoke_select(newest);
        },
        told: &|| toast_says(ui, &what),
        free: &|| harness_support::harness_stone_status(ui).is_none(),
        again: &|| {
            harness_support::harness_stone_status(ui)
                .is_some_and(|(_, status)| format!("{status:?}") == "Shown")
        },
    };
    let done = run_row(ctx, &row);
    if trials.get_selected() == newest {
        trials.invoke_select(newest);
    }
    ui.global::<EditorModel>().set_inspector_tab(tab);
    pump(400);
    done
}
