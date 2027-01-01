//! Targeted presses of the Render Jobs window and the Rough Planner's inclusions.

use super::{
    super::{
        super::hdr_lighting::{Map, load_and_wait, write_map},
        overlay_states::{Base, design_tab, field, jobs_with_rows, slider},
        overlays,
    },
    ClearPickerAnswers, end_step, judged, launch, press_for, press_refused, touch,
};
use crate::support::{
    Ctx, HarnessApp, SecondaryWindow, WindowView,
    app::{pump, wait_until},
    driving,
    waits::WORKER,
};
use pleochroma_cut::{
    JobCopyModel, JobEditModel, MainWindow, RenderJobsModel, RoughPlanModel, SettingsModel,
    harness_effects::judges::presses::row_moved, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;

/// The sentence of the Compute menu when no coordinator is set up.
const NO_COORDINATOR: &str = "Set up a coordinator in File > Remote Rendering... first.";
const HDR_FILE: &str = "reach_job_map.hdr";
const HDR_RED: u8 = 0x40;

/// The ids of the queued jobs, in queue order.
fn job_ids(jobs: &RenderJobsModel<'_>) -> Vec<i32> {
    jobs.get_rows().iter().map(|row| row.id).collect()
}

/// The state word of job `id`, empty when it is not listed.
fn state_of(jobs: &RenderJobsModel<'_>, id: i32) -> String {
    jobs.get_rows()
        .iter()
        .find(|row| row.id == id)
        .map_or_else(String::new, |row| row.state_word.to_string())
}

/// The compute badges of the waiting, paused and failed jobs.
fn waiting_labels(jobs: &RenderJobsModel<'_>) -> Vec<String> {
    jobs.get_rows()
        .iter()
        .filter(|row| matches!(row.state_word.as_str(), "queued" | "paused" | "failed"))
        .map(|row| row.compute_label.to_string())
        .collect()
}

/// Opens the "..." menu of job `id`'s own card.
fn open_row_menu(ctx: &mut Ctx<'_>, what: &str, id: i32) -> bool {
    let card = format!("Card of Job {id}");
    press_for(
        ctx,
        what,
        Control::named("More actions").inside_labelled(&card),
        "the menu of the job is open",
        |app| {
            !Control::starting("")
                .kind("KitMenuItem")
                .find_all(&app.main_view())
                .is_empty()
        },
    )
}

/// Picks `item` in the menu of job `id` and waits for `effect`.
fn pick_in_menu(
    ctx: &mut Ctx<'_>,
    what: &str,
    id: i32,
    item: &str,
    effect: &str,
    seen: impl FnMut(&HarnessApp) -> bool,
) -> bool {
    open_row_menu(ctx, what, id)
        && press_for(
            ctx,
            what,
            Control::named(item).kind("KitMenuItem"),
            effect,
            seen,
        )
}

/// Pauses job `id` by its callback and waits until it reads paused.
fn pause_job(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    jobs.invoke_pause_job(id);
    ctx.wait_for("the job is paused", WORKER, || state_of(&jobs, id) == "paused")
}

/// Opens the Edit Render Job dialog on job `id` when it is not open.
fn open_job_edit(app: &HarnessApp, id: i32) -> bool {
    let edit = app.ui().global::<JobEditModel>();
    if !edit.get_open() {
        app.ui().global::<RenderJobsModel>().invoke_edit_job(id);
        // The caller judges whether the dialog is open.
        if wait_until(Duration::from_secs(10), || edit.get_open()) {
            pump(400);
        }
    }
    edit.get_open()
}

/// The Render Jobs window over two queued jobs (nothing starts them; Run Next and Start Queue are
/// never pressed): the row's Resume and Restart, the row menu, the Compute menu, the Edit Render
/// Job and Copy to Materials dialogs, and the Load Job View banner.
pub(super) fn render_jobs(ctx: &mut Ctx<'_>) {
    let what = "render jobs";
    if !launch(ctx, Base::Design, what) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let Some(map) = write_map(ctx, HDR_FILE, HDR_RED) else {
        return;
    };
    if !load_and_wait(ctx, &ui, &map) {
        return;
    }
    if let Err(why) = jobs_with_rows(ctx.app) {
        ctx.expect(false, "coverage-reach", why);
        return;
    }
    let first = jobs.get_rows().row_data(0).map(|row| row.id);
    let Some(id) = first else {
        ctx.expect(
            false,
            "coverage-reach",
            "render jobs: no still job was queued",
        );
        return;
    };
    job_row_buttons_and_menu(ctx, what, &ui, id);
    job_view_banner(ctx, what, &ui, id);
    compute_menu(ctx, what, &ui);
    edit_job_dialog(ctx, what, &ui, id, &map);
    copy_dialog(ctx, what, &ui, id);
}

/// The row's own buttons and the row menu: pause and resume, cancel and restart, the two moves,
/// Copy to Materials (closed again) and, last, Load Job View, whose banner is pressed by
/// [`job_view_banner`]. The two queued jobs reach every state by themselves.
fn job_row_buttons_and_menu(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, first: i32) {
    let jobs = ui.global::<RenderJobsModel>();
    if pause_job(ctx, ui, first) {
        press_for(
            ctx,
            what,
            Control::named("Resume").kind("RowButton"),
            "the job is queued again",
            |_| state_of(&jobs, first) == "queued",
        );
    }
    pick_in_menu(ctx, what, first, "Cancel", "the job is cancelled", |_| {
        state_of(&jobs, first) == "cancelled"
    });
    press_for(
        ctx,
        what,
        Control::named("Restart").kind("RowButton"),
        "the job is queued again",
        |_| state_of(&jobs, first) == "queued",
    );
    if pause_job(ctx, ui, first) {
        pick_in_menu(ctx, what, first, "Restart", "the job is queued again", |_| {
            state_of(&jobs, first) == "queued"
        });
    }

    let before = job_ids(&jobs);
    pick_in_menu(ctx, what, first, "Move Down", "the job stands one place lower", |_| {
        row_moved(&before, &job_ids(&jobs), first, 1)
    });
    let before = job_ids(&jobs);
    if let Some(&second) = before.get(1) {
        pick_in_menu(ctx, what, second, "Move Up", "the job stands one place higher", |_| {
            row_moved(&before, &job_ids(&jobs), second, -1)
        });
    }

    let copy = ui.global::<JobCopyModel>();
    pick_in_menu(
        ctx,
        what,
        first,
        "Copy to Materials",
        "the Copy to Materials dialog is open",
        |_| copy.get_open(),
    );
    copy.set_open(false);
    pump(150);
    pick_in_menu(ctx, what, first, "Load Job View", "the view of the job is loaded", |_| {
        jobs.get_job_view_id() == first
    });
    end_step(ctx, "Render Jobs, row buttons and row menu");
}

/// The banner of a loaded job view, under the picture's toolbar. The view that was just loaded
/// matches its job, so an update says that nothing was changed.
fn job_view_banner(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, id: i32) {
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(false);
    design_tab(ctx.app);
    pump(400);
    if !ctx.wait_for("the loaded job view can update its job", WORKER, || {
        jobs.get_job_view_id() == id && jobs.get_job_view_can_update()
    }) {
        return;
    }
    press_refused(
        ctx,
        what,
        Control::named("Update Job from This View").kind("KitButton"),
        "info",
        "This view already matches the job; nothing was changed.",
    );
    press_for(
        ctx,
        what,
        Control::named("Back to My View").kind("KitButton"),
        "the live view is shown again",
        |_| jobs.get_job_view_id() == -1,
    );
    end_step(ctx, "Load Job View banner buttons");
}

/// Opens the Compute menu of the window's header. A coordinator is what a test machine cannot
/// have, so the flag that switches the remote entries on is written.
fn open_compute_menu(ctx: &mut Ctx<'_>, what: &str) -> bool {
    ctx.app
        .ui()
        .global::<RenderJobsModel>()
        .set_compute_remote_enabled(true);
    press_for(
        ctx,
        what,
        Control::named("Compute"),
        "the Compute menu is open",
        |app| {
            !Control::named("Local Only")
                .kind("KitMenuItem")
                .find_all(&app.main_view())
                .is_empty()
        },
    )
}

/// The Compute menu: Local Only is stored and told; the two remote choices are refused while no
/// coordinator is set up.
fn compute_menu(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(300);
    if open_compute_menu(ctx, what) {
        // The jobs were local before, so the badge alone proves nothing.
        let mark = harness_support::message_mark();
        press_for(
            ctx,
            what,
            Control::named("Local Only").kind("KitMenuItem"),
            "every waiting job is Local Only and the app says so",
            |_| {
                waiting_labels(&jobs)
                    .iter()
                    .all(|label| label == "Local Only")
                    && !harness_support::messages_since(mark).is_empty()
            },
        );
    }
    for item in ["Remote Only", "Local + Remote"] {
        let before = waiting_labels(&jobs);
        if open_compute_menu(ctx, what) {
            press_refused(
                ctx,
                what,
                Control::named(item).kind("KitMenuItem"),
                "info",
                NO_COORDINATOR,
            );
            let after = waiting_labels(&jobs);
            ctx.expect(
                after == before,
                "coverage-reach",
                format!("{what}: {item} was refused and the jobs changed from {before:?} to {after:?}"),
            );
        }
    }
    end_step(ctx, "Render Jobs, Compute menu");
}

/// Scrolls the Edit Render Job dialog to `control`; a control it does not find is a finding.
fn scroll_job_edit(ctx: &mut Ctx<'_>, what: &str, control: Control<'_>) {
    if let Err(why) = driving::scroll_to(ctx.app, "JobEditDialog", control) {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
    }
}

fn cancel_locate_hdr(ctx: &mut Ctx<'_>, what: &str, edit: &JobEditModel<'_>) -> bool {
    let cleanup = ClearPickerAnswers;
    let missing = format!("The HDR map {HDR_FILE} is missing.");
    let control = Control::named("Locate HDR Map...").inside_component("JobEditDialog");
    if !ctx.wait_for("the job's real missing map is reported", WORKER, || {
        edit.get_open() && edit.get_hdr_missing() && edit.get_hdr_text() == missing
    }) {
        return false;
    }
    let title = edit.get_title();
    scroll_job_edit(ctx, what, control);
    if !ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "coverage-reach",
        "Locate HDR Map has an older picker answer",
    ) {
        return false;
    }
    let gate = harness_support::FILE_DIALOGS.block();
    harness_support::queue_picker_cancel();
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit.drives("JobEditModel.locate_hdr"),
        Err(why) => return ctx.expect(false, "coverage-reach", why),
    };
    let parked = ctx.wait_for("Locate HDR Map opens the file dialog", WORKER, || {
        gate.waiting() == 1 && harness_support::pending_picker_answers() == 0
    });
    gate.release();
    let finished = ctx.wait_for("the cancelled HDR file dialog returns", WORKER, || {
        gate.waiting() == 0
    });
    pump(200);
    let drained = ctx.expect(
        harness_support::pending_picker_answers() == 0,
        "coverage-reach",
        "Locate HDR Map did not claim its queued answer",
    );
    drop(cleanup);
    let unchanged = ctx.expect(
        edit.get_open()
            && edit.get_title() == title
            && edit.get_hdr_missing()
            && edit.get_hdr_text() == missing
            && edit.get_message().is_empty(),
        "coverage-reach",
        "cancelling Locate HDR Map changed the open job's missing-map state",
    );
    let accepted = parked && finished && drained && unchanged;
    credit.judge(accepted);
    accepted
}

