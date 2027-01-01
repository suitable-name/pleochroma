//! Queue one measured tilt video and observe the copy dialog's three distinct outcomes.

use super::super::editor::{Card, template_design};
use crate::support::{Ctx, app::pump, reach};
use pleochroma_cut::{JobCopyModel, MainWindow, RenderJobsModel, TiltModel, TiltVideoExportModel, harness_support};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{collections::BTreeSet, time::Duration};

const CURVES: Duration = Duration::from_secs(120);
const QUEUE: Duration = Duration::from_secs(60);
const COPY: Duration = Duration::from_secs(90);
const SHOW: Duration = Duration::from_secs(10);

pub(super) fn queue_video(ui: &MainWindow) -> Result<i32, String> {
    let dir = std::env::current_dir()
        .map_err(|why| format!("the output folder could not be located: {why}"))?
        .join("harness_queue_exports");
    std::fs::create_dir_all(&dir)
        .map_err(|why| format!("the output folder could not be created: {why}"))?;
    let video = ui.global::<TiltVideoExportModel>();
    video.set_start_angle_deg(-90);
    video.set_end_angle_deg(90);
    video.set_step_text("5".into());
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    let queued = (|| {
        reach("current tilt curves for the source video", CURVES, || {
            tilt.get_graph_brilliance_extra_axes().row_count() > 0
                && !tilt.get_extra_axes_loading()
                && !tilt.get_curves_stale()
        })
        .map_err(|why| format!(
            "{why}; axes {}, loading {}, stale {}",
            tilt.get_graph_brilliance_extra_axes().row_count(),
            tilt.get_extra_axes_loading(),
            tilt.get_curves_stale(),
        ))?;
        harness_support::queue_picker_path(dir.clone());
        harness_support::queue_picker_path(dir);
        add_source_video(ui)
    })();
    harness_support::clear_picker_answers();
    tilt.set_dialog_open(false);
    pump(200);
    queued
}

fn add_source_video(ui: &MainWindow) -> Result<i32, String> {
    let jobs = ui.global::<RenderJobsModel>();
    let video = ui.global::<TiltVideoExportModel>();
    let old: BTreeSet<_> = jobs.get_rows().iter().map(|row| row.id).collect();
    let mut added = None;
    jobs.invoke_add_tilt_video_job(0);
    reach("the new tilt video row", QUEUE, || {
        added = jobs.get_rows().iter().find(|row| {
            !old.contains(&row.id) && row.kind_text.starts_with("Tilt Video")
        });
        added.is_some() || video.get_has_error()
    })
    .and_then(|()| added.map(|row| row.id).ok_or_else(|| "the tilt video was refused".to_owned()))
    .map_err(|why| format!(
        "{why}; status {:?}, queue rows {}, picker answers {}",
        video.get_status_message(), jobs.get_rows().row_count(),
        harness_support::pending_picker_answers(),
    ))
}

fn observation(ui: &MainWindow) -> String {
    let copy = ui.global::<JobCopyModel>();
    format!(
        "copy row {}, open {}, busy {}, stage {:?}, message {:?}, choices {}, queue rows {}",
        copy.get_job_id(), copy.get_open(), copy.get_busy(), copy.get_busy_text(), copy.get_message(),
        copy.get_choices().row_count(), ui.global::<RenderJobsModel>().get_rows().row_count(),
    )
}

fn open_video_copy(ui: &MainWindow, id: i32) -> Result<Vec<SharedString>, String> {
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    if copy.get_open() || copy.get_busy() {
        return Err(format!("a previous copy dialog still owns the run; {}", observation(ui)));
    }
    jobs.set_panel_open(true);
    pump(200);
    jobs.invoke_open_copy_dialog(id);
    let mut names = Vec::new();
    reach("the source copy dialog with two other materials", SHOW, || {
        if !copy.get_open() || copy.get_job_id() != id || copy.get_busy() {
            return false;
        }
        let source = copy.get_source_material();
        names = copy.get_choices().iter().map(|row| row.name)
            .filter(|name| *name != source).take(2).collect();
        names.len() == 2 && names[0] != names[1]
    })
    .map_err(|why| format!("{why}; {}", observation(ui)))?;
    Ok(names)
}

fn await_copy(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    check: &str,
    what: &str,
    bound: Duration,
    condition: impl FnMut() -> bool,
) -> bool {
    match reach(what, bound, condition) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, check, format!("{why}; {}", observation(ui))),
    }
}

pub(super) fn video_copy_exits_report_what_stays_in_the_queue(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    // Printed values require real tilt curves for each material.
    ui.global::<TiltVideoExportModel>().set_show_values(true);
    let id = match queue_video(&ui) {
        Ok(id) => id,
        Err(why) => {
            ctx.expect(false, "video-job", why);
            return;
        }
    };
    if stop_keeps_the_current_copy(ctx, &ui, id) && two_video_copies_show_together(ctx, &ui, id) {
        refused_video_copy_names_the_queue(ctx, &ui, id);
    }
}

