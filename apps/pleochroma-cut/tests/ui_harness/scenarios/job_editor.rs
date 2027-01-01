//! Scenarios: the Render Jobs window and Edit Render Job in the wired window.
//!
//! - `edit_render_job_says_one_thing_about_a_missing_coordinator`: a Remote Only job without a
//!   coordinator shows one sentence about it, and none that promises a local render.
//! - `every_surface_names_a_job_by_the_same_number`: after a deletion the row, Edit Render Job,
//!   Copy to Materials and pick mode name one job by one number;
//! - `the_step_field_follows_its_chips_and_a_reload`: the step field of a tilt video shows what
//!   a chip and "Load the Job Again" wrote;
//! - `loading_the_job_again_resets_every_control`: the Fire box of a Ray-Traced job follows the
//!   reloaded job;
//! - `typing_a_small_step_shows_no_error_on_the_way`: a step that is being typed raises no red
//!   message;
//! - `the_renderer_row_says_each_thing_once`: the renderer row of a queued still writes its
//!   caption, the renderer and "fixed for this job" once each;
//! - `the_hdr_file_is_looked_for_once`: the missing-map line is what the look at the opening
//!   found, and stays until the job is loaded again;
//! - `a_second_locate_that_is_cancelled_leaves_no_checking_text`: the check of a picked map
//!   goes on when the next picker is cancelled, and its answer counts;
//! - `save_changes_without_an_edit_writes_nothing`: a save that is not available leaves the
//!   dialog open and the row as it was.

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
    followups::queue_video,
    hdr_lighting::{load_and_wait, write_map},
    render_queue::queue_small_still,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    ExportModel, JobCopyModel, JobEditModel, MainWindow, RenderJobsModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model, platform::Key};
use std::{collections::BTreeSet, time::Duration};
use uiprobe::AccessibleRole;

mod held;

/// How long a dialog or a queue change is waited for.
const SOON: Duration = Duration::from_secs(10);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "edit_render_job_says_one_thing_about_a_missing_coordinator",
            seed: existing_install,
            run: edit_says_one_thing_about_a_missing_coordinator,
        },
        Scenario {
            name: "every_surface_names_a_job_by_the_same_number",
            seed: existing_install,
            run: every_surface_names_a_job_by_the_same_number,
        },
        Scenario {
            name: "the_step_field_follows_its_chips_and_a_reload",
            seed: existing_install,
            run: step_field_follows_its_chips_and_a_reload,
        },
        Scenario {
            name: "loading_the_job_again_resets_every_control",
            seed: existing_install,
            run: loading_the_job_again_resets_every_control,
        },
        Scenario {
            name: "typing_a_small_step_shows_no_error_on_the_way",
            seed: existing_install,
            run: typing_a_small_step_shows_no_error,
        },
        Scenario {
            name: "the_renderer_row_says_each_thing_once",
            seed: existing_install,
            run: renderer_row_says_each_thing_once,
        },
        Scenario {
            name: "the_hdr_file_is_looked_for_once",
            seed: existing_install,
            run: the_hdr_file_is_looked_for_once,
        },
        Scenario {
            name: "a_second_locate_that_is_cancelled_leaves_no_checking_text",
            seed: existing_install,
            run: cancelled_second_locate,
        },
        Scenario {
            name: "save_changes_without_an_edit_writes_nothing",
            seed: existing_install,
            run: save_changes_without_an_edit_writes_nothing,
        },
    ];
    all.extend(held::scenarios());
    all
}

/// The stored revision of job `id`, read over a second connection to the app's library.
fn stored_revision(id: i32) -> Option<u32> {
    let library = Database::new(harness_support::database_path().to_str()).ok()?;
    library
        .list_render_jobs()
        .ok()?
        .into_iter()
        .find(|meta| meta.job_id == i64::from(id))
        .map(|meta| meta.revision)
}

