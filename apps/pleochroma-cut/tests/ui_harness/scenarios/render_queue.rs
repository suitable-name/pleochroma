//! Scenario: the render queue goes on while a change of the design waits.
//!
//! - `the_queue_goes_on_while_a_handle_is_dragged`: a job ends while a change of the Stone tab
//!   is held back by a drag of the crystal axis. The next job starts, and the change waits for
//!   the drag to end.
//! - `the_jobs_window_answers_while_the_library_is_held`: the buttons of the Render Jobs
//!   window return while another thread holds the library.
//! - `add_to_queue_works_while_the_library_is_held`: Add to Queue returns while the library is
//!   held, a second click is refused and Cancel does not stop a write that has started.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
    vault_held_save::event_loop_marker,
};
use crate::support::{Ctx, app::pump, reach};
use pleochroma_cut::{
    CrystalAxisModel, EditorModel, ExportModel, MainWindow, RenderJobsModel, SettingsModel,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::{collections::BTreeSet, time::Duration};

/// How long a queue change or the two pictures are waited for.
const SOON: Duration = Duration::from_secs(60);

/// Several real local sample batches, so a held still can stop at an interior progress tick.
pub(in crate::scenarios) const HELD_STILL_SAMPLES: i32 = 8;

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_queue_goes_on_while_a_handle_is_dragged",
            seed: existing_install,
            run: the_queue_goes_on_while_a_handle_is_dragged,
        },
        Scenario {
            name: "the_jobs_window_answers_while_the_library_is_held",
            seed: existing_install,
            run: the_jobs_window_answers_while_the_library_is_held,
        },
        Scenario {
            name: "add_to_queue_works_while_the_library_is_held",
            seed: existing_install,
            run: add_to_queue_works_while_the_library_is_held,
        },
    ]
}

/// The queue scenarios exercise local scheduling and output, so use the real CPU backend.
pub(in crate::scenarios) fn use_cpu_for_queue_fixture(ui: &MainWindow) {
    let settings = ui.global::<SettingsModel>();
    settings.set_local_compute_target_index(0);
    settings.invoke_local_compute_target_changed(0);
}

/// Queues `count` stills of 16 x 16 pixels, Local Only. Returns whether all rows exist.
fn queue_stills(ctx: &mut Ctx<'_>, ui: &MainWindow, count: usize) -> bool {
    let folder = ctx.scratch_file("queue-goes-on");
    if !ctx.expect(
        std::fs::create_dir_all(&folder).is_ok(),
        "queue-folder",
        "no output folder could be made",
    ) {
        return false;
    }
    harness_support::queue_picker_path(folder.clone());
    harness_support::queue_picker_path(folder);
    let jobs = ui.global::<RenderJobsModel>();
    for wanted in 1..=count {
        jobs.invoke_add_still_jobs(16, 16, HELD_STILL_SAMPLES, 0, 0, 4);
        if !ctx.wait_for("a still job is queued", SOON, || {
            jobs.get_rows().row_count() >= wanted
        }) {
            return false;
        }
    }
    harness_support::clear_picker_answers();
    true
}

/// Queues one 32 x 32 still of the open design, which nothing starts, and returns the new job's
/// id. The app asks for an export folder with a file dialog: the answer is queued first.
pub(super) fn queue_small_still(ctx: &mut Ctx<'_>, limit: Duration) -> Option<i32> {
    let folder = ctx.scratch_file("small-still");
    if !ctx.expect(
        std::fs::create_dir_all(&folder).is_ok(),
        "queue-folder",
        "no output folder could be made",
    ) {
        return None;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let previous: BTreeSet<i32> = jobs.get_rows().iter().map(|row| row.id).collect();
    let added = || {
        jobs.get_rows()
            .iter()
            .map(|row| row.id)
            .find(|id| !previous.contains(id))
    };
    harness_support::queue_picker_path(folder);
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    let queued = ctx.wait_for("a still job is queued", limit, || added().is_some());
    harness_support::clear_picker_answers();
    if queued { added() } else { None }
}

fn the_jobs_window_answers_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) || !queue_stills(ctx, &ui, 3) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        ctx.expect(false, "queue-row", "no job is listed");
        return;
    };
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the library could not be held");
        return;
    };
    jobs.invoke_refresh();
    jobs.invoke_move_job(id, 1);
    jobs.invoke_move_job(id, 1);
    jobs.invoke_cancel_job(id);
    let mark = harness_support::message_mark();
    jobs.invoke_set_waiting_compute(0);
    jobs.invoke_clear_finished();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "queue-buttons-wait",
        "a button of the Render Jobs window waited for the library",
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    drop(hold);
    // Clear Finished takes the rows as they were at its press, when the job still waited, so
    // it is pressed once more on the cancelled one.
    if !ctx.wait_for("the job is cancelled", SOON, || {
        jobs.get_rows()
            .iter()
            .any(|row| row.id == id && row.state_word == "cancelled")
    }) {
        return;
    }
    jobs.invoke_clear_finished();
    if !ctx.wait_for("the cancelled job is gone", SOON, || {
        jobs.get_rows().iter().all(|row| row.id != id)
    }) {
        return;
    }
    let rows = jobs.get_rows();
    ctx.expect(
        rows.row_count() == 2 && rows.iter().all(|row| row.compute_label == "Local Only"),
        "other-jobs-local",
        "the two other jobs are not Local Only",
    );
    let expected = "2 jobs set to Local Only; 1 job changed meanwhile.";
    let messages = harness_support::messages_since(mark);
    let problems: Vec<_> = messages
        .iter()
        .filter(|message| matches!(message.kind.as_str(), "warning" | "error"))
        .collect();
    if ctx.expect(
        matches!(problems.as_slice(), [message] if message.kind == "warning" && message.text == expected),
        "bulk-compute-reports-the-stale-job-once",
        format!("messages after pressing Compute: {messages:?}"),
    ) {
        ctx.expect_message(mark, "warning", expected);
    }
}

