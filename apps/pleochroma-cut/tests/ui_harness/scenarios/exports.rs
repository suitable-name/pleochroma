//! Scenarios: charts, exports and running jobs follow their visible inputs.
//!
//! - `an_offer_never_replaces_a_running_batch_dialog`: a Library regeneration offered while
//!   a tilt-curve batch runs leaves the running dialog (and its Cancel) in place.
//! - `the_question_fills_in_when_the_count_lands`: a Library regeneration opens its question at
//!   once and fills it when the library has been listed and counted.
//! - `a_refused_export_start_leaves_nothing_held`: Start Export whose worker thread is
//!   refused ends once, says why and holds nothing; the next start writes its picture.
//! - `a_start_button_shows_the_sentence`: while an export runs the Export dialog's start button
//!   is off and gives the sentence of the refusal.

mod offer_count;
mod script_export;
mod tilt_chart;
mod tilt_video;

pub(super) use tilt_chart::{chart_rect, hover_plot};

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::{select_render_view, select_top_tab},
    still_export::{pictures_written, small_still_cpu_seed, still_export_observation},
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    effects::Credit,
    library_designs,
};
use pleochroma_cut::{
    BatchModel, ExportModel, ExportRunModel, JobCopyModel, LibraryModel, MainWindow,
    RenderJobsModel, SolidPreviewModel, TiltVideoExportModel, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file and of its topic files.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = tilt_video::scenarios();
    all.extend([
        Scenario {
            name: "an_offer_never_replaces_a_running_batch_dialog",
            seed: existing_install,
            run: offer_never_replaces_a_running_batch_dialog,
        },
        Scenario {
            name: "status_pill_follows_the_export_that_holds_the_live_view",
            seed: existing_install,
            run: status_pill_follows_the_export,
        },
        Scenario {
            name: "copy_dialog_ticks_stay_while_copies_run",
            seed: existing_install,
            run: copy_dialog_ticks_stay_while_copies_run,
        },
    ]);
    all.extend(tilt_chart::scenarios());
    all.extend([
        Scenario {
            name: "a_refused_export_start_leaves_nothing_held",
            seed: small_still_cpu_seed,
            run: refused_export_start_leaves_nothing_held,
        },
        Scenario {
            name: "a_start_button_shows_the_sentence",
            seed: existing_install,
            run: start_button_shows_the_sentence,
        },
    ]);
    all.extend(offer_count::scenarios());
    all.extend(script_export::scenarios());
    all
}

/// How many PNG files `folder` holds.
fn png_count(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "png"))
            .count()
    })
}

/// While an export runs the Export dialog's start button is off and gives the sentence of the
/// refusal. Fails when the sentence is not handed to the window.
fn start_button_shows_the_sentence(ctx: &mut Ctx<'_>) {
    select_top_tab(ctx, 0);
    select_render_view(ctx.app, 0);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    export.set_is_open(true);
    pump(500);
    // A tilt video: a running still export takes the start button out of its own dialog.
    let video = ui.global::<TiltVideoExportModel>();
    video.set_is_exporting(true);
    pump(250);
    let sentence = ui.global::<ExportRunModel>().get_busy_hint().to_string();
    let (enabled, description) = ctx
        .app
        .main_view()
        .by_label("Start Export")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button))
        .map_or((None, String::new()), |button| {
            (
                button.accessible_enabled(),
                button
                    .accessible_description()
                    .map_or_default(String::from),
            )
        });
    ctx.expect(
        enabled == Some(false),
        "start-off",
        format!("while an export runs Start Export is enabled: {enabled:?}"),
    );
    ctx.expect(
        !sentence.is_empty() && description.contains(&sentence),
        "start-says-why",
        format!("Start Export is described as {description:?}, the sentence is {sentence:?}"),
    );
    video.set_is_exporting(false);
    export.set_is_open(false);
    pump(300);
}