fn save_changes_without_an_edit_writes_nothing(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    if !open_edit(ctx, id) {
        return;
    }
    let before = stored_revision(id);
    let mark = harness_support::message_mark();
    edit.invoke_save(false);
    pump(300);
    ctx.expect(
        edit.get_open(),
        "unedited-save-keeps-the-dialog",
        "the dialog closed on a save without an edit",
    );
    let saved = format!("Job {id} saved.");
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !said.iter().any(|message| message.text.contains(&saved)),
        "unedited-save-says-nothing",
        format!("the app says {said:?}"),
    );
    let after = stored_revision(id);
    ctx.expect(
        before.is_some() && after == before,
        "unedited-save-writes-nothing",
        format!("the row's revision went from {before:?} to {after:?}"),
    );
    edit.invoke_cancel();
    jobs.set_panel_open(false);
    pump(200);
}

/// Queues a still lit by the map `name`, deletes the file and opens Edit Render Job on it.
fn edit_job_without_its_map(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    if !template_design(ctx, Card::First) {
        return false;
    }
    let Some(map) = write_map(ctx, name, 0x40) else {
        return false;
    };
    if !load_and_wait(ctx, ui, &map) {
        return false;
    }
    let Some(id) = queue_small_still(ctx, SOON) else {
        return false;
    };
    let removed = std::fs::remove_file(map.text());
    ctx.expect(removed.is_ok(), "map-removed", format!("{removed:?}")) && open_edit(ctx, id)
}

/// Locate is pressed twice, the second picker cancelled while the first file is checked: the
/// check's answer counts and no progress text stays.
fn cancelled_second_locate(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !edit_job_without_its_map(ctx, &ui, "job_map.hdr") {
        return;
    }
    let edit = ui.global::<JobEditModel>();
    if !ctx.wait_for("the dialog says the map is missing", SOON, || {
        edit.get_hdr_missing()
    }) {
        return;
    }
    // The same red gives the same bytes, so the copy has the job's hash.
    let Some(copy) = write_map(ctx, "job_map_copy.hdr", 0x40) else {
        return;
    };
    // Both pickers answer at once, so the first check has not landed at the second press.
    harness_support::queue_picker_path(copy.text());
    edit.invoke_locate_hdr();
    harness_support::queue_picker_cancel();
    edit.invoke_locate_hdr();
    ctx.wait_for("the located map is taken", SOON, || !edit.get_hdr_missing());
    ctx.expect(
        edit.get_message().is_empty(),
        "no-checking-text-stays",
        format!("the dialog says {:?}", edit.get_message()),
    );
    ctx.expect(
        edit.get_can_save(),
        "located-map-can-be-saved",
        "Save Changes is off",
    );
    edit.invoke_cancel();
    ui.global::<RenderJobsModel>().set_panel_open(false);
    pump(200);
}

/// A queued job whose map file is deleted: the dialog says so, goes on saying so while the
/// file is back and a label is typed, and looks again with "Load the Job Again".
fn the_hdr_file_is_looked_for_once(ctx: &mut Ctx<'_>) {
    const MAP: &str = "job_map.hdr";
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !edit_job_without_its_map(ctx, &ui, MAP) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let line = format!("The HDR map {MAP} is missing.");
    if !ctx.wait_for("the dialog says the map is missing", SOON, || {
        edit.get_hdr_missing()
    }) {
        return;
    }
    ctx.expect(
        edit.get_hdr_text().as_str() == line,
        "map-missing-line",
        format!("the dialog says {:?}", edit.get_hdr_text()),
    );

    if write_map(ctx, MAP, 0x40).is_none() {
        return;
    }
    edit.set_label("Typed Label".into());
    edit.invoke_edited();
    pump(300);
    ctx.expect(
        edit.get_hdr_missing() && edit.get_hdr_text().as_str() == line,
        "one-look-per-opening",
        format!("after typing the dialog says {:?}", edit.get_hdr_text()),
    );

    edit.invoke_load_again();
    ctx.wait_for("loading the job again looks again", SOON, || {
        !edit.get_hdr_missing()
    });
    edit.invoke_cancel();
    jobs.set_panel_open(false);
    pump(200);
}