fn add_to_queue_works_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    let folder = ctx.scratch_file("add-while-held");
    if !ctx.expect(
        std::fs::create_dir_all(&folder).is_ok(),
        "queue-folder",
        "no output folder could be made",
    ) {
        return;
    }
    harness_support::queue_picker_path(folder.clone());
    harness_support::queue_picker_path(folder);
    let jobs = ui.global::<RenderJobsModel>();
    let export = ui.global::<ExportModel>();
    let before = jobs.get_rows().row_count();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the library could not be held");
        return;
    };
    jobs.invoke_add_still_jobs(16, 16, 1, 0, 0, 4);
    let mark = harness_support::message_mark();
    jobs.invoke_add_still_jobs(16, 16, 1, 0, 0, 4);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter()
            .filter(|message| message.text.starts_with("The pictures are"))
            .count()
            == 1,
        "second-click-refused",
        format!("the second click said {said:?}"),
    );
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "add-waits",
        "Add to Queue waited for the library",
    );
    if !ctx.wait_for("the jobs are being written", SOON, || {
        export.get_preparing() == 3
    }) {
        return;
    }
    export.invoke_cancel_export();
    ctx.expect(
        export.get_preparing() == 3,
        "cancel-leaves-the-write",
        format!("after Cancel `preparing` is {}", export.get_preparing()),
    );
    drop(hold);
    if !ctx.wait_for("the job is listed", SOON, || {
        jobs.get_rows().row_count() > before
    }) {
        return;
    }
    harness_support::clear_picker_answers();
    ctx.expect(
        jobs.get_rows().row_count() == before + 1
            && export
                .get_status_message()
                .starts_with("Added 1 render job to the queue."),
        "one-job-added",
        format!(
            "{} rows, status {:?}",
            jobs.get_rows().row_count(),
            export.get_status_message()
        ),
    );
}

fn queue_observation(ui: &MainWindow) -> String {
    let jobs = ui.global::<RenderJobsModel>();
    let rows: Vec<_> = jobs
        .get_rows()
        .iter()
        .map(|row| (row.id, row.state_word, row.progress, row.progress_text, row.error_text))
        .collect();
    format!(
        "queue running {}, job running {}, test hold {}, local compute row {}, status {:?}; rows {rows:?}",
        jobs.get_queue_running(),
        jobs.get_job_running(),
        harness_support::render_jobs_held(),
        ui.global::<SettingsModel>().get_local_compute_target_index(),
        jobs.get_queue_status(),
    )
}

fn wait_for_queue_render(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    before_release: bool,
    mut reached: impl FnMut() -> bool,
) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    let mut matched = false;
    let waited = reach(label, SOON, || {
        matched = reached();
        matched || jobs.get_rows().iter().any(|row| {
            matches!(row.state_word.as_str(), "failed" | "cancelled" | "paused")
                || (before_release && row.state_word == "done")
        })
    });
    if matched {
        return true;
    }
    let observed = queue_observation(ui);
    match waited {
        Ok(()) => ctx.expect(false, "queue-render-outcome", format!("{label}: a row ended; {observed}")),
        Err(why) => ctx.expect(false, "timeout", format!("{why}; {observed}")),
    }
}

fn the_queue_goes_on_while_a_handle_is_dragged(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) || !queue_stills(ctx, &ui, 2) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    let axis = ui.global::<CrystalAxisModel>();

    use_cpu_for_queue_fixture(&ui);
    let hold = harness_support::hold_render_jobs();
    jobs.invoke_start_queue();
    if !wait_for_queue_render(ctx, &ui, "the first job is held after its first progress", true, || {
        jobs.get_rows()
            .row_data(0)
            .is_some_and(|row| row.state_word == "running" && row.progress > 0.0 && row.progress < 1.0)
    }) {
        return;
    }

    let before = harness_support::editor_design_dump();
    axis.set_dragging(true);
    settings.set_girdle_frosted(!settings.get_girdle_frosted());
    settings.invoke_stone_effects_edited();
    pump(400);
    ctx.expect(
        editor.get_live_effect_edit_pending(),
        "effect-waits",
        "the change of the Stone tab does not wait for the drag",
    );

    let mark = harness_support::message_mark();
    drop(hold);
    if !wait_for_queue_render(ctx, &ui, "both jobs are done", false, || {
        let rows = jobs.get_rows();
        rows.row_count() == 2 && rows.iter().all(|row| row.state_word == "done")
    }) {
        axis.set_dragging(false);
        return;
    }
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !said
            .iter()
            .any(|message| message.text.contains("Finish the active design edit")),
        "no-busy-message",
        format!("the app says {said:?}"),
    );
    ctx.expect(
        before.is_some() && harness_support::editor_design_dump() == before,
        "design-unchanged-while-dragged",
        "the queue applied the waiting change",
    );

    axis.set_dragging(false);
    if !ctx.wait_for("the waiting change is applied", SOON, || {
        !editor.get_live_effect_edit_pending() && harness_support::editor_design_dump() != before
    }) {
        return;
    }
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        harness_support::editor_design_dump() == before,
        "change-applied-once",
        "one Undo does not give back the design from before the change",
    );
}