fn stop_keeps_the_current_copy(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    let names = match open_video_copy(ui, id) {
        Ok(names) => names,
        Err(why) => return ctx.expect(false, "video-copy-targets", why),
    };
    let first_suffix = format!(" · {}", names[0]);
    let ids: BTreeSet<_> = jobs.get_rows().iter().map(|row| row.id).collect();
    let mark = harness_support::message_mark();
    let measuring = harness_support::VIDEO_COPY_MEASURES.block();
    copy.invoke_copy(ModelRc::new(VecModel::from(names)));
    if !ctx.expect(copy.get_busy(), "copies-are-measured", observation(ui))
        || !await_copy(ctx, ui, "first-copy-measures", "the first copy reaches curve measurement", COPY,
                       || measuring.waiting() == 1)
    {
        return false;
    }
    copy.invoke_cancel();
    let stopping = ctx.expect(
        copy.get_busy_text().as_str() == "Stopping after this copy...",
        "stop-says-it-is-stopping",
        observation(ui),
    );
    drop(measuring);
    if !await_copy(ctx, ui, "stop-closes-the-dialog", "the dialog closes after Stop", COPY,
                   || !copy.get_open() && !copy.get_busy())
        || !await_copy(ctx, ui, "stop-lists-one-copy", "the measured copy is listed", SHOW,
                       || jobs.get_rows().iter().any(|row| !ids.contains(&row.id)))
    {
        return false;
    }
    let rows = jobs.get_rows();
    let made: Vec<_> = rows.iter().filter(|row| !ids.contains(&row.id)).collect();
    let retained = ctx.expect(
        rows.row_count() == ids.len() + 1
            && matches!(made.as_slice(), [row] if row.label.ends_with(first_suffix.as_str())),
        "stop-keeps-the-measured-copy",
        format!("expected one new label ending in {first_suffix:?}, found {made:?}"),
    );
    let said = harness_support::messages_since(mark);
    let told = ctx.expect(
        said.iter().any(|message| message.text
            == "1 of 2 copies were made and stay in the queue; the others were not made."),
        "stop-toast-names-the-queue",
        format!("the messages after Stop read {said:?}"),
    );
    stopping && retained && told
}

fn two_video_copies_show_together(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    let names = match open_video_copy(ui, id) {
        Ok(names) => names,
        Err(why) => return ctx.expect(false, "video-copy-pair", why),
    };
    let rows = jobs.get_rows().row_count();
    let mut between = false;
    let mut visible_rows = || {
        let now = jobs.get_rows().row_count();
        between |= now != rows && now != rows + 2;
        now
    };
    copy.invoke_copy(ModelRc::new(VecModel::from(names)));
    if !await_copy(ctx, ui, "video-copy-pair-closes", "the two-copy dialog closes", COPY, || {
        visible_rows();
        !copy.get_open() && !copy.get_busy()
    }) || !await_copy(ctx, ui, "video-copy-pair-lists", "both copies are listed", SHOW, || {
        visible_rows() != rows
    }) {
        return false;
    }
    pump(300);
    ctx.expect(
        !between && jobs.get_rows().row_count() == rows + 2,
        "copies-show-together",
        format!("expected the queue to move from {rows} to {} together; stepped through other counts: {between}; {}",
                rows + 2, observation(ui)),
    )
}

fn refused_video_copy_names_the_queue(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) {
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    let names = match open_video_copy(ui, id) {
        Ok(names) => names,
        Err(why) => {
            ctx.expect(false, "video-copy-reopens", why);
            return;
        }
    };
    let rows = jobs.get_rows().row_count();
    let refused = ModelRc::new(VecModel::from(vec![
        names[0].clone(),
        SharedString::from("No Such Material"),
    ]));
    copy.invoke_toggle(names[0].clone());
    copy.invoke_copy(refused);
    if !await_copy(ctx, ui, "video-copy-refusal-lands", "the refused copy explains its outcome", COPY,
                   || !copy.get_busy() && !copy.get_message().is_empty())
        || !await_copy(ctx, ui, "video-copy-refusal-lists", "the first copy is listed", SHOW,
                       || jobs.get_rows().row_count() > rows)
    {
        return;
    }
    pump(300);
    // The made copy lost its tick, so a second press queues it no second time.
    if !ctx.expect(
        !copy.get_picked().iter().any(|name| name == names[0]),
        "made-copy-is-unticked",
        format!("the copied material is still ticked; {}", observation(ui)),
    ) {
        return;
    }
    copy.invoke_copy(copy.get_picked());
    pump(300);
    ctx.expect(
        copy.get_open() && copy.get_message().contains("1 of 2 copies were made and stay in the queue"),
        "refusal-names-the-queue",
        observation(ui),
    );
    ctx.expect(
        jobs.get_rows().row_count() == rows + 1,
        "refusal-keeps-the-first-copy",
        format!("expected exactly one more row than {rows}; {}", observation(ui)),
    );
    copy.invoke_cancel();
    pump(200);
    ctx.expect(!copy.get_open(), "refusal-cancel-closes", observation(ui));
    jobs.set_panel_open(false);
    pump(200);
}
