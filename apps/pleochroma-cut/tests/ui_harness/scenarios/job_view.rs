//! Scenarios: the view of a render job in the live view.
//!
//! - `a_loaded_job_view_keeps_the_jobs_camera`: the banner changes the layout over the picture,
//!   and the job keeps its own camera; an untouched update writes nothing, and Back to My View
//!   brings the cutter's picture back.
//! - `the_stone_tab_of_a_job_view_offers_no_material`: every way to pick a material is refused.
//! - `an_effect_in_a_job_view_reaches_the_job`: an update takes a frosted girdle.
//! - `back_to_my_view_brings_the_whole_quality_back`: the preset picked in the view is gone.
//! - `the_material_list_may_change_during_a_job_view`: the material comes back by name.
//! - `the_haze_slider_of_a_job_view_starts_from_the_job`: the job's effects, then the cutter's.
//! - `an_orbit_does_not_lose_the_hdr_map_of_a_job`: the job's map lands after the camera moved,
//!   also while the library is held.
//! - `a_map_picked_in_a_job_view_survives_an_orbit`: a picked map lands after an orbit, and Clear
//!   wins over a pick on its way.
//! - `an_update_does_not_wait_for_a_held_library`: the write runs off the window thread.
//! - `update_follows_the_queue_without_a_timer`: an edit, a start and a pause switch Update.
//! - `a_refused_curve_measurement_is_said_once`: one message for a thread that does not start.
//! - `a_job_view_loads_while_the_library_is_held`: Load Job View reads off the window thread.
//! - `the_last_of_two_loads_shows`: a newer Load or an opened design drops the older answer.

mod loading;

use loading::{expect_saved_update, load_first_job, load_job, queue_job_views, wait_for_queued_update};

use super::{
    Scenario,
    editor::{Card, template_design},
    existing_install,
    followups::queue_video,
    hdr_lighting::{Map, load_and_wait, traces, write_map},
    render_queue::queue_small_still,
};
use crate::support::{
    self, Ctx,
    app::pump,
    driving,
    material_editor::{Values, save_new},
};
use pleochroma_cut::{
    EditorModel, HistoryModel, JobEditModel, MainWindow, RenderJobsModel, SettingsModel,
    ViewportModel,
    harness_routes::control::Control,
    harness_support::{self, ShownPicture},
};
use pleochroma_render_jobs::edit::EditRefusal;
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// How long a worker's answer or a layout may take.
const SOON: Duration = Duration::from_secs(20);

/// How long a held library stays held at most.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_loaded_job_view_keeps_the_jobs_camera",
            seed: existing_install,
            run: a_loaded_job_view_keeps_the_jobs_camera,
        },
        Scenario {
            name: "the_stone_tab_of_a_job_view_offers_no_material",
            seed: existing_install,
            run: the_stone_tab_of_a_job_view_offers_no_material,
        },
        Scenario {
            name: "an_effect_in_a_job_view_reaches_the_job",
            seed: existing_install,
            run: an_effect_in_a_job_view_reaches_the_job,
        },
        Scenario {
            name: "back_to_my_view_brings_the_whole_quality_back",
            seed: existing_install,
            run: back_to_my_view_brings_the_whole_quality_back,
        },
        Scenario {
            name: "the_material_list_may_change_during_a_job_view",
            seed: existing_install,
            run: the_material_list_may_change_during_a_job_view,
        },
        Scenario {
            name: "the_haze_slider_of_a_job_view_starts_from_the_job",
            seed: existing_install,
            run: the_haze_slider_of_a_job_view_starts_from_the_job,
        },
        Scenario {
            name: "an_orbit_does_not_lose_the_hdr_map_of_a_job",
            seed: existing_install,
            run: an_orbit_does_not_lose_the_hdr_map_of_a_job,
        },
        Scenario {
            name: "a_map_picked_in_a_job_view_survives_an_orbit",
            seed: existing_install,
            run: a_map_picked_in_a_job_view_survives_an_orbit,
        },
        Scenario {
            name: "an_update_does_not_wait_for_a_held_library",
            seed: existing_install,
            run: an_update_does_not_wait_for_a_held_library,
        },
        Scenario {
            name: "update_follows_the_queue_without_a_timer",
            seed: existing_install,
            run: update_follows_the_queue_without_a_timer,
        },
        Scenario {
            name: "a_refused_curve_measurement_is_said_once",
            seed: existing_install,
            run: a_refused_curve_measurement_is_said_once,
        },
        Scenario {
            name: "a_job_view_loads_while_the_library_is_held",
            seed: existing_install,
            run: loading::a_job_view_loads_while_the_library_is_held,
        },
        Scenario {
            name: "the_last_of_two_loads_shows",
            seed: existing_install,
            run: loading::the_last_of_two_loads_shows,
        },
    ]
}

