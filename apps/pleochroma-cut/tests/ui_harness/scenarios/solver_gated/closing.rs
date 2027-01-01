//! Pending write-time solves when the window closes.

use super::super::{editor::solved_template, files::save_as};
use crate::support::{Ctx, waits::WORKER};
use pleochroma_cut::{EditorModel, harness_support::{self, ArmedFault}};
use slint::ComponentHandle;
use std::{cell::RefCell, fs, rc::Rc, thread, time::{Duration, Instant}};

/// A save and an export wait behind a solve on the write-time
/// worker when the window is released. Each waiting caller is told once that the window closed:
/// no "not a closed solid" question, no file written, and the worker's own late answer tells
/// nobody again. Fails when the release drops a waiting caller, or reports the closing as a
/// design that does not solve. A Save As before it is the control.
pub(super) fn closing_the_window_tells_each_waiting_save_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(path) = save_as(ctx, "before_close.psdd") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let dump = harness_support::editor_design_dump();
    editor.invoke_nudge_angle(0, 0.1);
    if !ctx.wait_for("the edit applies", Duration::from_secs(10), || {
        harness_support::editor_design_dump().is_some_and(|edited| Some(edited) != dump)
    }) || !ctx.wait_for(
        "the edit's preview frame lands",
        Duration::from_secs(30),
        || Some(harness_support::preview_job_generation()) == harness_support::editor_generation(),
    ) {
        return;
    }
    let Ok(saved_bytes) = fs::read(&path) else {
        ctx.expect(false, "save-control", "could not read the file saved before closing");
        return;
    };
    let mark = harness_support::message_mark();

    let told: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&told);
    let notices = harness_support::closing_notices_told();
    let answers = harness_support::write_solve_answers();
    let entries = harness_support::solve_entries();
    // Nothing is pumped from here to the release, so all three still wait at it: the first on
    // the worker, the export and the save behind it.
    let Some(fault) = harness_support::submit_panicking_solve(&ui, move |message| {
        sink.borrow_mut().push(message);
    }) else {
        ctx.expect(false, "solve-submitted", "the editor had no live design to solve");
        return;
    };
    editor.invoke_export_diagram();
    editor.invoke_save_native();
    if !ctx.expect(
        harness_support::solve_entries().write_time == entries.write_time + 3,
        "three-waiting",
        "the export or the save did not ask for a solve of the edited design",
    ) || !wait_for_worker_panic(ctx, &fault) {
        return;
    }
    ctx.expect(
        harness_support::write_solve_answers() == answers && told.borrow().is_empty(),
        "no-early-solve-answer",
        "the worker answered a caller on the window thread before release",
    );
    harness_support::release_window_state();

    ctx.expect(
        harness_support::closing_notices_told() == notices + 3,
        "each-told",
        format!(
            "{} of 3 waiting callers were told",
            harness_support::closing_notices_told() - notices
        ),
    );
    ctx.expect(
        !editor.get_write_confirm_open(),
        "save-told",
        "the closed window asked a question",
    );
    for sentence in [
        "Save was not finished because the window was closed. Nothing was written.",
        "Export was not finished because the window was closed. Nothing was written.",
    ] {
        ctx.expect_message(mark, "error", sentence);
    }
    // The worker's own answer, which nobody waits for any more.
    if !ctx.wait_for("the worker's own answer arrives", WORKER, || {
        harness_support::write_solve_answers() == answers + 1
    }) {
        return;
    }
    ctx.expect(
        *told.borrow() == ["The window was closed before the solve finished."]
            && harness_support::closing_notices_told() == notices + 3,
        "told-once",
        format!("the first caller heard {:?}", told.borrow()),
    );
    ctx.expect(
        fs::read(&path).is_ok_and(|after| after == saved_bytes),
        "nothing-written",
        "the closed window's save changed the file",
    );
    ctx.check_health("window released while saves waited");
}

/// The worker must actually reach the panic before close can cancel its queued request.
/// Process health consumes only the expected panic, reports others, and does not pump the UI.
fn wait_for_worker_panic(ctx: &mut Ctx<'_>, fault: &ArmedFault) -> bool {
    let start = Instant::now();
    loop {
        if !ctx.check_process("waiting for the write-time solver panic") {
            return false;
        }
        if fault.reached() {
            return true;
        }
        if start.elapsed() >= WORKER {
            return ctx.expect(false, "solve-worker-panicked", "the write-time worker did not panic");
        }
        thread::sleep(Duration::from_millis(5));
    }
}
