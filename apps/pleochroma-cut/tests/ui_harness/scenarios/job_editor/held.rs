//! Scenarios: the dialogs of a queued job and their writes while another thread holds the
//! design library, two duplicates of one job, and the second press a long video asks for.

use super::{SOON, open_edit, open_video_edit, two_queued_jobs};
use crate::{
    scenarios::{Scenario, existing_install, vault_held_save::event_loop_marker, video_options},
    support::{Ctx, app::pump},
};
use pleochroma_cut::{
    JobCopyModel, JobEditModel, MainWindow, RenderJobsModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_vault::{db::sqlite::Database, model::render_job::RenderJobMeta};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long the library is held at most.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_job_dialogs_open_while_the_library_is_held",
            seed: existing_install,
            run: the_job_dialogs_open_while_the_library_is_held,
        },
        Scenario {
            name: "a_save_waits_for_the_library_and_the_window_does_not",
            seed: existing_install,
            run: a_save_waits_for_the_library_and_the_window_does_not,
        },
        Scenario {
            name: "two_duplicates_get_two_files",
            seed: existing_install,
            run: two_duplicates_get_two_files,
        },
        Scenario {
            name: "a_long_video_is_confirmed_before_it_is_saved",
            seed: existing_install,
            run: a_long_video_is_confirmed_before_it_is_saved,
        },
    ]
}

/// The stored job rows, read over a second connection to the app's library.
fn stored_jobs() -> Vec<RenderJobMeta> {
    Database::new(harness_support::database_path().to_str())
        .ok()
        .and_then(|library| library.list_render_jobs().ok())
        .unwrap_or_default()
}

/// The first row's job.
fn first_job(ui: &MainWindow) -> Option<i32> {
    let rows = ui.global::<RenderJobsModel>().get_rows();
    rows.row_data(0).map(|row| row.id)
}

/// Expects a free window thread while the library is held: an event is handled and no blocking
/// work was done on it.
fn expect_free_window(ctx: &mut Ctx<'_>, check: &str, still_held: bool) {
    let marker = event_loop_marker(ctx);
    ctx.expect(marker && still_held, check, "the window waited for the library");
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
}

fn the_job_dialogs_open_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let copy = ui.global::<JobCopyModel>();
    let Some(id) = first_job(&ui) else {
        return;
    };
    let before = jobs.get_rows().row_count();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the library could not be held");
        return;
    };
    jobs.invoke_edit_job(id);
    jobs.invoke_open_copy_dialog(id);
    // A read uses a connection of its own, so both dialogs open while the library is held.
    ctx.wait_for("the job editor and the copy dialog open", SOON, || {
        edit.get_open() && copy.get_open()
    });
    // The duplicate's write waits for the library on its own thread.
    jobs.invoke_duplicate_job(id);
    expect_free_window(ctx, "job-dialogs-wait", hold.still_held());
    drop(hold);
    ctx.wait_for("the duplicate is listed", SOON, || {
        jobs.get_rows().row_count() == before + 1
    });
    edit.invoke_cancel();
    copy.invoke_cancel();
    jobs.set_panel_open(false);
}

fn a_save_waits_for_the_library_and_the_window_does_not(ctx: &mut Ctx<'_>) {
    const LABEL: &str = "Saved While Held";
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let edit = ui.global::<JobEditModel>();
    let Some(id) = first_job(&ui) else {
        return;
    };
    if !open_edit(ctx, id) {
        return;
    }
    edit.set_label(LABEL.into());
    edit.invoke_edited();
    let mark = harness_support::message_mark();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the library could not be held");
        return;
    };
    edit.invoke_save(false);
    edit.invoke_save(false);
    expect_free_window(ctx, "job-save-waits", hold.still_held());
    ctx.expect(
        edit.get_open() && !edit.get_can_save() && !edit.get_can_save_as_new(),
        "saving-dialog-stays",
        "the dialog closed or offers a second save",
    );
    // Closing the dialog does not take the save back, and its result is still told.
    edit.invoke_cancel();
    ctx.expect(!edit.get_open(), "saving-dialog-closes", "Cancel did not close it");
    drop(hold);
    let saved = format!("Job {id} saved.");
    if !ctx.wait_for("the save is told", SOON, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.contains(&saved))
    }) {
        return;
    }
    pump(300);
    let said = harness_support::messages_since(mark);
    let times = said.iter().filter(|message| message.text.contains(&saved));
    ctx.expect(
        times.count() == 1,
        "saved-said-once",
        format!("the app says {said:?}"),
    );
    let label = stored_jobs()
        .into_iter()
        .find(|meta| meta.job_id == i64::from(id))
        .map(|meta| meta.label);
    ctx.expect(
        label.as_deref() == Some(LABEL),
        "save-written",
        format!("the row's label is {label:?}"),
    );
    ui.global::<RenderJobsModel>().set_panel_open(false);
}

