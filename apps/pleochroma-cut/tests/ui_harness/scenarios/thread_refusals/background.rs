//! Refused starts of background jobs that answer the window.

mod fixtures;
mod photos;
mod planner_jobs;
mod remote;
mod saved_plans;
mod restore;
mod script_export;
mod update;

use fixtures::round_lesson_fixture;
use planner_jobs::{
    a_refused_mesh_or_locate_job_leaves_its_window_free, a_refused_planner_result_action_leaves_the_result_available,
    a_refused_planner_setup_can_be_retried, plan_for_refusal, planner_error, planner_window,
};

use super::{CAUSE, Row, STEP_BOUND, run_row, toast_says};
use crate::{
    scenarios::{Scenario, editor::{Card, show_edit_tab, template_design}, existing_install},
    support::Ctx,
};
use pleochroma_cut::{BuildDesignModel, GuideModel, LibraryModel, PreferencesModel};
use pleochroma_cut::{
    EditorModel, LibrarySessionModel, MainWindow, MessageModel, PathBuilderModel, RenderJobsModel,
    harness_support,
};
use crate::scenarios::remote_tick_settings::offline_coordinator;
use pleochroma_cut::SettingsModel;
use slint::{ComponentHandle, Model};
use std::cell::Cell;

/// The refusals that have to run before any scenario starts the thread they refuse.
pub(super) fn first_scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_hdr_thread_is_told_and_the_next_load_works",
        seed: existing_install,
        run: a_refused_hdr_thread_is_told_and_the_next_load_works,
    }]
}

pub(super) fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![
        Scenario {
            name: "saving_the_coordinator_never_reads_the_disk_on_the_window_thread",
            seed: offline_coordinator,
            run: remote::saving_the_coordinator_never_reads_the_disk_on_the_window_thread,
        },
        Scenario {
            name: "a_refused_library_copy_leaves_session_export_available",
            seed: existing_install,
            run: a_refused_library_copy_leaves_session_export_available,
        },
        Scenario {
            name: "a_refused_library_session_thread_leaves_the_banner_free",
            seed: existing_install,
            run: a_refused_library_session_thread_leaves_the_banner_free,
        },
        Scenario {
            name: "a_refused_saved_hdr_decode_keeps_the_current_map",
            seed: existing_install,
            run: a_refused_saved_hdr_decode_keeps_the_current_map,
        },
        Scenario {
            name: "a_refused_mesh_or_locate_job_leaves_its_window_free",
            seed: existing_install,
            run: a_refused_mesh_or_locate_job_leaves_its_window_free,
        },
        Scenario {
            name: "a_refused_photo_read_ends_the_reading",
            seed: existing_install,
            run: photos::a_refused_photo_read_ends_the_reading,
        },
        Scenario {
            name: "a_refused_planner_setup_can_be_retried",
            seed: existing_install,
            run: a_refused_planner_setup_can_be_retried,
        },
        Scenario {
            name: "a_refused_saved_plan_job_keeps_the_typed_name",
            seed: existing_install,
            run: saved_plans::a_refused_saved_plan_job_keeps_the_typed_name,
        },
        Scenario {
            name: "a_refused_stone_orientation_is_told_in_the_planner",
            seed: existing_install,
            run: restore::a_refused_stone_orientation_is_told_in_the_planner,
        },
        Scenario {
            name: "a_refused_planner_result_action_leaves_the_result_available",
            seed: existing_install,
            run: a_refused_planner_result_action_leaves_the_result_available,
        },
        Scenario {
            name: "a_refused_render_job_can_be_restarted",
            seed: existing_install,
            run: a_refused_render_job_can_be_restarted,
        },
        Scenario {
            name: "a_refused_script_export_can_be_repeated",
            seed: existing_install,
            run: script_export::a_refused_script_export_can_be_repeated,
        },
        Scenario {
            name: "a_refused_manual_paths_open_ends_its_opening",
            seed: existing_install,
            run: a_refused_manual_paths_open_ends_its_opening,
        },
        Scenario {
            name: "a_refused_worker_request_does_not_hold_the_form",
            seed: existing_install,
            run: remote::a_refused_worker_request_does_not_hold_the_form,
        },
        Scenario {
            name: "a_refused_update_check_ends_and_can_be_repeated",
            seed: existing_install,
            run: update::a_refused_update_check_ends_and_can_be_repeated,
        },
        Scenario {
            name: "a_refused_lesson_ends_its_busy_state",
            seed: existing_install,
            run: a_refused_lesson_ends_its_busy_state,
        },
        Scenario {
            name: "a_refused_preferences_save_is_acknowledged",
            seed: existing_install,
            run: a_refused_preferences_save_is_acknowledged,
        },
    ];
    scenarios.extend(rough_color_scenarios());
    scenarios
}

