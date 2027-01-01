//! Scenarios: the start-up scan, wrapped notes and copy exits.
//!
//! - `startup_preview_scan_starts_once_after_the_first_turn` : the startup preview scan is
//!   not spawned while the window is built and shown, and it is spawned exactly once on the
//!   event loop's first turns.
//! - `a_wrapped_note_takes_its_measured_height` : a wrapped note is as tall as its measured
//!   lines, whole lines at every window width.
//! - `copy_dialog_exits_report_what_stays_in_the_queue` : the exits of the copy dialog
//!   (a finished copy, Cancel, a refused copy) leave the toast or message the user needs.
//! - `an_empty_note_takes_no_height` : an empty note adds no line to the optical panel.
//! - `video_copy_exits_report_what_stays_in_the_queue` : a tilt video copy that is stopped
//!   or refused midway names what stays in the queue.
//! - `a_startup_offer_meeting_a_running_batch_is_dropped_silently` : no toast, no dialog,
//!   and no late offer when the batch ends.
//! - `ticking_a_material_keeps_the_row_and_the_keyboard`: a tick in Copy to Materials leaves the
//!   keyboard on its row, and Escape still closes the dialog.

mod video_copy;

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    library_designs, seed_library,
};
use pleochroma_cut::{
    BatchModel, JobCopyModel, MainWindow, OpticalModel, RenderJobsModel, SolidPreviewModel,
    harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "startup_preview_scan_starts_once_after_the_first_turn",
            seed: existing_install,
            run: startup_scan_starts_once_after_the_first_turn,
        },
        Scenario {
            name: "a_wrapped_note_takes_its_measured_height",
            seed: existing_install,
            run: wrapped_note_takes_its_measured_height,
        },
        Scenario {
            name: "copy_dialog_exits_report_what_stays_in_the_queue",
            seed: existing_install,
            run: copy_dialog_exits_report_what_stays_in_the_queue,
        },
        Scenario {
            name: "an_empty_note_takes_no_height",
            seed: existing_install,
            run: an_empty_note_takes_no_height,
        },
        Scenario {
            name: "video_copy_exits_report_what_stays_in_the_queue",
            seed: existing_install,
            run: video_copy::video_copy_exits_report_what_stays_in_the_queue,
        },
        Scenario {
            name: "a_startup_offer_meeting_a_running_batch_is_dropped_silently",
            seed: existing_install,
            run: startup_offer_meeting_a_running_batch_is_dropped,
        },
        Scenario {
            name: "ticking_a_material_keeps_the_row_and_the_keyboard",
            seed: existing_install,
            run: ticking_a_material_keeps_the_row_and_the_keyboard,
        },
    ]
}

/// Tab to a material, Space, Tab, Space, Escape: both materials are ticked, the keyboard is on a
/// row after each Space, and the dialog closes.
fn ticking_a_material_keeps_the_row_and_the_keyboard(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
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
        ctx.expect(false, "tick-job-queued", "no still job could be queued");
        return;
    };
    jobs.invoke_open_copy_dialog(id);
    let opened = wait_until(Duration::from_secs(10), || copy.get_open());
    pump(300);
    let on_row = || {
        harness_support::focus_path(ui.window())
            .iter()
            .any(|name| name.contains("MaterialRow"))
    };
    for _ in 0..40 {
        if on_row() {
            break;
        }
        ctx.press("Tab");
        pump(50);
    }
    if !ctx.expect(
        opened && on_row(),
        "tick-row-reached",
        "Tab did not reach a material of the Copy to Materials dialog",
    ) {
        return;
    }
    ctx.press("Space");
    pump(150);
    ctx.expect(
        on_row(),
        "tick-keeps-the-keyboard",
        "the keyboard left the row after the first Space",
    );
    ctx.press("Tab");
    ctx.press("Space");
    pump(150);
    ctx.expect(
        on_row(),
        "second-tick-keeps-the-keyboard",
        "the keyboard left the row after the second Space",
    );
    ctx.expect(
        copy.get_picked().row_count() == 2,
        "both-materials-ticked",
        format!("{} materials are ticked, two expected", copy.get_picked().row_count()),
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !copy.get_open(),
        "escape-closes-the-dialog",
        "Escape did not close the Copy to Materials dialog",
    );
    copy.set_open(false);
    jobs.set_panel_open(false);
    pump(200);
}