/// Start Export with the worker thread refused ends once, says why,
/// leaves nothing held, and the next start writes its picture. Fails when the live-view hold
/// or the running flag stays set after the refusal, or when the export's thread cannot be
/// refused at all (the picture is written instead).
fn refused_export_start_leaves_nothing_held(ctx: &mut Ctx<'_>) {
    const REFUSED: &str = "The export failed. The export could not start: the worker thread \
                           could not be created (refused by the UI harness).";
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    let run = ui.global::<ExportRunModel>();
    let folder = ctx.scratch_file("refused-export-start");
    let prepared = std::fs::create_dir_all(&folder).is_ok();
    if !ctx.expect(
        prepared,
        "export-folder",
        "the export folder could not be created",
    ) {
        return;
    }
    let idle = harness_support::live_view_holds();
    ctx.expect(
        idle == Some(0),
        "idle-holds",
        format!("the idle window holds the live view {idle:?} times"),
    );
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(folder.clone());
    let mark = harness_support::message_mark();
    let _fault = harness_support::refuse_next_thread("export-worker");
    // What the Start Export button calls: 32 x 32, 1 sample, sRGB, Local, 4 bounces.
    export.invoke_start_export(32, 32, 1, 0, 0, 4);
    let ended = wait_until(Duration::from_secs(60), || {
        !export.get_is_exporting() && export.get_has_error()
    });
    pump(300);
    let status = export.get_status_message().to_string();
    let refused = ctx.expect(
        ended && status == REFUSED,
        "refusal-told",
        still_export_observation(&ui),
    );
    let toast = ui.get_toast_message().to_string();
    ctx.expect(
        harness_support::messages_since(mark).len() == 1
            && ui.get_toast_type() == "error"
            && toast == REFUSED,
        "one-completion",
        format!(
            "{} toast(s) followed the refused start, the last one {toast:?}",
            harness_support::messages_since(mark).len()
        ),
    );
    let holds = harness_support::live_view_holds();
    ctx.expect(
        holds == Some(0) && !run.get_live_view_paused() && !run.get_running(),
        "nothing-held",
        format!(
            "after the refused start: {holds:?} hold(s), paused {}, running {}",
            run.get_live_view_paused(),
            run.get_running()
        ),
    );
    ctx.expect(
        png_count(&folder) == 0,
        "refused-writes-nothing",
        "the refused export wrote a picture",
    );
    if !refused || !ctx.expect_message(mark, "error", REFUSED) {
        return;
    }

    let credit = Credit::callback("ExportModel.start_export");
    export.invoke_start_export(32, 32, 1, 0, 0, 4);
    let succeeded = pictures_written(ctx, &ui, &folder, "the start after refusal writes its picture", 1);
    credit.judge(succeeded);
    let holds = harness_support::live_view_holds();
    ctx.expect(
        holds == Some(0) && !run.get_running(),
        "nothing-held-after-success",
        format!("after the second export: {holds:?} hold(s)"),
    );
    harness_support::clear_picker_answers();
}

/// With a tilt-curve batch running, the Library menu's regeneration
/// does not open its confirm step over the running dialog. The route is first shown to open the
/// confirm step when nothing runs.
fn offer_never_replaces_a_running_batch_dialog(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ctx.wait_for("startup-offer-delivered", Duration::from_secs(20), || {
        !harness_support::startup_preview_scan_pending()
    });
    pump(300);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    let library = ui.global::<LibraryModel>();
    // The start offers the missing previews of the stored designs: decline it.
    if batch.get_preview_confirming() || batch.get_preview_visible() {
        batch.invoke_preview_dismiss_offer();
        pump(200);
    }
    library.invoke_regenerate_all_tilt_curves();
    pump(500);
    if !ctx.expect(
        batch.get_tilt_confirming(),
        "offer-opens-when-idle",
        "with nothing running the regeneration opened no confirm step",
    ) {
        return;
    }
    batch.invoke_tilt_dismiss_offer();
    pump(200);
    let held = harness_support::hold_long_job(&ui, LongJob::TiltBatch);
    batch.set_tilt_visible(true);
    pump(200);
    library.invoke_regenerate_all_tilt_curves();
    pump(500);
    ctx.expect(
        !batch.get_tilt_confirming(),
        "running-dialog-kept",
        "a regeneration offer replaced the running tilt-curve dialog with a confirm step",
    );
    drop(held);
    batch.set_tilt_visible(false);
    pump(200);
}