/// Refusals while reading, restoring or preparing the rough color.
fn rough_color_scenarios() -> [Scenario; 3] {
    [
        Scenario {
            name: "a_refused_rough_color_step_can_be_retried",
            seed: existing_install,
            run: a_refused_rough_color_step_can_be_retried,
        },
        Scenario {
            name: "the_rough_color_restore_survives_a_refused_thread",
            seed: existing_install,
            run: restore::the_rough_color_restore_survives_a_refused_thread,
        },
        Scenario {
            name: "a_refused_rough_color_read_is_told_in_the_planner",
            seed: existing_install,
            run: restore::a_refused_rough_color_read_is_told_in_the_planner,
        },
    ]
}

fn a_refused_rough_color_step_can_be_retried(ctx: &mut Ctx<'_>) {
    use crate::scenarios::rough_color_fit::{
        open_seeded_plan, open_wizard, prepare_synthetic_photos, relaunch_with_samples,
    };
    use pleochroma_cut::harness_support::rough_color;

    if !relaunch_with_samples(ctx) {
        return;
    }
    let Some(planner) = open_seeded_plan(ctx) else {
        return;
    };
    let Some(wizard) = open_wizard(ctx, &planner) else {
        return;
    };
    if !prepare_synthetic_photos(ctx, &wizard) {
        return;
    }
    run_row(ctx, &Row {
        thread: "rough-color-job",
        start: &|| wizard.invoke_prepare(),
        told: &|| rough_color::read().is_some_and(|r| r.error.contains(CAUSE)),
        free: &|| rough_color::read().is_some_and(|r| !r.busy),
        again: &|| {
            rough_color::read()
                .is_some_and(|r| !r.busy && r.error.is_empty() && r.original_views >= 2)
        },
    });
}

fn a_refused_manual_paths_open_ends_its_opening(ctx: &mut Ctx<'_>) {
    const CULET: i32 = 1;
    const IDLE: i32 = 0;
    const OPENING: i32 = 1;
    const READY: i32 = 2;
    const REFUSED: i32 = 3;

    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let builder = ui.global::<PathBuilderModel>();
    if !ctx.wait_for("the template is solved", STEP_BOUND, || !editor.get_solve_running()) {
        return;
    }
    let opening = Cell::new(false);
    run_row(ctx, &Row {
        thread: "manual-paths-open",
        start: &|| {
            builder.invoke_builder_open(CULET, -1);
            opening.set(builder.get_builder_status() == OPENING);
        },
        told: &|| opening.get() && toast_says(&ui, "The command could not start"),
        free: &|| builder.get_builder_status() == IDLE,
        again: &|| {
            opening.get()
                && builder.get_builder_kind() == CULET
                && matches!(builder.get_builder_status(), READY | REFUSED)
        },
    });
    builder.invoke_builder_cancel();
}