/// Presses Update and waits until it is told. Returns the texts and kinds said.
fn update_and_wait(ctx: &mut Ctx<'_>) -> Option<Vec<(String, String)>> {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    ui.global::<RenderJobsModel>().invoke_update_job_from_view();
    if !ctx.wait_for("the update is told", SOON, || {
        !harness_support::messages_since(mark).is_empty()
    }) {
        return None;
    }
    Some(
        harness_support::messages_since(mark)
            .into_iter()
            .map(|message| (message.text, message.kind))
            .collect(),
    )
}

/// Queues a still lit by `map`, takes the map off again and returns the job's id.
fn still_lit_by(ctx: &mut Ctx<'_>, map: &Map) -> Option<i32> {
    if !open_design(ctx) {
        return None;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !load_and_wait(ctx, &ui, map) {
        return None;
    }
    let id = queue_small_still(ctx, SOON)?;
    ui.global::<ViewportModel>().invoke_env_map_clear();
    pump(300);
    Some(id)
}

/// The map of a job is shown although the camera moved while it was decoded, and the update
/// asks no question about it. Fails when a camera move voids the map.
fn an_orbit_does_not_lose_the_hdr_map_of_a_job(ctx: &mut Ctx<'_>) {
    let Some(map) = write_map(ctx, "job_view_a.hdr", 0x40) else {
        return;
    };
    let Some(id) = still_lit_by(ctx, &map) else {
        return;
    };
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let gate = harness_support::JOB_HDR_ANSWERS.hold_next();
    jobs.invoke_load_job_view(id);
    if !ctx.wait_for("the job's view shows", SOON, || jobs.get_job_view_id() == id) {
        return;
    }
    ui.global::<ViewportModel>().invoke_camera_orbit(40.0, 10.0);
    pump(300);
    if !ctx.wait_for("the map waits at the gate", SOON, || gate.parked() == 1) {
        return;
    }
    let library = harness_support::hold_design_library(HOLD_LIMIT);
    let held = library.is_some();
    gate.release();
    let shown = ctx.wait_for("the job's map is traced", SOON, || traces(&map));
    drop(library);
    ctx.expect(held, "library-hold", "the design library could not be held");
    ctx.expect(shown, "job-map-after-orbit", "the job's map was thrown away");
    ctx.expect(
        jobs.get_job_view_notes().row_count() == 0,
        "job-map-without-note",
        "the banner has a note about the map",
    );
    if !ctx.wait_for("the update is offered", SOON, || jobs.get_job_view_can_update()) {
        return;
    }
    let Some(said) = update_and_wait(ctx) else {
        return;
    };
    ctx.expect(
        said.iter()
            .any(|(text, _)| text == &format!("Job {id} now shows this view.")),
        "job-map-no-question",
        format!("{said:?}"),
    );
}

/// A picked map lands after an orbit, and Clear wins over a pick on its way.
fn a_map_picked_in_a_job_view_survives_an_orbit(ctx: &mut Ctx<'_>) {
    let (Some(first), Some(second)) = (
        write_map(ctx, "job_view_first.hdr", 0x20),
        write_map(ctx, "job_view_second.hdr", 0x60),
    ) else {
        return;
    };
    if !load_first_job(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    harness_support::queue_picker_path(second.text());
    viewport.invoke_env_map_choose();
    viewport.invoke_camera_orbit(40.0, 10.0);
    let picked = ctx.wait_for("the picked map is traced", SOON, || traces(&second));
    ctx.expect(picked, "picked-map-after-orbit", "the picked map was dropped");

    harness_support::queue_picker_path(first.text());
    viewport.invoke_env_map_choose();
    pump(50);
    viewport.invoke_env_map_clear();
    pump(1500);
    ctx.expect(
        harness_support::active_environment().is_some_and(|env| !env.has_map),
        "clear-wins",
        "a map is traced after Clear",
    );
}

/// The press returns while the library is held, and the window thread does no library work.
fn an_update_does_not_wait_for_a_held_library(ctx: &mut Ctx<'_>) {
    if !load_first_job(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let settings = ui.global::<SettingsModel>();
    let id = jobs.get_job_view_id();
    settings.set_exposure_val(1.5);
    settings.invoke_exposure_changed(1.5);
    pump(300);
    if !wait_for_queued_update(ctx, &jobs, id) {
        return;
    }
    let _ = harness_support::take_window_thread_work();
    let library = harness_support::hold_design_library(HOLD_LIMIT);
    let held = library.is_some();
    let mark = harness_support::message_mark();
    jobs.invoke_update_job_from_view();
    let reason = jobs.get_job_view_update_reason();
    let work = harness_support::take_window_thread_work();
    drop(library);
    ctx.expect(held, "library-hold", "the design library could not be held");
    ctx.expect(
        reason == "Saving the job...",
        "saving-said",
        format!("the reason line reads {reason:?}"),
    );
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    if !expect_saved_update(ctx, &jobs, id, mark) {
        return;
    }
    ctx.wait_for("the update is offered again", SOON, || {
        jobs.get_job_view_id() == id && jobs.get_job_view_can_update()
    });
}

/// Every change of what runs or what is stored reaches the button by itself.
fn update_follows_the_queue_without_a_timer(ctx: &mut Ctx<'_>) {
    const EDITED: &str =
        "This job was edited after its view was loaded. Load the job view again to update it.";
    if !load_first_job(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let id = jobs.get_job_view_id();
    jobs.invoke_edit_job(id);
    if !ctx.wait_for("Edit Render Job opens", SOON, || edit.get_open()) {
        return;
    }
    edit.set_label("Renamed Job".into());
    edit.invoke_edited();
    pump(300);
    edit.invoke_save(false);
    if !ctx.wait_for("the update is off for the edit", SOON, || {
        jobs.get_job_view_update_reason() == EDITED
    }) {
        return;
    }
    edit.invoke_cancel();
    jobs.invoke_load_job_view(id);
    if !ctx.wait_for("the view is loaded again", SOON, || jobs.get_job_view_can_update()) {
        return;
    }
    let hold = harness_support::hold_render_jobs();
    jobs.invoke_start_queue();
    let off = ctx.wait_for("the update is off while the job renders", SOON, || {
        jobs.get_job_view_update_reason() == EditRefusal::RUNNING_SENTENCE
    });
    jobs.invoke_pause_queue();
    jobs.invoke_pause_job(id);
    drop(hold);
    if !off
        || !ctx.wait_for("the update is on after the pause", SOON, || {
            jobs.get_job_view_can_update()
        })
    {
        return;
    }
    let Some(said) = update_and_wait(ctx) else {
        return;
    };
    ctx.expect(
        said.iter()
            .any(|(text, _)| text == "This view already matches the job; nothing was changed."),
        "paused-job-takes-the-update",
        format!("{said:?}"),
    );
}

/// Queues a tilt video with an overlay and shows its view.
fn load_video_with_overlay(ctx: &mut Ctx<'_>) -> bool {
    if !open_design(ctx) {
        return false;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let Some(id) = queue_video(&ui) else {
        return ctx.expect(false, "video-job", "no tilt video job could be queued");
    };
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    jobs.invoke_edit_job(id);
    if !ctx.wait_for("Edit Render Job opens", SOON, || {
        edit.get_open() && !edit.get_measuring_curves()
    }) {
        return false;
    }
    edit.set_overlay_brilliance(true);
    edit.invoke_edited();
    pump(300);
    if !ctx.wait_for("the curves are measured", Duration::from_secs(60), || {
        !edit.get_measuring_curves() && edit.get_can_save()
    }) {
        return false;
    }
    edit.invoke_save(false);
    // The job is written off the window thread and the dialog closes when it has been: a view
    // loaded before that shows the job as it was, and is then out of date.
    if !ctx.wait_for("the job is saved", SOON, || !edit.get_open()) {
        return false;
    }
    jobs.invoke_load_job_view(id);
    ctx.wait_for("the video's view shows", SOON, || jobs.get_job_view_id() == id)
}

/// A refused thread "job-curves" is one error, and Update is on again.
fn a_refused_curve_measurement_is_said_once(ctx: &mut Ctx<'_>) {
    const ERROR: &str =
        "The curves could not be measured: the worker thread could not be created (refused by the UI harness).";
    if !load_video_with_overlay(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let settings = ui.global::<SettingsModel>();
    let wanted = !settings.get_girdle_frosted();
    settings.set_girdle_frosted(wanted);
    settings.invoke_girdle_frosted_changed(wanted);
    pump(300);
    if !ctx.wait_for("the update is offered", SOON, || jobs.get_job_view_can_update()) {
        return;
    }
    let id = jobs.get_job_view_id();
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("job-curves");
    let Some(said) = update_and_wait(ctx) else {
        return;
    };
    let refused = ctx.expect(
        fault.reached()
            && matches!(said.as_slice(), [(text, kind)] if text == ERROR && kind == "error"),
        "measurement-said-once",
        format!("{said:?}"),
    );
    drop(fault);
    if !refused || !ctx.expect_message(mark, "error", ERROR)
        || !ctx.wait_for("Update can be retried after the refusal", SOON, || {
            jobs.get_job_view_id() == id && jobs.get_job_view_can_update()
        })
    {
        return;
    }
    let Some(retried) = update_and_wait(ctx) else {
        return;
    };
    let success = format!("Job {id} now shows this view.");
    ctx.expect(
        matches!(retried.as_slice(), [(text, kind)] if text == &success && kind == "info")
            && jobs.get_job_view_id() == id
            && harness_support::messages_since(mark)
                .iter()
                .filter(|message| message.kind == "error" && message.text == ERROR)
                .count() == 1,
        "measurement-retried",
        format!("retry of Job {id}: {retried:?}"),
    );
    ctx.check_health("retry the job curve measurement");
}

/// Ends the job view and waits for the cutter's own picture.
fn back_to_my_view(ctx: &mut Ctx<'_>) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.invoke_back_to_my_view();
    ctx.wait_for("the job view ends", SOON, || jobs.get_job_view_id() < 0)
}

/// The three ways to pick a material leave the job's picture alone.
fn the_stone_tab_of_a_job_view_offers_no_material(ctx: &mut Ctx<'_>) {
    const REFUSAL: &str = "This picture shows a render job. To change its material, press Edit... in the job's row of the Render Jobs window.";
    if !load_first_job(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let Some(kept) = picture(ctx) else {
        return;
    };
    let index = viewport.get_selected_material_index();
    // The name in the list at the picked place: a save moves the places, not the name.
    let listed = || {
        usize::try_from(viewport.get_selected_material_index())
            .ok()
            .and_then(|row| viewport.get_material_options().row_data(row))
    };
    let picked = listed();
    let unchanged = || {
        harness_support::shown_picture().is_some_and(|now| now.material == kept.material)
            && viewport.get_selected_material_index() == index
    };
    ctx.expect(
        kept.material != "Quartz",
        "job-material-setup",
        "the job is in Quartz already",
    );

    let mark = harness_support::message_mark();
    viewport.invoke_library_material_chosen("Quartz".into());
    pump(300);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.last()
            .is_some_and(|last| last.kind == "info" && last.text == REFUSAL),
        "job-pick-refused",
        format!("{said:?}"),
    );
    ctx.expect(unchanged(), "job-pick-picture", "the pick changed the job's picture");

    let answer = ui
        .global::<EditorModel>()
        .invoke_apply_named_material("Quartz".into(), 0.0);
    pump(300);
    ctx.expect(answer == 3, "job-apply-code", format!("the answer is {answer}"));
    ctx.expect(unchanged(), "job-apply-picture", "the apply changed the job's picture");

    save_and_apply_keeps_the_job(ctx, &kept.material);
    let now = listed();
    ctx.expect(
        now == picked,
        "job-save-list",
        format!("the list names {now:?}, before {picked:?}"),
    );
}

/// Save & Apply in the Material Editor stores the material and leaves the job's `material` shown.
fn save_and_apply_keeps_the_job(ctx: &mut Ctx<'_>, material: &str) {
    const SAVED: &str = "Saved custom material 'Job Probe' (SG 3.50)";
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    let values = Values {
        gravity: 3.5,
        apply: true,
        ..Values::default()
    };
    let saved = save_new(&ui, "Job Probe", &values);
    ctx.expect(saved, "job-save", "the material was not stored");
    let told = ctx.wait_for("the save is told", SOON, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text == SAVED)
    });
    let said = harness_support::messages_since(mark);
    ctx.expect(
        told && !said.iter().any(|message| message.text.contains("and applied")),
        "job-save-message",
        format!("{said:?}"),
    );
    ctx.expect(
        harness_support::shown_picture().is_some_and(|now| now.material == material),
        "job-save-picture",
        "Save & Apply changed the job's material",
    );
}

/// A frosted girdle set in the view is in the job afterwards.
fn an_effect_in_a_job_view_reaches_the_job(ctx: &mut Ctx<'_>) {
    if !load_first_job(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let settings = ui.global::<SettingsModel>();
    let id = jobs.get_job_view_id();
    let wanted = !settings.get_girdle_frosted();
    settings.set_girdle_frosted(wanted);
    settings.invoke_girdle_frosted_changed(wanted);
    if !wait_for_queued_update(ctx, &jobs, id) {
        return;
    }
    let mark = harness_support::message_mark();
    jobs.invoke_update_job_from_view();
    if !expect_saved_update(ctx, &jobs, id, mark) || !back_to_my_view(ctx) {
        return;
    }
    jobs.invoke_load_job_view(id);
    if !ctx.wait_for("the job's view shows again", SOON, || jobs.get_job_view_id() == id) {
        return;
    }
    ctx.expect(
        settings.get_girdle_frosted() == wanted,
        "job-effect-kept",
        "the job did not take the girdle",
    );
}

/// The quality picked in a job view leaves no trace.
fn back_to_my_view_brings_the_whole_quality_back(ctx: &mut Ctx<'_>) {
    if !open_design(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let settings = ui.global::<SettingsModel>();
    settings.invoke_quality_preset_selected(0);
    pump(300);
    if !load_first_job(ctx) {
        return;
    }
    settings.invoke_quality_preset_selected(2);
    pump(300);
    if !back_to_my_view(ctx) {
        return;
    }
    pump(300);
    let Some(back) = picture(ctx) else {
        return;
    };
    ctx.expect(
        back.size == (640, 480) && back.target_samples == 64 && back.max_bounces == 12,
        "job-quality-picture",
        format!("{back:?}"),
    );
    let controls = (
        settings.get_target_samples_count(),
        settings.get_resolution_width(),
        settings.get_resolution_height(),
        settings.get_bounce_count(),
        settings.get_quality_preset_index(),
    );
    ctx.expect(
        controls == (64, 640, 480, 12, 0),
        "job-quality-controls",
        format!("{controls:?}"),
    );
}

/// A material saved during the view moves the list, and the design's material keeps its name.
fn the_material_list_may_change_during_a_job_view(ctx: &mut Ctx<'_>) {
    if !open_design(ctx) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>()
        .invoke_apply_named_material("Sapphire".into(), 0.0);
    pump(500);
    if !load_first_job(ctx) {
        return;
    }
    let values = Values {
        gravity: 3.5,
        ..Values::default()
    };
    let saved = save_new(&ui, "Aaa First", &values);
    ctx.expect(saved, "job-list-save", "the material was not stored");
    if !back_to_my_view(ctx) {
        return;
    }
    pump(500);
    let name = ui.global::<ViewportModel>().get_traced_material_name();
    ctx.expect(
        name == "Sapphire"
            && harness_support::shown_picture().is_some_and(|now| now.material == "Sapphire"),
        "job-material-name",
        format!("the list names {name}"),
    );
}

/// The haze slider shows the job's haze while its view shows, and the design's afterwards.
fn the_haze_slider_of_a_job_view_starts_from_the_job(ctx: &mut Ctx<'_>) {
    if !open_design(ctx) {
        return;
    }
    // The jobs are queued from the clear stone.
    let Some([id, _]) = queue_job_views(ctx) else {
        return;
    };
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let settings = ui.global::<SettingsModel>();
    let jobs = ui.global::<RenderJobsModel>();
    // Position 0.5 is a haze of 0.5 on the slider's square scale.
    settings.invoke_stone_inclusion_edited(0.5);
    pump(600);
    let shows = |wanted: f32| (settings.get_inclusion_sigma_s() - wanted).abs() < 1e-4;
    if !ctx.wait_for("the design has its haze", SOON, || shows(0.5)) {
        return;
    }
    let steps = ui.global::<HistoryModel>().get_step_count();
    if !load_job(ctx, &jobs, id) {
        return;
    }
    ctx.expect(
        shows(0.0),
        "job-haze-shown",
        format!("the slider reads {}", settings.get_inclusion_sigma_s()),
    );
    settings.invoke_stone_inclusion_edited(0.1);
    pump(600);
    if !back_to_my_view(ctx) {
        return;
    }
    pump(600);
    ctx.expect(
        shows(0.5),
        "job-haze-back",
        format!("the slider reads {}", settings.get_inclusion_sigma_s()),
    );
    ctx.expect(
        ui.global::<HistoryModel>().get_step_count() == steps,
        "job-haze-history",
        "the job view added a History entry",
    );
}

/// Opens a template design, unless a design is open already.
fn open_design(ctx: &mut Ctx<'_>) -> bool {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>().get_has_design() || template_design(ctx, Card::First)
}

/// The picture on screen; its absence is a finding.
fn picture(ctx: &mut Ctx<'_>) -> Option<ShownPicture> {
    let shown = harness_support::shown_picture();
    ctx.expect(
        shown.is_some(),
        "job-view-picture",
        "there is no live picture to read",
    );
    shown
}

fn a_loaded_job_view_keeps_the_jobs_camera(ctx: &mut Ctx<'_>) {
    if !open_design(ctx) {
        return;
    }
    pump(500);
    let Some(own) = picture(ctx) else {
        return;
    };
    if !load_first_job(ctx) {
        return;
    }
    let kept = support::stays("the job's camera", Duration::from_millis(400), || {
        harness_support::shown_picture().is_some_and(|now| {
            now.job.is_some()
                && now.distance.to_bits() == own.distance.to_bits()
                && now.frame_shift.to_bits() == 0.0_f32.to_bits()
        })
    });
    let now = harness_support::shown_picture();
    ctx.expect(
        kept.is_ok(),
        "job-view-camera",
        format!("{kept:?}; queued from {own:?}, now {now:?}"),
    );

    let ui: MainWindow = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    if !ctx.wait_for("the update is offered", SOON, || jobs.get_job_view_can_update()) {
        return;
    }
    let mark = harness_support::message_mark();
    match driving::press(ctx.app, Control::named("Update Job from This View")) {
        Ok(credit) => credit.judge(ctx.expect_message(
            mark,
            "info",
            "This view already matches the job; nothing was changed.",
        )),
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            return;
        }
    }
    match driving::press(ctx.app, Control::named("Back to My View")) {
        Ok(credit) => {
            credit.judge(ctx.wait_for("the job view ends", SOON, || jobs.get_job_view_id() < 0));
        }
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            return;
        }
    }
    pump(500);
    let Some(back) = picture(ctx) else {
        return;
    };
    ctx.expect(
        back.job.is_none()
            && (back.distance - own.distance).abs() < 1e-3
            && (back.frame_shift - own.frame_shift).abs() < 1e-4,
        "own-camera-back",
        format!("before {own:?}, after Back to My View {back:?}"),
    );
}