fn two_duplicates_get_two_files(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let Some(id) = first_job(&ui) else {
        return;
    };
    let before: Vec<i64> = stored_jobs().iter().map(|meta| meta.job_id).collect();
    let rows = jobs.get_rows().row_count();
    jobs.invoke_duplicate_job(id);
    jobs.invoke_duplicate_job(id);
    if !ctx.wait_for("both duplicates are listed", SOON, || {
        jobs.get_rows().row_count() == rows + 2
    }) {
        return;
    }
    let stored = stored_jobs();
    let added: Vec<&str> = stored
        .iter()
        .filter(|meta| !before.contains(&meta.job_id))
        .map(|meta| meta.output_path.as_str())
        .collect();
    ctx.expect(
        matches!(added[..], [first, second] if first != second),
        "two-files",
        format!("the duplicates write to {added:?}"),
    );
    jobs.set_panel_open(false);
}

fn review_job_video_options(ctx: &mut Ctx<'_>, edit: &JobEditModel<'_>) -> bool {
    if !ctx.expect(
        edit.get_is_video() && !edit.get_can_save(),
        "video-options-initial",
        "the Edit Job dialog does not have a clean video draft",
    ) {
        return false;
    }
    let options: [(Control<'_>, &dyn Fn() -> bool, bool); 3] = [
        (
            Control::named("Tilt Brilliance")
                .role(AccessibleRole::Button)
                .inside_component("JobVideoSweep"),
            &|| edit.get_overlay_tilt_brilliance(),
            true,
        ),
        (
            Control::named("Angle")
                .role(AccessibleRole::Button)
                .inside_component("JobVideoSweep"),
            &|| edit.get_overlay_angle(),
            true,
        ),
        (
            Control::named("Keep PNG Frames After Muxing")
                .role(AccessibleRole::Checkbox)
                .inside_component("JobVideoFormat"),
            &|| edit.get_keep_frames(),
            false,
        ),
    ];
    let mut valid = true;
    for (control, read, needs_curves) in options {
        valid &= video_options::round_trip(ctx, "JobEditDialog", control, read, |changed| {
            let saving = edit.get_can_save();
            let measuring = edit.get_measuring_curves();
            // The overlay edit can be dirty while Save is blocked on the measured curves.
            // Restoring this clean draft must clear both the edit and its save blocker.
            let linked = match (changed, measuring) {
                (true, true) => needs_curves && !saving,
                (true, false) => saving,
                (false, _) => !saving && !measuring,
            };
            edit.get_open() && !edit.get_refused() && linked
        });
    }
    valid
}

fn a_long_video_is_confirmed_before_it_is_saved(ctx: &mut Ctx<'_>) {
    const CONFIRMED: &str =
        "Confirmed for 3601 frames: press Save Changes again to save these settings.";
    if !open_video_edit(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let edit = ui.global::<JobEditModel>();
    if !review_job_video_options(ctx, &edit) {
        return;
    }
    edit.set_step_text("0.05".into());
    edit.invoke_edited();
    edit.invoke_save(false);
    ctx.expect(
        edit.get_open() && edit.get_long_run_note() == CONFIRMED,
        "first-press-confirms",
        format!("the dialog says {:?}", edit.get_long_run_note()),
    );
    edit.invoke_save(true);
    ctx.expect(
        edit.get_open(),
        "other-action-confirms",
        "Save as New Job saved on its first press",
    );
    edit.invoke_save(false);
    ctx.expect(
        edit.get_open(),
        "confirmed-again",
        "Save Changes saved without its own confirmation",
    );
    edit.invoke_save(false);
    if !ctx.wait_for("the long video is saved", SOON, || !edit.get_open()) {
        return;
    }
    let stored = stored_jobs();
    let frames: Vec<u32> = stored.iter().map(|meta| meta.frames_total).collect();
    ctx.expect(
        frames == [3601],
        "long-video-stored",
        format!("the stored frame counts are {frames:?}"),
    );
    ui.global::<RenderJobsModel>().set_panel_open(false);
}
