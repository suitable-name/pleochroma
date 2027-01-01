//! The refused starts of the threads that the two dialogs of a queued job ask.

use super::{CAUSE, Row, STEP_BOUND, run_row};
use crate::{
    scenarios::{
        Scenario, existing_install,
        hdr_lighting::{load_and_wait, template, write_map},
        render_queue::queue_small_still,
    },
    support::Ctx,
};
use pleochroma_cut::{JobCopyModel, JobEditModel, MainWindow, MessageModel, RenderJobsModel};
use slint::{ComponentHandle, Model};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_refused_copy_preview_is_told_and_the_next_tick_works",
            seed: existing_install,
            run: a_refused_copy_preview_is_told_and_the_next_tick_works,
        },
        Scenario {
            name: "a_refused_hdr_look_is_told_and_the_next_opening_looks",
            seed: existing_install,
            run: a_refused_hdr_look_is_told_and_the_next_opening_looks,
        },
        Scenario {
            name: "a_refused_duplicate_is_told_and_the_next_one_works",
            seed: existing_install,
            run: a_refused_duplicate_is_told_and_the_next_one_works,
        },
    ]
}

fn a_refused_copy_preview_is_told_and_the_next_tick_works(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let Some(id) = queue_small_still(ctx, STEP_BOUND) else {
        return;
    };
    let copy = ui.global::<JobCopyModel>();
    ui.global::<RenderJobsModel>().invoke_open_copy_dialog(id);
    if !ctx.wait_for("the copy dialog opens", STEP_BOUND, || copy.get_open()) {
        return;
    }
    let source = copy.get_source_material();
    let target = copy
        .get_choices()
        .iter()
        .map(|row| row.name)
        .find(|name| *name != source);
    let Some(target) = target else {
        ctx.expect(false, "copy-target", "no other material to copy to is offered");
        return;
    };
    run_row(ctx, &Row {
        thread: "job-copy-preview",
        // The second try takes the tick off first, so that it ticks anew.
        start: &|| {
            if copy.get_picked().row_count() > 0 {
                copy.invoke_toggle(target.clone());
            }
            copy.invoke_toggle(target.clone());
        },
        told: &|| {
            let message = copy.get_message();
            message.starts_with("The new names could not be worked out") && message.contains(CAUSE)
        },
        free: &|| !copy.get_busy() && copy.get_preview().row_count() == 0,
        again: &|| copy.get_preview().row_count() == 1 && copy.get_message().is_empty(),
    });
    copy.invoke_cancel();
}

fn a_refused_duplicate_is_told_and_the_next_one_works(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let Some(id) = queue_small_still(ctx, STEP_BOUND) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let message = ui.global::<MessageModel>();
    let before = jobs.get_rows().row_count();
    run_row(ctx, &Row {
        thread: "render-job-write",
        start: &|| jobs.invoke_duplicate_job(id),
        told: &|| {
            let text = message.get_text();
            text.starts_with("The job could not be duplicated") && text.contains(CAUSE)
        },
        free: &|| jobs.get_rows().row_count() == before,
        again: &|| jobs.get_rows().row_count() == before + 1,
    });
}

fn a_refused_hdr_look_is_told_and_the_next_opening_looks(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let Some(map) = write_map(ctx, "refused_job_map.hdr", 0x40) else {
        return;
    };
    if !load_and_wait(ctx, &ui, &map) {
        return;
    }
    let Some(id) = queue_small_still(ctx, STEP_BOUND) else {
        return;
    };
    // With the file gone, only a look that ran can say that the map is missing.
    let removed = std::fs::remove_file(map.text());
    if !ctx.expect(removed.is_ok(), "map-removed", format!("{removed:?}")) {
        return;
    }
    let edit = ui.global::<JobEditModel>();
    run_row(ctx, &Row {
        thread: "job-hdr-file",
        start: &|| {
            if edit.get_open() {
                edit.invoke_cancel();
            }
            ui.global::<RenderJobsModel>().invoke_edit_job(id);
        },
        told: &|| {
            let message = edit.get_message();
            message.starts_with("The HDR map could not be checked") && message.contains(CAUSE)
        },
        free: &|| edit.get_open() && !edit.get_hdr_missing(),
        again: &|| edit.get_hdr_missing(),
    });
    edit.invoke_cancel();
}