/// Edit Render Job. Each button that closes the dialog is followed by a fresh open.
fn edit_job_dialog(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, id: i32, map: &Map) {
    let removed = std::fs::remove_file(map.text());
    if !ctx.expect(removed.is_ok(), "coverage-reach", format!("{what}: the job's map was not removed: {removed:?}")) {
        return;
    }
    let edit = ui.global::<JobEditModel>();
    let edit_open = open_job_edit(ctx.app, id);
    if ctx.expect(
        edit_open,
        "coverage-reach",
        "render jobs: Edit did not open the Edit Render Job dialog",
    ) {
        scroll_job_edit(ctx, what, field("Label"));
        touch(ctx, what, "Label");
        scroll_job_edit(ctx, what, slider("Samples per Pixel"));
        touch_samples_at_maximum(ctx, what, ui);
        touch_tells_a_missing_field(ctx, what);
        scroll_job_edit(ctx, what, Control::named("Rename from Template"));
        edit.set_file_name("x".into());
        pump(200);
        press_for(
            ctx,
            what,
            Control::named("Rename from Template"),
            "the file has another name",
            |_| edit.get_file_name() != "x",
        );
        if !cancel_locate_hdr(ctx, what, &edit) {
            edit.set_open(false);
            end_step(ctx, "Edit Render Job dialog");
            return;
        }
        if write_map(ctx, HDR_FILE, HDR_RED).is_none() {
            return;
        }
        let title = edit.get_title();
        edit.set_refused(true);
        pump(300);
        press_for(
            ctx,
            what,
            Control::named("Load the Job Again"),
            "the dialog shows the same job again",
            |_| edit.get_open() && !edit.get_refused() && !edit.get_hdr_missing() && edit.get_title() == title,
        );
    }
    let jobs = ui.global::<RenderJobsModel>();
    if open_job_edit(ctx.app, id) {
        let before = jobs.get_rows().row_count();
        press_for(
            ctx,
            what,
            Control::named("Save as New Job"),
            "the queue has one job more",
            |_| jobs.get_rows().row_count() == before + 1,
        );
    }
    if open_job_edit(ctx.app, id) {
        save_changed_label(ctx, what, ui, id);
    }
    // "Render this job again?" may follow a save; the question is put away unanswered.
    if edit.get_requeue_question_open() {
        edit.set_requeue_question_open(false);
        pump(200);
    }
    if open_job_edit(ctx.app, id) {
        press_for(
            ctx,
            what,
            Control::named("Close this dialog and change nothing."),
            "the dialog is closed",
            |_| !edit.get_open(),
        );
    }
    edit.set_open(false);
    pump(200);
    end_step(ctx, "Edit Render Job dialog");
}