/// Starts the app on a library of a newer build, so that the start is blocked.
fn blocked_start(ctx: &mut Ctx<'_>, file: &str) -> Option<MainWindow> {
    use crate::support::library_source::relaunch_with_database;

    let source = ctx.scratch_file(file);
    let seeded = rusqlite::Connection::open(&source).and_then(|db| {
        db.execute_batch(
            "CREATE TABLE library_writer (id INTEGER PRIMARY KEY, min_generation INTEGER);
             INSERT INTO library_writer VALUES (1, 99999);",
        )
    });
    if let Err(error) = seeded {
        ctx.expect(false, "temporary-library-fixture", format!("Could not seed the library: {error}"));
        return None;
    }
    if let Err(error) = relaunch_with_database(ctx, &source) {
        ctx.expect(false, "temporary-library-relaunch", error);
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let blocked = ui.global::<LibrarySessionModel>().get_blocked();
    ctx.expect(blocked, "temporary-library-blocked", "the newer library did not request consent")
        .then_some(ui)
}

fn a_refused_library_session_thread_leaves_the_banner_free(ctx: &mut Ctx<'_>) {
    let Some(ui) = blocked_start(ctx, "refusal-session-library.sqlite") else {
        return;
    };
    let model = ui.global::<LibrarySessionModel>();
    if !run_row(ctx, &Row {
        thread: "library-session-retry",
        start: &|| model.invoke_retry(),
        told: &|| {
            let text = model.get_original_result();
            text.starts_with("The library could not be tried") && text.contains(CAUSE)
        },
        free: &|| !model.get_checking(),
        again: &|| {
            !model.get_checking()
                && model.get_original_result() == "Tried again. The library still cannot be opened."
        },
    }) {
        return;
    }
    if !run_row(ctx, &Row {
        thread: "library-session-temporary",
        start: &|| model.invoke_acknowledge(),
        told: &|| {
            let text = model.get_result();
            text.starts_with("The temporary library could not be opened") && text.contains(CAUSE)
        },
        free: &|| !model.get_preparing(),
        again: &|| !model.get_preparing() && model.get_temporary(),
    }) {
        return;
    }
    run_row(ctx, &Row {
        thread: "library-session-probe",
        start: &|| model.invoke_retry(),
        told: &|| {
            let text = model.get_original_result();
            text.starts_with("The original library could not be tried") && text.contains(CAUSE)
        },
        free: &|| !model.get_checking(),
        again: &|| !model.get_checking() && model.get_original_result().contains("newer Pleochroma"),
    });
}

fn a_refused_library_copy_leaves_session_export_available(ctx: &mut Ctx<'_>) {
    let Some(ui) = blocked_start(ctx, "refusal-newer-library.sqlite") else {
        return;
    };
    let model = ui.global::<LibrarySessionModel>();
    model.invoke_acknowledge();
    if !ctx.wait_for("temporary library consent", STEP_BOUND, || model.get_temporary()) {
        return;
    }
    let target = ctx.scratch_file("refusal-library-copy.sqlite");
    run_row(ctx, &Row {
        thread: "library-session-export",
        start: &|| {
            harness_support::queue_picker_path(target.clone());
            model.invoke_export_copy();
        },
        told: &|| {
            let text = model.get_result();
            text.starts_with("Could not export the temporary library") && text.contains(CAUSE)
        },
        free: &|| !model.get_busy() && !target.exists(),
        again: &|| !model.get_busy() && target.is_file() && model.get_result().starts_with("Exported a library copy"),
    });
    harness_support::clear_picker_answers();
}

fn a_refused_saved_hdr_decode_keeps_the_current_map(ctx: &mut Ctx<'_>) {
    const WARNING: &str = "This design's saved lighting uses an HDR map that could not be loaded (the program could not start the work). The current environment is kept.";
    use crate::{
        scenarios::{files::save_as, hdr_lighting::{
            another_template, load_and_wait, template, traces, use_for_design, write_map,
        }},
        support::app::pump,
    };

    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (Some(saved), Some(normal)) = (
        write_map(ctx, "refusal-saved.hdr", 0xc0),
        write_map(ctx, "refusal-normal.hdr", 0x40),
    ) else {
        return;
    };
    if !load_and_wait(ctx, &ui, &saved) {
        return;
    }
    let Some(path) = save_as(ctx, "refusal-saved-lighting.psdd") else {
        return;
    };
    if !(use_for_design(ctx, &ui) && another_template(ctx, Card::Last) && load_and_wait(ctx, &ui, &normal)) {
        return;
    }

    let editor = ui.global::<EditorModel>();
    let message = ui.global::<MessageModel>();
    let opened = Cell::new(0);
    let mark = harness_support::message_mark();
    run_row(ctx, &Row {
        thread: "design-lighting-hdr",
        start: &|| {
            opened.set(harness_support::opened_designs().len());
            harness_support::queue_picker_path(path.clone());
            editor.invoke_open_native();
            pump(150);
            if editor.get_unsaved_dialog_open() {
                editor.invoke_unsaved_dialog_discard();
            }
        },
        told: &|| {
            harness_support::opened_designs().len() > opened.get()
                && message.get_kind() == "warning"
                && message.get_text() == WARNING
        },
        free: &|| traces(&normal),
        again: &|| harness_support::opened_designs().len() > opened.get() && traces(&saved),
    });
    super::expect_exact_message(ctx, mark, "warning", WARNING);
    harness_support::clear_picker_answers();
}

fn a_refused_render_job_can_be_restarted(ctx: &mut Ctx<'_>) {
    if !crate::scenarios::hdr_lighting::template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    crate::scenarios::render_queue::use_cpu_for_queue_fixture(&ui);
    let jobs = ui.global::<RenderJobsModel>();
    let output = ctx.scratch_file("refused-render-output");
    if let Err(error) = std::fs::create_dir_all(&output) {
        ctx.expect(false, "render-job-fixture", format!("Could not create the output directory: {error}"));
        return;
    }
    if !ctx.expect(
        jobs.get_rows().row_count() == 0 && !jobs.get_queue_running() && !jobs.get_job_running(),
        "render-job-fixture",
        "the isolated render queue is not empty and stopped",
    ) {
        return;
    }
    harness_support::queue_picker_path(output.clone());
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    let queued = ctx.wait_for("the small still is the only waiting job", STEP_BOUND, || {
        jobs.get_rows().row_count() == 1 && jobs.get_can_start_queue()
    });
    let picker_used = harness_support::pending_picker_answers() == 0;
    harness_support::clear_picker_answers();
    if !queued {
        return;
    }
    let Some(initial) = jobs.get_rows().row_data(0) else {
        ctx.expect(false, "render-job-fixture", "the waiting job disappeared");
        return;
    };
    if !ctx.expect(
        picker_used && initial.state_word == "queued" && initial.error_text.is_empty(),
        "render-job-fixture",
        format!("picker consumed {picker_used}, initial state {:?}, error {:?}", initial.state_word, initial.error_text),
    ) {
        return;
    }

    let id = initial.id;
    let row = || jobs.get_rows().iter().find(|job| job.id == id);
    let failure = format!("The render could not be started: {CAUSE} (refused by the UI harness).");
    let notice = format!("Render job \"{}\" failed: {failure}", initial.label);
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_thread("render-job");
    jobs.invoke_start_queue();
    let stopped = ctx.wait_for("the refused still is stopped and restartable", STEP_BOUND, || {
        fault.reached()
            && !jobs.get_job_running()
            && !jobs.get_queue_running()
            && row().is_some_and(|job| {
                job.state_word == "failed" && job.error_text == failure && job.can_restart
            })
    });
    drop(fault);
    let said = super::expect_exact_message(ctx, mark, "error", &notice)
        && ctx.expect(
            harness_support::message_after(mark, "error", &notice)
                .is_some_and(|message| message.window == "MainWindow"),
            "render-job-refusal-owner",
            "the refusal did not belong to MainWindow",
        );
    if !stopped || !said || !expect_stored_render(ctx, id, &output, Some(&failure)) {
        return;
    }
    jobs.invoke_restart_job(id);
    if !ctx.wait_for("Restart puts that same still back in the queue", STEP_BOUND, || {
        !jobs.get_job_running()
            && !jobs.get_queue_running()
            && jobs.get_can_start_queue()
            && row().is_some_and(|job| {
                job.state_word == "queued" && !job.can_restart && job.error_text.is_empty()
            })
    }) {
        return;
    }
    jobs.invoke_start_queue();
    if ctx.wait_for("the restarted still is finished and can be shown", STEP_BOUND, || {
        !jobs.get_job_running()
            && !jobs.get_queue_running()
            && row().is_some_and(|job| job.state_word == "done" && job.primary_action == 3)
    }) {
        expect_stored_render(ctx, id, &output, None);
    }
}

/// Reads the job and its output off the window thread after the controller publishes the row.
fn expect_stored_render(ctx: &mut Ctx<'_>, id: i32, folder: &std::path::Path, failure: Option<&str>) -> bool {
    use pleochroma_vault::{db::sqlite::Database, model::render_job::{RenderJobKind, RenderJobState}};

    let database = harness_support::database_path();
    let folder = folder.to_path_buf();
    let failure = failure.map(str::to_owned);
    let worker = std::thread::Builder::new().name("read-render-job".into()).spawn(move || {
        let path = database.to_str().ok_or("the fixture library path is not UTF-8")?;
        let library = Database::open_read_only(path).map_err(|_| "the fixture library did not open")?;
        let job = library.get_render_job(i64::from(id)).map_err(|_| "the stored still job could not be read")?
            .ok_or("the stored still job is absent")?;
        let row = job.meta;
        let output = std::path::Path::new(&row.output_path);
        let same_folder = output.parent() == Some(folder.as_path());
        let wrote_result = row.result_path.is_some();
        let same_output = row.result_path.as_deref() == Some(row.output_path.as_str());
        let matches = if let Some(failure) = failure {
            row.state == RenderJobState::Failed
                && row.error_text.as_deref() == Some(failure.as_str())
                && row.frames_done == 0
                && !wrote_result
                && !output.try_exists().map_err(|_| "the expected output could not be inspected")?
        } else {
            row.state == RenderJobState::Done
                && row.error_text.is_none()
                && row.frames_done == 1
                && same_output
                && image::open(output).is_ok_and(|picture| (picture.width(), picture.height()) == (32, 32))
        };
        if row.job_id == i64::from(id)
            && row.kind == RenderJobKind::Still
            && row.frames_total == 1
            && same_folder
            && matches
        {
            Ok(())
        } else {
            Err(format!(
                "job {}: {:?} {:?}, frames {}/{}, picked folder {same_folder}, stored result {wrote_result}, expected result path {same_output}, state and output match {matches}",
                row.job_id, row.kind, row.state, row.frames_done, row.frames_total,
            ))
        }
    });
    let result = worker.map_err(|why| why.to_string()).and_then(|worker| {
        crate::support::reach("the stored still job can be read", STEP_BOUND, || worker.is_finished())?;
        worker.join().map_err(|_| "the job readback panicked".to_owned())?
    });
    match result {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "render-job-readback", why),
    }
}

