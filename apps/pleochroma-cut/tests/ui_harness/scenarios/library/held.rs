//! Scenarios: what a held library row's line says once the cause has ended.

use super::{
    super::dialogs,
    ensure_library_open, select_row,
};
use crate::support::{Ctx, app::pump, driving, library_designs};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a design may take to open, or a line to change.
const BOUND: Duration = Duration::from_secs(30);

/// The app over the seeded library with the first row opened for editing and nothing running.
fn opened_first_row(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    if select_row(ctx, 0).is_none() {
        ctx.expect(false, "library-select", "the library list is empty");
        return None;
    }
    let opened = ctx.wait_for("the clicked design opens in the editor", BOUND, || {
        viewport.get_view_owner() == 1
            && editor.get_tiers().row_count() > 0
            && !editor.get_solve_running()
    });
    if !opened
        || !ctx.expect(
            harness_support::editor_design_dump().is_some(),
            "held-row-design",
            "no design is open",
        )
    {
        return None;
    }
    Some(ui.clone_strong())
}

/// Clicks list row `index` and waits for the line to give `reason`.
fn click_row_and_wait(ctx: &mut Ctx<'_>, ui: &MainWindow, index: usize, reason: i32) -> bool {
    if select_row(ctx, index).is_none() {
        ctx.expect(false, "library-select", "the library has too few rows");
        return false;
    }
    wait_for_reason(ctx, ui, reason)
}

fn wait_for_reason(ctx: &mut Ctx<'_>, ui: &MainWindow, reason: i32) -> bool {
    let viewport = ui.global::<ViewportModel>();
    ctx.wait_for(
        &format!("the line of the held row gives reason {reason}"),
        BOUND,
        || viewport.get_view_only_reason() == reason,
    )
}

/// Waits for the clicked row to be the open design.
fn wait_for_the_row_to_open(ctx: &mut Ctx<'_>, ui: &MainWindow, before: Option<&str>) -> bool {
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for("the held row opens", BOUND, || {
        viewport.get_view_owner() == 1
            && viewport.get_view_only_reason() == 0
            && !editor.get_solve_running()
            && harness_support::editor_design_dump().as_deref() != before
    })
}

/// A row held for a run says that it is not open once the run has ended, and opens with "Edit
/// This Design"; a row held for unsaved changes says so after Undo went back.
pub(super) fn the_line_follows_the_end_of_a_run_and_an_undo(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_first_row(ctx) else {
        return;
    };
    let open = harness_support::editor_design_dump();
    let held = harness_support::hold_long_job(&ui, LongJob::Optimize);
    if !click_row_and_wait(ctx, &ui, 1, 2) {
        return;
    }
    drop(held);
    if !wait_for_reason(ctx, &ui, 5) {
        return;
    }
    ctx.expect(
        harness_support::editor_design_dump() == open,
        "run-end-keeps-design",
        "the end of the run replaced the open design",
    );
    let edit = match driving::press(ctx.app, Control::named("Edit This Design")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(
                false,
                "held-row-edit",
                format!("no \"Edit This Design\" button: {why}"),
            );
            return;
        }
    };
    let row_opened = wait_for_the_row_to_open(ctx, &ui, open.as_deref());
    edit.judge(row_opened);
    if !row_opened {
        return;
    }

    if !ctx.expect(
        dialogs::nudge_first_tier(&ui),
        "edit-design",
        "nudging a tier did not change the design",
    ) {
        return;
    }
    if !click_row_and_wait(ctx, &ui, 2, 1) {
        return;
    }
    let selected = ui.global::<LibraryModel>().get_selected_entry_id();
    ui.global::<EditorModel>().invoke_undo();
    wait_for_reason(ctx, &ui, 5);
    ctx.expect(
        ui.global::<LibraryModel>().get_selected_entry_id() == selected,
        "undo-keeps-selection",
        "Undo moved the library selection",
    );
    ctx.check_health("held row after the end of a run and an Undo");
}

/// The guard of a real run drives the line: it names the run, and once the guard is gone it says
/// that the design is not open.
pub(super) fn the_held_row_follows_a_real_run(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_first_row(ctx) else {
        return;
    };
    let name = ui.global::<EditorModel>().get_design_label();
    let held = harness_support::hold_long_job(&ui, LongJob::AngleSweep);
    if !click_row_and_wait(ctx, &ui, 1, 2) {
        return;
    }
    let sweeping = "This library design is shown view-only while the Angle Sweep runs.";
    ctx.expect(
        ctx.app.main_view().has(sweeping),
        "held-row-names-run",
        "the line does not name the Angle Sweep",
    );
    drop(held);
    if !wait_for_reason(ctx, &ui, 5) {
        return;
    }
    let not_open =
        format!("This library design is not open for editing. {name} is still open in the editor.");
    let view = ctx.app.main_view();
    ctx.expect(
        view.has(&not_open) && view.has("Edit This Design"),
        "held-row-after-run",
        "after the run the line does not offer the design",
    );
    ctx.expect(
        !view
            .labels()
            .iter()
            .any(|label| label.contains("an action runs")),
        "held-row-unnamed-action",
        "the window speaks of an action without its name",
    );
    ctx.check_health("held row following a real run");
}

/// A click that meets a Solve says after a while that an action runs, and opens its row when the
/// Solve ends.
pub(super) fn a_click_that_waits_for_a_solve_opens_when_it_ends(ctx: &mut Ctx<'_>) {
    let Some(ui) = opened_first_row(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let open = harness_support::editor_design_dump();
    let gate = harness_support::AUTO_SOLVE_WORKERS.block();
    editor.invoke_solve();
    if !ctx.wait_for("the solve's worker is held", BOUND, || {
        gate.waiting() == 1 && editor.get_solve_running()
    }) {
        return;
    }
    if select_row(ctx, 1).is_none() {
        ctx.expect(false, "library-select", "the library has no second row");
        return;
    }
    pump(6000);
    let reason = ui.global::<ViewportModel>().get_view_only_reason();
    ctx.expect(
        reason == 2 && harness_support::editor_design_dump() == open,
        "waiting-click-says-so",
        format!("after 6 s of a Solve: view_only_reason {reason}"),
    );
    drop(gate);
    wait_for_the_row_to_open(ctx, &ui, open.as_deref());
    ctx.check_health("a click that waited for a Solve");
}