/// Changes the job's label by typing, so "Save Changes" is on by itself, and saves it.
fn save_changed_label(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, id: i32) {
    const NEW_LABEL: &str = "Harness label";
    scroll_job_edit(ctx, what, field("Label"));
    match driving::type_into(ctx.app, Control::named("Label"), NEW_LABEL) {
        Ok(credit) => credit.verified(),
        Err(why) => {
            ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
            return;
        }
    }
    pump(200);
    let jobs = ui.global::<RenderJobsModel>();
    press_for(
        ctx,
        what,
        Control::named("Save Changes"),
        "the row has the new label",
        |_| {
            jobs.get_rows()
                .iter()
                .any(|row| row.id == id && row.label == NEW_LABEL)
        },
    );
}

/// Touches the sample slider of the Edit Render Job dialog while it stands at its maximum, where
/// a step up does nothing: the job must hold the same count afterwards.
fn touch_samples_at_maximum(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow) {
    let edit = ui.global::<JobEditModel>();
    let maximum = ui
        .global::<SettingsModel>()
        .get_export_samples_max_exponent();
    let before = edit.get_sample_exponent();
    edit.set_sample_exponent(maximum);
    pump(200);
    let touched = touch(ctx, what, "Samples per Pixel");
    let after = edit.get_sample_exponent();
    ctx.expect(
        touched && after == maximum,
        "coverage-reach",
        format!("{what}: touching the sample slider at {maximum} left it at {after}"),
    );
    edit.set_sample_exponent(before);
    pump(200);
}