fn renderer_row_says_each_thing_once(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    if !open_edit(ctx, id) {
        return;
    }
    ctx.expect(!edit.get_is_ray(), "job-path-traced", "the queued still is Ray-Traced");
    let caption = |text: &'static str| {
        Control::named(text)
            .role(AccessibleRole::Text)
            .inside_component("JobEditDialog")
    };
    let reached = driving::scroll_to(ctx.app, "JobEditDialog", caption("fixed for this job"));
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    for text in ["Renderer", "fixed for this job", "Path-Traced"] {
        let count = caption(text).find_all(&ctx.app.main_view()).len();
        ctx.expect(
            count == 1,
            "renderer-row-once",
            format!("{text:?} stands {count} times"),
        );
    }
    let doubled = texts_with(ctx, "Renderer Path-Traced");
    ctx.expect(
        doubled.is_empty(),
        "renderer-said-once",
        format!("the dialog says {doubled:?}"),
    );
    edit.invoke_cancel();
    jobs.set_panel_open(false);
    pump(200);
}

/// The step field of Edit Render Job.
const fn step_field() -> Control<'static> {
    Control::named("Step Between Frames in Degrees").role(AccessibleRole::TextInput)
}

/// Queues a tilt video, opens Edit Render Job on it and brings the step field into view.
fn open_video_edit(ctx: &mut Ctx<'_>) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return false;
    }
    let Some(id) = queue_video(&ui) else {
        ctx.expect(false, "video-queued", "no tilt video job was queued");
        return false;
    };
    if !open_edit(ctx, id) {
        return false;
    }
    let reached = driving::scroll_to(ctx.app, "JobEditDialog", step_field());
    ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}"))
}

/// Types `text` into the step field and counts it once the dialog holds the text.
fn type_step(ctx: &mut Ctx<'_>, text: &str) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    match driving::type_into(ctx.app, step_field(), text) {
        Ok(credit) => {
            let held = ui.global::<JobEditModel>().get_step_text() == text;
            credit.judge(held);
            ctx.expect(held, "step-typed", format!("the dialog did not take {text:?}"))
        }
        Err(error) => ctx.expect(false, "control-missing", error),
    }
}

/// The field and the dialog's text both read `step`.
fn expect_step(ctx: &mut Ctx<'_>, check: &str, step: &str) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let field = driving::field_text(ctx.app, step_field());
    let model = ui.global::<JobEditModel>().get_step_text();
    ctx.expect(
        field.as_deref() == Some(step) && model == step,
        check,
        format!("the field reads {field:?} and the dialog holds {model:?}, expected {step:?}"),
    );
}

fn step_field_follows_its_chips_and_a_reload(ctx: &mut Ctx<'_>) {
    if !open_video_edit(ctx) || !type_step(ctx, "0.3") {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let edit = ui.global::<JobEditModel>();
    let chip = Control::named("0.5")
        .role(AccessibleRole::RadioButton)
        .inside_component("JobEditDialog");
    match driving::press(ctx.app, chip) {
        Ok(credit) => {
            pump(200);
            credit.judge(edit.get_step_text() == "0.5");
        }
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    }
    expect_step(ctx, "chip-replaces-the-typed-step", "0.5");
    if !type_step(ctx, "0.3") {
        return;
    }
    edit.invoke_load_again();
    if !ctx.wait_for("job-loaded-again", SOON, || edit.get_step_text() == "5") {
        return;
    }
    pump(200);
    expect_step(ctx, "field-follows-the-reload", "5");
    edit.invoke_cancel();
    pump(200);
}

/// The checked state of the Fire box, `None` when it is not shown.
fn fire_checked(ctx: &Ctx<'_>) -> Option<bool> {
    ctx.app
        .main_view()
        .by_label("Fire")
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Checkbox))
        .and_then(|element| element.accessible_checked())
}