/// The scan is not started before the first event-loop turn (the hook
/// runs after the first frame, or on the first turn where the renderer has no frame notice), and
/// it is started exactly once. A fixed timer from the window's construction would leave the
/// harness unable to tell "deferred" from "started".
fn startup_scan_starts_once_after_the_first_turn(ctx: &mut Ctx<'_>) {
    let before = harness_support::startup_preview_scans_started();
    let mut at_show = None;
    let launched = ctx.app.relaunch_observed(ctx.profile, &ctx.seed, |_| Ok(()), |_| {
        at_show = Some(harness_support::startup_preview_scans_started());
    });
    ctx.report_shutdown_problems("startup scan");
    if !ctx.expect(
        launched.is_ok(),
        "launch",
        format!("cannot launch: {launched:?}"),
    ) {
        return;
    }
    ctx.expect(
        at_show == Some(before),
        "no-scan-before-the-first-turn",
        format!(
            "{at_show:?} scans were started while the window was built and shown, {before} before"
        ),
    );
    // The launch pumped the event loop: the scan is out, once.
    ctx.expect(
        harness_support::startup_preview_scans_started() == before + 1,
        "scan-started-once",
        format!(
            "{} startup scans started by this launch, one expected",
            harness_support::startup_preview_scans_started() - before
        ),
    );
    ctx.wait_for("startup-scan-delivered", Duration::from_secs(20), || {
        !harness_support::startup_preview_scan_pending()
    });
    pump(300);
    ctx.expect(
        harness_support::startup_preview_scans_started() == before + 1,
        "scan-not-repeated",
        "the startup scan was started again after its result was delivered",
    );
}

/// The height of the note whose text is `text`, if it is on screen.
fn note_height(app: &HarnessApp, text: &str) -> Option<f32> {
    app.main_view()
        .elements()
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::Text)
                && e.accessible_label().as_deref() == Some(text)
        })
        .map(|e| e.size().height)
}

/// Shows `text` as the first note of the Load Job View banner.
fn show_note(ui: &MainWindow, text: &str) {
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_job_view_notes(ModelRc::new(VecModel::from(vec![SharedString::from(text)])));
    pump(300);
}

/// A wrapped note is as tall as its measured lines: a long note is
/// several whole lines of a short one's line height, also when a narrower window wraps it into
/// more of them. A height estimated from the character count is not a whole number of lines at
/// every width.
fn wrapped_note_takes_its_measured_height(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    pump(500);
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_job_view_title("Showing the view of job 1".into());
    jobs.set_job_view_subtitle("Round Brilliant".into());
    jobs.set_job_view_can_update(true);
    jobs.set_job_view_id(1);
    let short = "Short note.";
    let long =
        "The HDR map of this job is missing and the view uses your current map instead of it. "
            .repeat(6);
    show_note(&ui, short);
    let one_line = note_height(ctx.app, short);
    show_note(&ui, &long);
    let wide = note_height(ctx.app, &long);
    ctx.app.set_size(720, 480);
    pump(300);
    let narrow = note_height(ctx.app, &long);
    if ctx.expect(
        one_line.is_some() && wide.is_some() && narrow.is_some(),
        "notes-shown",
        format!("a note is not shown: one line {one_line:?}, wide {wide:?}, narrow {narrow:?}"),
    ) && let (Some(line), Some(wide), Some(narrow)) = (one_line, wide, narrow)
    {
        for (name, height) in [("wide", wide), ("narrow", narrow)] {
            let lines = (height / line).round();
            ctx.expect(
                lines >= 2.0 && lines.mul_add(-line, height).abs() <= 1.5,
                "note-is-whole-lines",
                format!("the {name} long note is {height} px; one line is {line} px"),
            );
        }
        ctx.expect(
            narrow >= wide,
            "narrower-note-is-not-shorter",
            format!("the note is {narrow} px narrow and {wide} px wide"),
        );
    }
    jobs.set_job_view_id(-1);
    jobs.set_job_view_notes(ModelRc::default());
    ctx.app.set_size(1366, 768);
    pump(300);
}

