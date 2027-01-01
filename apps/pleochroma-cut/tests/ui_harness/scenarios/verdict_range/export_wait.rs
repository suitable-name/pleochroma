//! The question of a waiting cutting sheet export, answered by its own controls.

use super::{WORKER, hold_sheet_trace, release_sheet_trace};
use crate::scenarios::dialogs::click_backdrop;
use crate::support::{Ctx, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    MainWindow, RiFieldModel,
    harness_effects::judges::app_windows::{WaitAnswered, wait_answer_problem},
    harness_routes::control::Control,
    harness_support,
};
use slint::ComponentHandle;
use std::path::PathBuf;

/// An export waits for its held trace; `answer` ends the wait.
///
/// Returns the file it would have written, `None` (a finding) when a step did not come.
/// `writes`: the answer lets the sheet be written.
pub(super) fn answered_wait(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    name: &str,
    writes: bool,
    answer: impl FnOnce(&mut Ctx<'_>) -> Result<Option<Credit>, String>,
) -> Option<PathBuf> {
    let file = ctx.scratch_file(name);
    harness_support::queue_picker_path(file.clone());
    let picker_before = harness_support::pending_picker_answers();
    let Some(hold) = hold_sheet_trace(ctx, ui) else {
        harness_support::clear_picker_answers();
        return None;
    };
    let field = ui.global::<RiFieldModel>();
    pump(200);
    ctx.expect(
        field.get_export_waiting(),
        "export-wait-shown",
        format!("{name}: the export does not wait for its trace"),
    );
    let credit = match answer(ctx) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "export-wait-answer", why);
            release_sheet_trace(ctx, &hold);
            harness_support::clear_picker_answers();
            return None;
        }
    };
    pump(100);
    if writes {
        let written = file.clone();
        ctx.wait_for(
            "the sheet without the range is written",
            WORKER,
            move || written.exists(),
        );
    }
    let cancelled_before_trace = writes || ctx.expect(
        !field.get_export_waiting() && !file.exists()
            && harness_support::pending_picker_answers() == picker_before,
        "export-wait-cancel-before-trace",
        format!("{name}: the held trace outlasted the cancellation, but the export stayed open or used its picker"),
    );
    let kept = release_sheet_trace(ctx, &hold);
    // The sheet is written on a worker, after its file dialog: a consumed answer shows that a
    // cancelled export went on, even before its file is there.
    let went_on = !writes && harness_support::pending_picker_answers() != picker_before;
    let problem = wait_answer_problem(&WaitAnswered {
        writes,
        file: went_on || file.exists(),
        kept: &kept,
        waiting: field.get_export_waiting(),
    });
    let settled = problem.is_none();
    ctx.expect(
        settled,
        "export-wait-settles",
        format!("{name}: {}", problem.unwrap_or_default()),
    );
    if let Some(credit) = credit {
        credit.judge(settled && cancelled_before_trace);
    }
    harness_support::clear_picker_answers();
    Some(file)
}

/// Presses the answer `label` of the waiting export, which fires `callback`.
pub(super) fn answer_by_button(
    ctx: &Ctx<'_>,
    label: &str,
    callback: &str,
) -> Result<Option<Credit>, String> {
    driving::press(ctx.app, Control::named(label)).map(|credit| Some(credit.drives(callback)))
}

/// The ways out of the question that write no sheet: its button, Escape and a click beside it.
pub(super) fn cancelled_three_ways(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    answered_wait(ctx, ui, "cancelled.html", false, |ctx| {
        answer_by_button(ctx, "Cancel Export", "RiFieldModel.cancel_export_wait")
    });
    answered_wait(ctx, ui, "escaped.html", false, |ctx| {
        ctx.press("Escape");
        Ok(None)
    });
    answered_wait(ctx, ui, "beside.html", false, |ctx| {
        click_backdrop(ctx.app);
        Ok(None)
    });
}
