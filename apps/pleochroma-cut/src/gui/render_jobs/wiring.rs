//! The Slint side of the render queue: the callbacks of `RenderJobsModel`, and writing the
//! rows, the queue line, the chip and the script facts into it.
//!
//! The callbacks only forward to the controller or to the "Add to Queue" and script
//! export modules; every decision lives in plain Rust beside them (see [`super::rows`] and
//! [`super::controller`]).

use super::{
    capture_still, capture_video,
    controller::{JobController, install, with_controller},
    rows::pick_mode_after_publish,
    script_export,
};
use crate::{
    MainWindow, RenderJobRow, RenderJobsModel,
    bridge::render_thread::RenderContext,
    gui::{
        model_sync::{RowSync, kept_id, sync_rows},
        render::render_export::request::StillArgs,
        tutorial_events::raise_weak,
    },
    settings::{SettingsPersister, WorkerSettings},
};
use pleochroma_editor::guide::viewing_events::RENDER_JOBS_OPENED;
use pleochroma_render_jobs::{
    rows::{QueueView, RowFlag, RowView},
    state::JobCommand,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::Cell,
    rc::Rc,
    sync::{Arc, Mutex},
};

/// What "Add to Queue" and the script export need from the app: shared handles, cloned
/// into each callback.
#[derive(Clone)]
pub(super) struct Deps {
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) settings_store: Arc<SettingsPersister>,
    /// The live mesh radius a preset's camera distance is clamped against (see
    /// `render_export::preset_maps::fan_out_jobs`).
    pub(super) mesh_bounding_radius: Arc<Mutex<f64>>,
    /// Set while "Add to Queue" adds a video job, so a second click adds no second one.
    pub(super) adding_video: Rc<Cell<bool>>,
}

/// Sets up the render queue: marks a job the last session left running as paused (a job
/// another Pleochroma window still renders holds its claim and is left alone), creates
/// the controller, wires `RenderJobsModel`, and shows the waiting jobs in the header chip.
pub fn setup_render_jobs(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    mesh_bounding_radius: &Arc<Mutex<f64>>,
) {
    install(Rc::new(JobController::new(
        ui.as_weak(),
        Arc::clone(db),
        Arc::clone(render_ctx),
        Arc::clone(settings_store),
    )));
    let deps = Deps {
        render_ctx: Arc::clone(render_ctx),
        settings_store: Arc::clone(settings_store),
        mesh_bounding_radius: Arc::clone(mesh_bounding_radius),
        adding_video: Rc::default(),
    };

    wire_queue_controls(ui);
    wire_row_commands(ui);
    wire_add_jobs(ui, &deps);
    wire_header_menu(ui);

    // Pauses what the last session left running, then the header chip shows the waiting jobs.
    with_controller(JobController::recover_and_list);
}

/// The window's open refresh and the queue-wide buttons: start, pause, stop after the current
/// job, clear finished, show a result.
fn wire_queue_controls(ui: &MainWindow) {
    let model = ui.global::<RenderJobsModel>();
    // The window asks for a refresh each time it opens, which is the moment a tutorial waits for.
    let ui_weak = ui.as_weak();
    model.on_refresh(move || {
        with_controller(JobController::opened);
        raise_weak(&ui_weak, RENDER_JOBS_OPENED);
    });
    model.on_start_queue(|| {
        with_controller(JobController::start_queue);
    });
    model.on_pause_queue(|| {
        with_controller(JobController::pause_queue);
    });
    model.on_toggle_stop_after_current(|| {
        with_controller(JobController::toggle_stop_after_current);
    });
    model.on_clear_finished(|| {
        with_controller(JobController::clear_finished);
    });
    model.on_show_result(|id| {
        with_controller(|controller| controller.show_result(i64::from(id)));
    });
}

/// The row buttons: one callback each, one command each.
fn wire_row_commands(ui: &MainWindow) {
    let model = ui.global::<RenderJobsModel>();
    let command = |command: JobCommand| {
        move |id: i32| {
            with_controller(|controller| controller.command(i64::from(id), command));
        }
    };
    model.on_pause_job(command(JobCommand::Pause));
    model.on_resume_job(command(JobCommand::Resume));
    model.on_restart_job(command(JobCommand::Restart));
    model.on_cancel_job(command(JobCommand::Cancel));
    model.on_delete_job(command(JobCommand::Delete));
    model.on_run_next(command(JobCommand::RunNext));
    model.on_move_job(|id, places| {
        let command = if places < 0 {
            JobCommand::MoveUp
        } else {
            JobCommand::MoveDown
        };
        with_controller(|controller| controller.command(i64::from(id), command));
    });
}