/// The exits of the copy dialog, driven through the production callbacks.
/// A finished copy closes the dialog and the toast says what the queue holds; Cancel closes it
/// with no run left; a refused copy keeps the dialog open and says why in its message.
fn copy_dialog_exits_report_what_stays_in_the_queue(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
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
        ctx.expect(false, "copy-job-queued", "no still job could be queued");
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
            "copy-target",
            format!("the copy dialog opened: {opened}; it offers no other material to copy to"),
        );
        return;
    };
    let one = || ModelRc::new(VecModel::from(vec![target.clone()]));
    // A refused copy: the material does not exist. The dialog stays and says why.
    copy.invoke_copy(ModelRc::new(VecModel::from(vec![SharedString::from(
        "No Such Material",
    )])));
    let answered = ctx.wait_for("refused-copy-answers", Duration::from_secs(30), || {
        !copy.get_busy() && !copy.get_message().is_empty()
    });
    if answered {
        let message = copy.get_message();
        ctx.expect(
            copy.get_open()
                && message.contains("No Such Material")
                && message.ends_with("No copy was made."),
            "refused-copy-says-why",
            format!("a refused copy closed the dialog or its message reads {message:?}"),
        );
    }
    // Cancel with no run: the dialog closes.
    copy.invoke_cancel();
    pump(200);
    ctx.expect(
        !copy.get_open() && !copy.get_busy(),
        "cancel-closes-the-dialog",
        "Cancel left the copy dialog open or busy",
    );
    // A finished copy: one job more, and the toast says so.
    jobs.invoke_open_copy_dialog(id);
    wait_until(Duration::from_secs(10), || copy.get_open());
    pump(300);
    typing_in_the_search_asks_for_no_preview(ctx, &ui);
    let rows_before = jobs.get_rows().row_count();
    let mark = harness_support::message_mark();
    copy.invoke_copy(one());
    wait_until(Duration::from_secs(10), || !copy.get_open());
    // The list is read on the vault desk after the copy was written.
    ctx.wait_for("the copy is listed", Duration::from_secs(10), || {
        jobs.get_rows().row_count() > rows_before
    });
    pump(300);
    ctx.expect(
        jobs.get_rows().row_count() == rows_before + 1,
        "copy-queues-one-job",
        "the copy did not add exactly one job",
    );
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.iter()
            .any(|message| message.text == "1 copy was added to the queue."),
        "finished-copy-toast",
        format!("the messages after a finished copy read {said:?}"),
    );
    jobs.set_panel_open(false);
    pump(200);
}

/// Typing in the material search changes the checklist only: the preview is the same list.
fn typing_in_the_search_asks_for_no_preview(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let copy = ui.global::<JobCopyModel>();
    let source = copy.get_source_material();
    let two: Vec<SharedString> = copy
        .get_choices()
        .iter()
        .map(|row| row.name)
        .filter(|name| *name != source)
        .take(2)
        .collect();
    for name in &two {
        copy.invoke_toggle(name.clone());
    }
    let landed = wait_until(Duration::from_secs(30), || copy.get_preview().row_count() == 2);
    let preview = copy.get_preview();
    let _ = harness_support::take_window_thread_work();
    copy.invoke_query_changed("sa".into());
    pump(200);
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        landed && copy.get_preview() == preview && preview.row_count() == 2,
        "search-keeps-the-preview",
        format!("the preview landed: {landed}; typing in the search replaced it"),
    );
    ctx.expect(
        work.is_empty(),
        "search-leaves-the-window-thread-free",
        format!("typing in the search did on the window thread: {work:?}"),
    );
    copy.invoke_query_changed(SharedString::new());
    for name in two {
        copy.invoke_toggle(name);
    }
    pump(200);
}

const LEGEND_NOTE: &str = "Legend: cyan / windowing (light that leaves through the pavilion; the render shows the backdrop there); magenta X extinction; green dots returned; gold stipple dispersion potential (color spread, 0.38 to 1.22 degrees).";
const VISIBLE_NOTE: &str = "Shares of the picture's samples. The card counts spots of the face along one line of sight, so its figures can differ. Fire is separate from the three classes.";
/// The vertical spacing of the optical panel's note column (`optical_panel.slint`).
const NOTE_SPACING: f32 = 4.0;

/// The top and the height of the text element whose label is `text`, if it is on screen.
fn note_extent(app: &HarnessApp, text: &str) -> Option<(f32, f32)> {
    app.main_view()
        .elements()
        .into_iter()
        .find(|e| {
            e.accessible_role() == Some(AccessibleRole::Text)
                && e.accessible_label().as_deref() == Some(text)
        })
        .map(|e| (e.absolute_position().y, e.size().height))
}

/// The distance between the bottom of the Legend note and the top of the Visible-area note.
fn note_gap(app: &HarnessApp) -> Option<f32> {
    let (legend_top, legend_height) = note_extent(app, LEGEND_NOTE)?;
    let (visible_top, _) = note_extent(app, VISIBLE_NOTE)?;
    Some(visible_top - (legend_top + legend_height))
}