/// A field that is not showing is told by name: the touch answers `false` with one finding.
fn touch_tells_a_missing_field(ctx: &mut Ctx<'_>, what: &str) {
    let label = "No Such Field";
    let (touched, report) = ctx.with_scratch_report(|inner| touch(inner, what, label));
    ctx.expect(
        !touched
            && matches!(report.findings(), [only]
                if only.check == "coverage-reach" && only.detail.contains(label)),
        "coverage-reach",
        format!(
            "{what}: touching a missing field answered {touched}, {:?}",
            report.findings()
        ),
    );
}

/// Copy to Materials: the search field and the close button ("Copy" is never pressed).
fn copy_dialog(ctx: &mut Ctx<'_>, what: &str, ui: &MainWindow, id: i32) {
    let jobs = ui.global::<RenderJobsModel>();
    let copy = ui.global::<JobCopyModel>();
    jobs.invoke_open_copy_dialog(id);
    let opened = wait_until(Duration::from_secs(10), || copy.get_open());
    pump(300);
    if ctx.expect(
        opened,
        "coverage-reach",
        "render jobs: Copy to Materials did not open its dialog",
    ) {
        touch(ctx, what, "Search Materials");
        let before = jobs.get_rows().row_count();
        press_for(
            ctx,
            what,
            Control::named("Close this dialog and copy nothing."),
            "the dialog is closed and no job was added",
            |_| !copy.get_open() && jobs.get_rows().row_count() == before,
        );
    }
    copy.set_open(false);
    pump(200);
    end_step(ctx, "Copy to Materials dialog");
}