/// Presses Fire once; the dialog must hold `after`.
fn press_fire(ctx: &mut Ctx<'_>, after: bool) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let fire = Control::named("Fire").role(AccessibleRole::Checkbox);
    let reached = driving::scroll_to(ctx.app, "JobEditDialog", fire);
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return false;
    }
    match driving::press(ctx.app, fire) {
        Ok(credit) => {
            pump(600);
            let turned = ui.global::<JobEditModel>().get_ray_fire() == after;
            credit.judge(turned);
            ctx.expect(turned, "fire-pressed", format!("Fire did not turn to {after}"))
        }
        Err(error) => ctx.expect(false, "control-missing", error),
    }
}

fn loading_the_job_again_resets_every_control(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ui.global::<ExportModel>().set_engine_index(1);
    if !two_queued_jobs(ctx) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    if !open_edit(ctx, id) {
        return;
    }
    let stored = edit.get_ray_fire();
    if !press_fire(ctx, !stored) {
        return;
    }
    edit.set_refused(true);
    pump(300);
    let again = Control::named("Load the Job Again").role(AccessibleRole::Button);
    match driving::press(ctx.app, again) {
        Ok(credit) => {
            let loaded = wait_until(SOON, || !edit.get_refused());
            credit.judge(loaded);
            if !ctx.expect(loaded, "job-loaded-again", "the job was not loaded again") {
                return;
            }
        }
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    }
    pump(300);
    let shown = fire_checked(ctx);
    ctx.expect(
        shown == Some(stored) && edit.get_ray_fire() == stored,
        "fire-follows-the-reload",
        format!("the box reads {shown:?}, the job says {stored}"),
    );
    if press_fire(ctx, !stored) {
        let shown = fire_checked(ctx);
        ctx.expect(
            shown == Some(!stored),
            "fire-turns-over",
            format!("after one press the box reads {shown:?}"),
        );
    }
    edit.invoke_cancel();
    jobs.set_panel_open(false);
    pump(200);
}

/// Types `text` key by key and expects no red message after any key.
fn type_keys_quietly(ctx: &mut Ctx<'_>, keys: &[&str]) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    for &key in keys {
        driving::stroke(ui.window(), key);
        pump(200);
        let message = ui.global::<JobEditModel>().get_message();
        ctx.expect(
            message.is_empty(),
            "no-error-while-typing",
            format!("after {key:?} the dialog says {message:?}"),
        );
    }
}

fn typing_a_small_step_shows_no_error(ctx: &mut Ctx<'_>) {
    if !open_video_edit(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let edit = ui.global::<JobEditModel>();
    let focused = driving::focus_field(ctx.app, step_field());
    if !ctx.expect(focused.is_ok(), "control-missing", format!("{focused:?}"))
        || !type_step(ctx, "")
    {
        return;
    }
    type_keys_quietly(ctx, &["0", ".", "2"]);
    ctx.expect(edit.get_can_save(), "save-after-0.2", "Save Changes is off after 0.2");
    type_keys_quietly(ctx, &["5"]);
    ctx.expect(edit.get_can_save(), "save-after-0.25", "Save Changes is off after 0.25");
    if !type_step(ctx, "") {
        return;
    }
    type_keys_quietly(ctx, &["0"]);
    driving::stroke(ui.window(), Key::Tab);
    pump(300);
    let message = edit.get_message();
    ctx.expect(
        message == "The tilt step must be between 0.01 and 5 degrees.",
        "error-after-leaving",
        format!("after Tab the dialog says {message:?}"),
    );
    edit.invoke_cancel();
    pump(200);
}

/// Queues two still jobs and opens the Render Jobs window. Returns whether both rows exist.
fn two_queued_jobs(ctx: &mut Ctx<'_>) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !template_design(ctx, Card::First) {
        return false;
    }
    if let Err(why) = super::coverage::overlay_states::jobs_with_rows(ctx.app) {
        return ctx.expect(false, "jobs-queued", why);
    }
    let rows = ui.global::<RenderJobsModel>().get_rows().row_count();
    ctx.expect(
        rows >= 2,
        "jobs-queued",
        format!("{rows} jobs were queued, two expected"),
    )
}