/// An empty note adds no line. With an empty summary the Legend note and
/// the Visible-area note of the optical panel are one layout spacing apart; a summary adds its own
/// measured height and one more spacing. Fails when an empty note keeps one line of height.
fn an_empty_note_takes_no_height(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1400, 1100);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return;
    }
    super::main_window::select_top_tab_model(ctx.app, 0);
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(400);
    let optical = ui.global::<OpticalModel>();
    optical.set_summary(SharedString::new());
    optical.set_panel_open(true);
    pump(400);
    let empty = note_gap(ctx.app);
    let summary = "Visible share 40 percent.";
    optical.set_summary(summary.into());
    pump(300);
    let filled = note_gap(ctx.app);
    let summary_height = note_extent(ctx.app, summary).map(|(_, height)| height);
    if ctx.expect(
        empty.is_some() && filled.is_some() && summary_height.is_some(),
        "optical-notes-shown",
        format!(
            "a note is not shown: empty {empty:?}, filled {filled:?}, summary {summary_height:?}"
        ),
    ) && let (Some(empty), Some(filled), Some(height)) = (empty, filled, summary_height)
    {
        ctx.expect(
            (empty - NOTE_SPACING).abs() <= 1.0,
            "empty-summary-adds-no-line",
            format!(
                "the notes are {empty} px apart with no summary, the spacing is {NOTE_SPACING}"
            ),
        );
        ctx.expect(
            (filled - 2.0_f32.mul_add(NOTE_SPACING, height)).abs() <= 1.0,
            "summary-adds-its-line",
            format!("the notes are {filled} px apart with a summary of {height} px"),
        );
    }
    optical.set_summary(SharedString::new());
    optical.set_panel_open(false);
    pump(200);
}

/// Queues one tilt video through the Add to Queue route and returns its row id.
pub(super) fn queue_video(ui: &MainWindow) -> Option<i32> {
    video_copy::queue_video(ui).ok()
}

/// Whether the startup preview offer is on screen (its dialog is open or on its confirm step).
fn offer_shown(ui: &MainWindow) -> bool {
    let batch = ui.global::<BatchModel>();
    batch.get_preview_confirming() || batch.get_preview_visible()
}

/// The startup offer is something the user did not ask for, so it is
/// dropped when a batch runs where it lands: no toast, no dialog, and none later when the batch
/// ends (`regenerate_all::running_batch_now`, the startup `on_result`; nothing holds it back). A
/// plain launch first shows that this library has an offer to drop.
fn startup_offer_meeting_a_running_batch_is_dropped(ctx: &mut Ctx<'_>) {
    let designs = library_designs();
    if !ctx.relaunch_with_library_offered(&designs) {
        return;
    }
    ctx.wait_for("startup-offer-delivered", Duration::from_secs(20), || {
        !harness_support::startup_preview_scan_pending()
    });
    pump(300);
    if !ctx.expect(
        offer_shown(ctx.app.ui()),
        "startup-offer-shown",
        "a library of designs without previews offered nothing at the start",
    ) {
        return;
    }
    let before = harness_support::startup_preview_scans_started();
    let mut held = None;
    let launched = ctx.app.relaunch_observed(
        ctx.profile,
        &ctx.seed,
        |profile| seed_library(profile, &designs),
        |ui| held = Some(harness_support::hold_long_job(ui, LongJob::PreviewBatch)),
    );
    ctx.report_shutdown_problems("startup offer");
    if !ctx.expect(
        launched.is_ok(),
        "launch-with-batch",
        format!("cannot launch: {launched:?}"),
    ) {
        return;
    }
    ctx.wait_for("startup-scan-delivered", Duration::from_secs(20), || {
        !harness_support::startup_preview_scan_pending()
    });
    pump(300);
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ctx.expect(
        harness_support::startup_preview_scans_started() == before + 1,
        "scan-ran",
        "the startup scan did not run while a batch was running",
    );
    ctx.expect(
        !offer_shown(&ui),
        "no-offer-dialog",
        "the startup offer opened over a running batch",
    );
    ctx.expect(
        !(ui.get_toast_visible() && ui.get_toast_message().contains("batch")),
        "no-toast",
        format!(
            "the dropped startup offer showed a toast: {:?}",
            ui.get_toast_message()
        ),
    );
    drop(held);
    pump(500);
    ctx.expect(
        !offer_shown(&ui),
        "no-late-offer",
        "the dropped startup offer came back when the batch ended",
    );
}
