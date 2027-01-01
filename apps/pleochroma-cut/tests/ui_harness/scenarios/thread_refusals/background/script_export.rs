//! The refused start of the thread that writes the exported script folder.

use super::super::{CAUSE, Row, STEP_BOUND, run_row, toast_says};
use crate::support::Ctx;
use pleochroma_cut::{RenderJobsModel, ScriptExportPhase, harness_support};
use slint::{ComponentHandle, Model};
use std::path::Path;

/// Whether `base` holds a written script folder.
fn has_script_folder(base: &Path) -> bool {
    std::fs::read_dir(base).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("render-jobs-")
        })
    })
}

/// A refused export frees the section, says why, and the next try writes the folder.
pub(super) fn a_refused_script_export_can_be_repeated(ctx: &mut Ctx<'_>) {
    if !crate::scenarios::hdr_lighting::template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let output = ctx.scratch_file("refused-script-output");
    let base = ctx.scratch_file("refused-script");
    let made = std::fs::create_dir_all(&output).and_then(|()| std::fs::create_dir_all(&base));
    if let Err(error) = made {
        ctx.expect(false, "script-fixture", format!("Could not create the folders: {error}"));
        return;
    }
    harness_support::queue_picker_path(output);
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    if !ctx.wait_for("a small still job is queued", STEP_BOUND, || {
        jobs.get_rows().row_count() > 0 && jobs.get_script_job_count() > 0
    }) {
        return;
    }
    harness_support::clear_picker_answers();
    run_row(ctx, &Row {
        thread: "render-job-script",
        start: &|| {
            jobs.set_script_open(true);
            harness_support::queue_picker_path(base.clone());
            jobs.invoke_export_script();
        },
        told: &|| {
            toast_says(&ui, "The script could not be written")
                && ui.get_toast_message().contains(CAUSE)
        },
        free: &|| jobs.get_script_phase() == ScriptExportPhase::Idle,
        again: &|| !jobs.get_script_open() && has_script_folder(&base),
    });
    harness_support::clear_picker_answers();
}