/// Opens Edit Render Job for job `id` and waits until it shows.
fn open_edit(ctx: &mut Ctx<'_>, id: i32) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ui.global::<RenderJobsModel>().invoke_edit_job(id);
    let edit = ui.global::<JobEditModel>();
    let opened = ctx.wait_for("edit-render-job-open", SOON, || edit.get_open());
    pump(300);
    opened
}

/// The distinct texts on screen that contain `part`.
fn texts_with(ctx: &Ctx<'_>, part: &str) -> BTreeSet<String> {
    ctx.app
        .main_view()
        .elements()
        .into_iter()
        .filter(|element| element.accessible_role() == Some(AccessibleRole::Text))
        .filter_map(|element| element.accessible_label())
        .map(|label| label.to_string())
        .filter(|label| label.contains(part))
        .collect()
}

fn edit_says_one_thing_about_a_missing_coordinator(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let Some(id) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    // Store the job as Remote Only, then open it again.
    if !open_edit(ctx, id) {
        return;
    }
    edit.set_compute_index(1);
    edit.invoke_edited();
    pump(200);
    edit.invoke_save(false);
    if !ctx.wait_for("remote-only-saved", SOON, || !edit.get_open()) || !open_edit(ctx, id) {
        return;
    }
    ctx.expect(
        edit.get_compute_index() == 1,
        "job-stored-remote-only",
        format!("the job reads compute index {}", edit.get_compute_index()),
    );
    let about = texts_with(ctx, "coordinator is set up");
    ctx.expect(
        about.len() == 1,
        "one-sentence-about-the-coordinator",
        format!("the dialog says {about:?}"),
    );
    let local = texts_with(ctx, "locally");
    ctx.expect(
        local.is_empty(),
        "no-promise-of-a-local-render",
        format!("the dialog says {local:?}"),
    );
    edit.invoke_cancel();
    jobs.set_panel_open(false);
    pump(200);
}

fn every_surface_names_a_job_by_the_same_number(ctx: &mut Ctx<'_>) {
    if !two_queued_jobs(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let Some(first) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        return;
    };
    jobs.invoke_delete_job(first);
    if !ctx.wait_for("first-job-deleted", SOON, || {
        jobs.get_rows().iter().all(|row| row.id != first)
    }) {
        return;
    }
    pump(300);
    let Some(n) = jobs.get_rows().row_data(0).map(|row| row.id) else {
        ctx.expect(false, "job-left", "no job is left after the deletion");
        return;
    };
    ctx.expect(
        n > 1,
        "job-keeps-its-number",
        format!("the job left is number {n}"),
    );
    let number = format!("Job {n}");
    ctx.expect(
        !ctx.app.main_view().by_label(&number).is_empty(),
        "row-number",
        format!("no row reads {number:?}"),
    );
    if open_edit(ctx, n) {
        let edit = ui.global::<JobEditModel>();
        let title = edit.get_title();
        ctx.expect(
            title.as_str() == number,
            "edit-title",
            format!("Edit Render Job is titled {title:?}"),
        );
        edit.invoke_cancel();
        pump(200);
    }
    jobs.invoke_open_copy_dialog(n);
    let copy = ui.global::<JobCopyModel>();
    if wait_until(SOON, || copy.get_open()) {
        ctx.expect(
            copy.get_job_id() == n,
            "copy-job-number",
            format!("Copy to Materials names job {}", copy.get_job_id()),
        );
        copy.invoke_cancel();
        pump(200);
    } else {
        ctx.expect(false, "copy-dialog-open", "the copy dialog did not open");
    }
    jobs.set_pick_view_mode(true);
    pump(300);
    let button = format!("Load the view of job {n}");
    ctx.expect(
        !ctx.app.main_view().by_label(&button).is_empty(),
        "pick-mode-number",
        format!("no button {button:?}"),
    );
    ctx.expect(
        ctx.app
            .main_view()
            .by_label("Load the view of job 1")
            .is_empty(),
        "no-list-place-as-number",
        "a button names the job by its place in the list",
    );
    jobs.set_pick_view_mode(false);
    jobs.set_panel_open(false);
    pump(200);
}