/// The Rough Planner's inclusion section on a block rough: the unit box of the inclusion's file,
/// which shows only for the kind "Mesh File", then a typed sphere added and taken out again.
pub(super) fn planner_unit(ctx: &mut Ctx<'_>) {
    let what = "planner inclusions";
    if !launch(ctx, Base::Startup, what) {
        return;
    }
    let opened = overlays::open_planner(ctx.app);
    let window = harness_support::rough_planner_window();
    let Some(window) = window.filter(|_| opened.is_ok()) else {
        ctx.expect(
            false,
            "coverage-reach",
            "planner inclusions: the Rough Planner window did not open",
        );
        return;
    };
    let model = window.global::<RoughPlanModel>();
    model.invoke_set_base(0);
    model.set_rough_x("40".into());
    model.set_rough_y("30".into());
    model.set_rough_z("25".into());
    model.invoke_base_field_committed();
    pump(300);
    model.set_inclusion_kind_index(0);
    overlays::grow(SecondaryWindow::RoughPlanner);
    pump(300);
    let label = "Unit of the Numbers in the Inclusion's File";
    let planner = || WindowView::of("RoughPlannerWindow", &window);
    let showing = |view: &WindowView| view.controls().iter().any(|c| c.label == label);
    if !showing(&planner()) {
        // The box is part of the form that "Add" opens in the Inclusions section.
        press_for(
            ctx,
            what,
            Control::named("Add an Inclusion").in_window(SecondaryWindow::RoughPlanner),
            "the form that adds an inclusion is open",
            |_| planner().has("Position X (mm)"),
        );
        model.set_inclusion_kind_index(0);
        pump(200);
    }
    // A click: the box offers a screen reader "expand" only, which gives it no keyboard.
    let unit = Control::named(label).in_window(SecondaryWindow::RoughPlanner);
    let credit = driving::pointer_press(ctx.app, unit);
    if judged(
        ctx,
        what,
        credit,
        "the list of the unit box is open",
        WORKER,
        |_| planner().has("cm"),
    ) {
        driving::stroke(window.window(), Key::Escape);
    }
    // After the unit box: a sphere changes the kind, which hides it.
    if let Err(why) = overlays::passes::add_sphere(&model) {
        ctx.expect(false, "coverage-reach", format!("{what}: {why}"));
        return;
    }
    remove_the_sphere(ctx, what, &model);
    end_step(ctx, "Rough Planner, inclusions");
}

/// The row of the added sphere, then its Remove button.
///
/// The row gives the size of the shell stones keep clear of: a polyhedron around the 4 mm sphere,
/// grown by the margin of 0.3 mm.
fn remove_the_sphere(ctx: &mut Ctx<'_>, what: &str, model: &RoughPlanModel<'_>) {
    let rows: Vec<_> = model.get_inclusion_rows().iter().collect();
    ctx.expect(
        matches!(rows.as_slice(), [row] if row.starts_with("Inclusion 1: 4.9 x 4.9 x 4.9 mm")),
        "coverage-reach",
        format!("{what}: the rows after the sphere are {rows:?}"),
    );
    press_for(
        ctx,
        what,
        Control::named("Remove").in_window(SecondaryWindow::RoughPlanner),
        "the inclusion row is gone",
        |_| !model.get_mesh_busy() && model.get_inclusion_rows().row_count() == 0,
    );
}