fn a_refused_lesson_ends_its_busy_state(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&[round_lesson_fixture()]) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some(entry) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "lesson-fixture", "the lesson fixture is missing from the library");
        return;
    };
    let lesson = ui.global::<BuildDesignModel>();
    let guide = ui.global::<GuideModel>();
    for (thread, message) in [
        ("build-lesson-read", "The lesson could not be started"),
        ("build-lesson", "The lesson could not be built"),
    ] {
        if !run_row(ctx, &Row {
            thread,
            start: &|| lesson.invoke_start(entry.id),
            told: &|| toast_says(&ui, message),
            free: &|| !lesson.get_busy(),
            again: &|| !lesson.get_busy() && guide.get_open() && guide.get_guide_id().starts_with("build:"),
        }) {
            return;
        }
        guide.invoke_close();
        if !ctx.wait_for("the generated lesson closes", STEP_BOUND, || !guide.get_open()) {
            return;
        }
    }
}

/// A refused start of the HDR loader's thread is told, and the next Load works. The thread
/// stays once it runs, so this scenario is the first of the run that loads a map.
fn a_refused_hdr_thread_is_told_and_the_next_load_works(ctx: &mut Ctx<'_>) {
    use crate::scenarios::hdr_lighting::{load, template, traces, write_map};

    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(map) = write_map(ctx, "hdr_a.hdr", 0x40) else {
        return;
    };
    run_row(
        ctx,
        &Row {
            thread: "hdr-decode",
            start: &|| load(&ui, &map),
            told: &|| {
                ui.get_toast_message()
                    .starts_with("The HDR map could not be loaded: ")
                    && toast_says(&ui, "The HDR map could not be loaded")
            },
            free: &|| !ui.global::<SettingsModel>().get_env_map_loaded(),
            again: &|| traces(&map),
        },
    );
    ctx.check_health("refused HDR thread");
}

fn a_refused_preferences_save_is_acknowledged(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    run_row(ctx, &Row {
        thread: "preferences-save-ack",
        start: &|| prefs.invoke_reset_tutorials(),
        told: &|| {
            let text = prefs.get_tutorial_feedback();
            text.starts_with("Could not save the change") && text.contains(CAUSE)
        },
        free: &|| prefs.get_tutorial_feedback_is_error(),
        again: &|| {
            !prefs.get_tutorial_feedback_is_error()
                && prefs.get_tutorial_feedback() == "Tutorial progress was reset."
        },
    });
}