/// The Export Script and "Add to Queue" callbacks.
fn wire_add_jobs(ui: &MainWindow, deps: &Deps) {
    let model = ui.global::<RenderJobsModel>();
    let ui_weak = ui.as_weak();
    let deps_script = deps.clone();
    model.on_export_script(move || {
        if let Some(ui) = ui_weak.upgrade() {
            script_export::export_script(&ui, &deps_script);
        }
    });

    let ui_weak = ui.as_weak();
    let deps_still = deps.clone();
    model.on_add_still_jobs(
        move |width, height, samples, color_space_index, compute_target_index, max_bounces| {
            if let Some(ui) = ui_weak.upgrade() {
                capture_still::add_still_jobs(
                    &ui,
                    &deps_still,
                    StillArgs {
                        width,
                        height,
                        samples,
                        color_space_index,
                        compute_target_index,
                        max_bounces,
                    },
                );
            }
        },
    );

    let ui_weak = ui.as_weak();
    let deps_video = deps.clone();
    model.on_add_tilt_video_job(move |axis_index| {
        if let Some(ui) = ui_weak.upgrade() {
            capture_video::add_tilt_video_job(&ui, &deps_video, axis_index);
        }
    });
}

/// The header's Compute menu.
fn wire_header_menu(ui: &MainWindow) {
    let model = ui.global::<RenderJobsModel>();
    // The header's Compute menu: a bulk change of the stored jobs.
    model.on_set_waiting_compute(|index| {
        with_controller(|controller| controller.set_waiting_compute(index));
    });
}

/// The Slint row for `row`.
fn to_slint(row: &RowView) -> RenderJobRow {
    RenderJobRow {
        id: row.id,
        label: row.label.as_str().into(),
        kind_text: row.kind_text.as_str().into(),
        state_word: row.state_word.as_str().into(),
        state_text: row.state_text.as_str().into(),
        summary: row.summary.as_str().into(),
        progress: row.progress,
        progress_text: row.progress_text.as_str().into(),
        error_text: row.error_text.as_str().into(),
        can_restart: row.has(RowFlag::CanRestart),
        can_cancel: row.has(RowFlag::CanCancel),
        can_delete: row.has(RowFlag::CanDelete),
        can_run_next: row.has(RowFlag::CanRunNext),
        can_move_up: row.has(RowFlag::CanMoveUp),
        can_move_down: row.has(RowFlag::CanMoveDown),
        can_edit: row.has(RowFlag::CanEdit),
        has_menu: row.has(RowFlag::HasMenu),
        compute_label: row.compute_label.as_str().into(),
        primary_action: row.primary_action,
        show_cancel: row.has(RowFlag::ShowCancel),
        can_duplicate: row.has(RowFlag::CanDuplicate),
        can_copy: row.has(RowFlag::CanCopy),
        can_load_view: row.has(RowFlag::CanLoadView),
        label_tooltip: row.label_tooltip.as_str().into(),
    }
}

/// Brings the queue's rows up to date by job id, and forgets a held job whose row is gone.
fn show_rows(model: &RenderJobsModel<'_>, rows: Vec<RenderJobRow>) -> RowSync {
    let sync = sync_rows(&model.get_rows(), rows, |row| row.id, |new| model.set_rows(new));
    model.set_held_job(kept_id(model.get_held_job(), &model.get_rows(), |row| row.id));
    sync
}

/// Shows `view` with rows keyed by job id, the queue line and the header chip.
/// A job that stays in order keeps its row through progress ticks and new jobs.
pub(super) fn publish(ui: &MainWindow, view: &QueueView) {
    let model = ui.global::<RenderJobsModel>();
    let rows: Vec<RenderJobRow> = view.rows.iter().map(to_slint).collect();
    show_rows(&model, rows);
    model.set_queue_running(view.queue_running);
    model.set_can_start_queue(view.can_start_queue);
    model.set_queue_status(view.queue_status.as_str().into());
    model.set_has_jobs(view.has_jobs());
    // Pick mode ends when no job is left to pick or the window was closed another way.
    let pick = model.get_pick_view_mode();
    if pick != pick_mode_after_publish(pick, view.has_jobs(), model.get_panel_open()) {
        model.set_pick_view_mode(false);
    }
    model.set_chip_visible(view.chip_visible);
    model.set_chip_text(view.chip_text.as_str().into());
    model.set_chip_progress(view.chip_progress);
}

/// Shows what the Export Script section needs: how many jobs it would write, and the
/// coordinator it can render on (none when none is set up).
pub(super) fn publish_script_facts(
    ui: &MainWindow,
    unfinished: usize,
    worker: Option<&WorkerSettings>,
) {
    let model = ui.global::<RenderJobsModel>();
    model.set_script_job_count(i32::try_from(unfinished).unwrap_or(i32::MAX));
    model.set_script_remote_label(worker.map_or("", |w| w.address.as_str()).into());
    // Remote Only and Local + Remote of the Compute menu need a worker.
    model.set_compute_remote_enabled(worker.is_some());
    // The choice cannot stay on a worker that is no longer set up.
    if worker.is_none() && model.get_script_target_index() != 0 {
        model.set_script_target_index(0);
    }
}

#[cfg(test)]
mod tests;