/// The state the live view's status pill announces (its button's label), if the pill shows.
fn pill_state(app: &HarnessApp) -> Option<String> {
    const STATES: [&str; 4] = ["Live", "Exporting", "Paused", "Paused (Batch)"];
    app.main_view().elements().into_iter().find_map(|e| {
        let label = e.accessible_label()?.to_string();
        (e.accessible_role() == Some(AccessibleRole::Button) && STATES.contains(&label.as_str()))
            .then_some(label)
    })
}

/// A still export that leaves the live view running (a remote-only
/// target, `live_view_paused` false) does not turn the status pill into "Exporting"; one that
/// holds the live view does. Fails when any running export does.
fn status_pill_follows_the_export(ctx: &mut Ctx<'_>) {
    // The pill shows on the Design place in the path-traced view, in a window wide enough for it:
    // a design, the 3D tab, view mode 1. If it is not there the scenario fails, it does not skip.
    ctx.app.set_size(1400, 1100);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    pump(100);
    super::main_window::select_top_tab_model(ctx.app, 0);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    let Some(idle) = pill_state(ctx.app) else {
        ctx.expect(
            false,
            "pill-shown",
            "the status pill is not shown in the path-traced view",
        );
        return;
    };
    ctx.expect(
        idle == "Live",
        "idle-pill",
        format!("the idle pill reads {idle:?}"),
    );
    ui.global::<ExportModel>().set_is_exporting(true);
    ui.global::<ExportRunModel>().set_live_view_paused(false);
    pump(250);
    let remote = pill_state(ctx.app);
    ctx.expect(
        remote.as_deref() == Some("Live"),
        "remote-export-keeps-live",
        format!("a remote-only export changed the pill to {remote:?}"),
    );
    ui.global::<ExportRunModel>().set_live_view_paused(true);
    pump(250);
    let local = pill_state(ctx.app);
    ctx.expect(
        local.as_deref() == Some("Exporting"),
        "local-export-holds-live",
        format!("an export that holds the live view left the pill at {local:?}"),
    );
    ui.global::<ExportModel>().set_is_exporting(false);
    ui.global::<ExportRunModel>().set_live_view_paused(false);
    pump(200);
}

/// While copies are being made the ticked set is the run's own: a click
/// on a row and a whole-list replacement change nothing. Fails when either still edits the
/// ticks under the running copies.
fn copy_dialog_ticks_stay_while_copies_run(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = super::coverage::overlay_states::jobs_with_rows(ctx.app) {
        ctx.expect(false, "jobs-queued", why);
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        ctx.expect(false, "ticks-job-queued", "no still job could be queued");
        return;
    };
    jobs.invoke_open_copy_dialog(id);
    let opened = wait_until(Duration::from_secs(10), || copy.get_open());
    pump(300);
    let source = copy.get_source_material();
    let target = copy
        .get_choices()
        .iter()
        .map(|row| row.name)
        .find(|name| *name != source);
    let (true, Some(target)) = (opened, target) else {
        ctx.expect(
            false,
            "ticks-target",
            format!("the copy dialog opened: {opened}; it offers no material to tick"),
        );
        return;
    };
    copy.invoke_toggle(target.clone());
    pump(200);
    ctx.expect(
        copy.get_picked().row_count() == 1,
        "tick-when-idle",
        "a click on a row did not tick it",
    );
    copy.set_busy(true);
    copy.invoke_toggle(target);
    pump(200);
    ctx.expect(
        copy.get_picked().row_count() == 1,
        "busy-ticks-locked",
        "the ticked materials changed while copies were being made",
    );
    copy.set_busy(false);
    copy.set_open(false);
    jobs.set_panel_open(false);
    pump(200);
}
