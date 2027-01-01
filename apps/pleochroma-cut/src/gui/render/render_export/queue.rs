//! The fan-out export queue and its job stepping.
//!
//! [`ExportQueue`] and [`ExportJob`] hold the queue, the pure scene-transform helpers build each
//! job's [`bridge::export_thread::SceneSnapshot`], and [`start_next_export_job`]/
//! `finish_export_queue` step through the queue one job at a time. The `mod.rs` doc comment
//! explains why the jobs run one after another and why the queue sits behind `Arc<Mutex<_>>`.

use super::preset_maps::{Step, decode_map, land, next_step};
use crate::{
    ExportModel, MainWindow,
    bridge::{
        export_thread::{self, ComputeTarget, SceneSnapshot, TemplateContext},
        remote::hdr_asset,
        render_thread::{DesignNames, RenderContext},
    },
    gui::{
        live_view_hold::LiveViewHold, messages::MessageKind, picture_timeline::PictureTimeline,
        show_toast,
    },
    settings::LocalComputeTarget,
};
use pleochroma::{
    color::ColorSpace,
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use pleochroma_render_jobs::names::lighting_name;
pub(super) use self::overlay::apply_preset_to_scene;
pub(in crate::gui) use self::overlay::framed_distance;
pub(in crate::gui) use self::overlay::light_scene;
use self::dialog_progress::{dialog_progress, show_dialog_progress};
use self::finish::finish_export_queue;
#[cfg(feature = "ui-harness")]
pub(in crate::gui) use self::running::running_is_held;
pub(super) use self::running::{begin_queue, cancel_running};
use slint::ComponentHandle;
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

/// Maps the export dialog's "Compute" pill index (0, 1 or 2) to a [`ComputeTarget`], following
/// the convention of `gui::color_space_from_index`.
pub(in crate::gui) const fn compute_target_from_index(index: i32) -> ComputeTarget {
    match index {
        0 => ComputeTarget::LocalOnly,
        1 => ComputeTarget::RemoteOnly,
        _ => ComputeTarget::Both,
    }
}

/// Overrides a captured [`SceneSnapshot`]'s bounce cap with the export dialog's own choice,
/// instead of the live viewport's `max_bounces` that `SceneSnapshot::capture` read.
///
/// A separate pure step, so `capture` keeps its lock short. The local and the remote renders
/// both read this one field. Overriding it once, before the fan-out clones the base capture,
/// makes the base render and every preset render trace at the same cap.
#[must_use]
pub(in crate::gui) const fn apply_export_bounce_cap(
    mut scene: SceneSnapshot,
    max_bounces: u32,
) -> SceneSnapshot {
    scene.max_bounces = max_bounces;
    scene
}

/// One render this export queue still needs to produce: the base current-view render
/// (`preset_label` empty) or one fanned-out preset render (`preset_label` the preset's
/// name, used both for the `{preset}` template variable and the progress label).
pub(in crate::gui) struct ExportJob {
    pub(in crate::gui) scene: SceneSnapshot,
    pub(in crate::gui) preset_label: String,
    /// Why this picture cannot be rendered: its lighting's HDR map is missing or could not be
    /// decoded. `None` for a picture that can. Such a job renders nothing and is reported under
    /// its own name.
    pub(in crate::gui) refusal: Option<String>,
    /// The HDR map this picture's preset names, decoded only when the picture is about to
    /// render or be stored ([`super::preset_maps`]); `scene.env_map` is empty until then.
    pub(in crate::gui) pending_map: Option<super::preset_maps::PendingMap>,
}

impl ExportJob {
    /// A picture that renders `scene` under `preset_label`.
    pub(in crate::gui) const fn ready(scene: SceneSnapshot, preset_label: String) -> Self {
        Self {
            scene,
            preset_label,
            refusal: None,
            pending_map: None,
        }
    }

    /// The key (canonical path) of the map this picture still has to decode.
    pub(in crate::gui) fn map_key(&self) -> Option<&str> {
        self.pending_map
            .as_ref()
            .map(|pending| pending.key.as_str())
    }

    /// The path of the HDR map that lights this picture, decoded or not.
    ///
    /// `None` for a picture lit by its rig, or by a map that has no file.
    pub(in crate::gui) fn map_path(&self) -> Option<String> {
        self.pending_map.as_ref().map_or_else(
            || hdr_asset::file_path(self.scene.env_map.as_ref()),
            |pending| Some(pending.path.clone()),
        )
    }

    /// The failure line of a refused picture, naming it, or `None` when it renders.
    pub(in crate::gui) fn refusal_line(&self) -> Option<String> {
        self.refusal
            .as_ref()
            .map(|reason| format!("{}: {reason}", self.preset_label))
    }
}

/// State shared by every job of one fan-out export.
///
/// It lives behind `Arc<Mutex<_>>` because the job callbacks run on other threads (see the
/// `mod.rs` doc comment).
///
/// # Progress: counting presets, not just samples within one image
///
/// The `total` jobs share the export dialog's one progress bar as a combined fraction,
/// `(current_index + this_job_fraction) / total`, so a five-preset export moves smoothly from 0%
/// to 100%. Per-job bars would snap back to 0% for each job, or reach 100% after the first one.
pub(super) struct ExportQueue {
    pub(super) jobs: VecDeque<ExportJob>,
    pub(super) total: usize,
    /// 0-based index of the job currently running (or about to run) -- also `{preset}`'s
    /// position for progress-label purposes; see [`ExportQueue`]'s own doc comment.
    pub(super) current_index: usize,
    pub(super) completed: Vec<PathBuf>,
    pub(super) failures: Vec<String>,
    /// Set by `on_cancel_export`; checked at the top of `start_next_export_job` so a
    /// cancel stops the WHOLE queue, not just the in-flight job -- see that
    /// function's own doc comment.
    pub(super) cancelled: bool,
    pub(super) current_handle: Option<export_thread::ExportHandle>,
    /// The pause of the live viewport while the queue runs; `None` for a Remote-only export,
    /// and once the queue has finished.
    pub(super) hold: Option<LiveViewHold>,

    pub(super) export_dir: PathBuf,
    pub(super) template: String,
    // Fields shared by every job's `TemplateContext` -- see `filename_template`'s own
    // doc comment for what each variable means.
    pub(super) names: DesignNames,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) spp: u32,
    pub(super) bounces: u32,
    pub(super) colorspace: String,

    pub(super) params: export_thread::ExportParams,
    /// The "Adaptive Sampling" choice (the cap is `params.samples_per_pixel`); `None` is off.
    pub(super) adaptive: Option<AdaptiveSettings>,
    /// The "Path Cache" choice (`persist` = "Keep for Re-Renders"); `None` is off.
    pub(super) path_cache: Option<PathCacheSettings>,
    pub(super) color_space: ColorSpace,
    /// Compute target, remote endpoint and transfer, fixed for the whole queue.
    pub(super) remote: export_thread::RemoteSelection,
    pub(super) local_compute: LocalComputeTarget,

    /// The running picture's bar, stage and time left, fed on every message
    /// (`handle_export_job_progress`). A fresh one when a job starts: jobs render at very
    /// different rates (lighting rig, HDR map, local or remote), so one fit across them would
    /// be wrong.
    pub(super) timeline: PictureTimeline,

    /// The one decoded preset map kept for the pictures still to come.
    pub(super) residency: super::preset_maps::Residency,
}

/// Builds this job's own `TemplateContext` from the queue's fixed, whole-export fields
/// plus this job's own resolved scene (material name, lighting rig actually in effect,
/// camera pose, exposure) and preset label.
fn template_context_for_job(queue: &ExportQueue, job: &ExportJob) -> TemplateContext {
    template_context(
        &queue.names,
        ExportSettingsView {
            width: queue.width,
            height: queue.height,
            spp: queue.spp,
            bounces: queue.bounces,
            colorspace: &queue.colorspace,
        },
        job,
    )
}

/// The export settings of a filename template, shared by every picture of one export.
#[derive(Clone, Copy)]
pub(in crate::gui) struct ExportSettingsView<'a> {
    pub(in crate::gui) width: u32,
    pub(in crate::gui) height: u32,
    pub(in crate::gui) spp: u32,
    pub(in crate::gui) bounces: u32,
    pub(in crate::gui) colorspace: &'a str,
}

/// The `TemplateContext` of one picture: the whole export's design and settings, plus this
/// picture's own scene (material name, lighting rig actually in effect, camera pose,
/// exposure) and preset label. The immediate export and the render queue both name their
/// files through it, so the two cannot drift apart.
pub(in crate::gui) fn template_context(
    names: &DesignNames,
    settings: ExportSettingsView<'_>,
    job: &ExportJob,
) -> TemplateContext {
    TemplateContext {
        design: names.title.clone(),
        designer: names.designer.clone(),
        shape: names.shape.clone(),
        material: job.scene.material.name.clone(),
        ri: names.ri.clone(),
        width: settings.width,
        height: settings.height,
        spp: settings.spp,
        bounces: settings.bounces,
        colorspace: settings.colorspace.to_string(),
        preset: job.preset_label.clone(),
        lighting: lighting_name(
            job.scene.lighting_preset.label(),
            job.map_path().as_deref(),
        ),
        yaw_deg: job.scene.yaw.to_degrees(),
        pitch_deg: job.scene.pitch.to_degrees(),
        distance: job.scene.distance,
        exposure: job.scene.exposure,
    }
}

/// Starts the next job of `queue`, or finalizes the queue when none remain or it was cancelled.
/// Called once to start the export and then from each job's `on_done`. It recurses through a
/// named function, not a self-capturing closure, so `spawn_export`'s `Fn` bound on `on_done`
/// holds: each call builds fresh closures over `Arc` clones.
pub(super) fn start_next_export_job(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    queue: &Arc<Mutex<ExportQueue>>,
) {
    let step = {
        let mut guard = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let q = &mut *guard;
        let step = if q.cancelled {
            None
        } else {
            next_step(&mut q.jobs, &mut q.residency)
        };
        drop(guard);
        step
    };

    match step {
        None => {
            {
                let mut q = queue
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                finish_export_queue(ui, &mut q);
            }
            // Dropping the handle locks the queue, so only after the lock is gone.
            running::forget();
        }
        Some(Step::Ready(job)) => run_job(ui, render_ctx, queue, job),
        // The picture's HDR map is decoded now, right before it renders, and kept only while
        // a later picture needs the same file.
        Some(Step::Decode {
            mut job,
            path,
            needed_later,
        }) => {
            let (render_ctx, queue) = (Arc::clone(render_ctx), Arc::clone(queue));
            decode_map(ui, path, move |ui, result| {
                {
                    let mut q = queue
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    land(&mut q.residency, &mut job, result, needed_later);
                }
                run_job(ui, &render_ctx, &queue, job);
            });
        }
    }
}

/// Renders `job`, or records it as a failure when it was refused, and goes on with the queue.
fn run_job(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    queue: &Arc<Mutex<ExportQueue>>,
    job: ExportJob,
) {
    // Cancelled while the map decoded: the queue finishes as cancelled.
    let cancelled = queue
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .cancelled;
    if cancelled {
        start_next_export_job(ui, render_ctx, queue);
        return;
    }
    // A picture whose preset's HDR map could not be decoded is not rendered in another
    // environment: it fails under its own name and the queue goes on.
    if let Some(line) = job.refusal_line() {
        {
            let mut q = queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            q.failures.push(line);
            q.current_index += 1;
        }
        start_next_export_job(ui, render_ctx, queue);
        return;
    }

    let (current_index, total, output_path) = {
        let mut q = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = template_context_for_job(&q, &job);
        let output_path = q
            .export_dir
            .join(export_thread::filename_template::resolve_export_name(
                &q.template,
                &ctx,
            ));
        // A fresh job starts with a fresh timeline (see `ExportQueue::timeline`).
        q.timeline = PictureTimeline::default();
        (q.current_index, q.total, output_path)
    };
    set_starting_job_ui_state(ui, current_index, total, &job);

    let (params, adaptive, path_cache, color_space, remote, local_compute) = {
        let q = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (
            q.params,
            q.adaptive,
            q.path_cache,
            q.color_space,
            q.remote.clone(),
            q.local_compute,
        )
    };
    ui.global::<ExportModel>()
        .set_preview_samples_total(params.samples_per_pixel.cast_signed());

    let picture = failure_name(&job.preset_label, total);
    let picture_done = picture.clone();
    let queue_progress = queue.clone();
    let render_ctx_done = render_ctx.clone();
    let queue_done = queue.clone();

    let spawned = export_thread::spawn_export(
        ui.as_weak(),
        export_thread::ExportRequest {
            scene: job.scene,
            params,
            adaptive,
            path_cache,
            color_space,
            output_path,
            remote,
            local_compute,
        },
        move |ui: &MainWindow, progress: export_thread::ExportProgress| {
            handle_export_job_progress(ui, &queue_progress, progress);
        },
        move |ui: &MainWindow, outcome: export_thread::ExportOutcome| {
            let outcome = named_outcome(outcome, picture_done.as_deref());
            handle_export_job_done(ui, &render_ctx_done, &queue_done, outcome);
        },
    );

    match spawned {
        Ok(handle) => {
            let mut q = queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            q.current_handle = Some(handle);
        }
        // The worker thread could not be created: the picture fails under its own name and
        // the queue goes on, exactly as for a worker that failed.
        Err(err) => handle_export_job_done(
            ui,
            render_ctx,
            queue,
            named_outcome(
                export_thread::ExportOutcome::Failed(export_thread::ExportFailure::render(
                    err.message(),
                )),
                picture.as_deref(),
            ),
        ),
    }
}

/// The name a failed picture is reported under: its preset's, "Current View" for the base
/// picture of a fan-out, none for an export of one picture.
fn failure_name(preset_label: &str, total: usize) -> Option<String> {
    if !preset_label.is_empty() {
        Some(preset_label.to_owned())
    } else if total > 1 {
        Some("Current View".to_owned())
    } else {
        None
    }
}

/// `outcome` with a failure put under the picture's `name`.
fn named_outcome(
    outcome: export_thread::ExportOutcome,
    name: Option<&str>,
) -> export_thread::ExportOutcome {
    match (outcome, name) {
        (export_thread::ExportOutcome::Failed(failure), Some(name)) => {
            export_thread::ExportOutcome::Failed(export_thread::ExportFailure {
                message: format!("{name}: {}", failure.message),
                ..failure
            })
        }
        (outcome, _) => outcome,
    }
}

/// Resets the export panel's progress and preview for the job about to start. Kept apart to
/// stay under clippy's function-length lint.
fn set_starting_job_ui_state(ui: &MainWindow, current_index: usize, total: usize, job: &ExportJob) {
    ui.global::<ExportModel>()
        .set_preset_index(i32::try_from(current_index).unwrap_or(i32::MAX));
    ui.global::<ExportModel>()
        .set_preset_total(i32::try_from(total).unwrap_or(i32::MAX));
    ui.global::<ExportModel>()
        .set_current_preset_label(if job.preset_label.is_empty() {
            "Current View".into()
        } else {
            job.preset_label.clone().into()
        });
    ui.global::<ExportModel>()
        .set_progress(current_index as f32 / total as f32);
    ui.global::<ExportModel>().set_preview_samples_done(0);
    ui.global::<ExportModel>()
        .set_preview_image(slint::Image::default());
    // The previous job's estimate and stage must not linger; `handle_export_job_progress` sets
    // new ones.
    ui.global::<ExportModel>()
        .set_eta_text(String::new().into());
    ui.global::<ExportModel>()
        .set_stage_text(String::new().into());
    // Likewise the previous job's note (the path cache's size line or the reason it is off).
    ui.global::<ExportModel>()
        .set_progress_note(String::new().into());
}

/// The `on_progress` callback of `spawn_export` (see `start_next_export_job`). Kept apart for
/// clippy's function-length lint.
fn handle_export_job_progress(
    ui: &MainWindow,
    queue: &Arc<Mutex<ExportQueue>>,
    progress: export_thread::ExportProgress,
) {
    let view = {
        let mut guard = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let q = &mut *guard;
        let view = dialog_progress(
            &mut q.timeline,
            (q.current_index, q.total),
            &progress,
            Instant::now(),
        );
        drop(guard);
        view
    };
    show_dialog_progress(ui, view);
    match progress {
        export_thread::ExportProgress::Tracing(tick) => {
            if let Some(buf) = tick.preview {
                ui.global::<ExportModel>()
                    .set_preview_image(crate::bridge::pixel_buffer::rgba_image(buf));
            }
        }
        message @ (export_thread::ExportProgress::Note(_)
        | export_thread::ExportProgress::LostLight) => {
            // A note comes once: the toast shows it for a moment, the dialog keeps it under
            // the progress bar for the rest of the job (the path cache's size line, why it
            // is off, or that the picture lost light).
            if let Some(note) = message.into_note() {
                ui.global::<ExportModel>()
                    .set_progress_note(note.clone().into());
                show_toast(ui, &note, MessageKind::Info);
            }
        }
        export_thread::ExportProgress::Shadow { .. }
        | export_thread::ExportProgress::Diagnostics { .. } => {}
    }
}

/// The `on_done` callback of `spawn_export`: records the finished job's outcome, then starts
/// the next one (see `start_next_export_job`).
fn handle_export_job_done(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    queue: &Arc<Mutex<ExportQueue>>,
    outcome: export_thread::ExportOutcome,
) {
    {
        let mut guard = queue
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let q = &mut *guard;
        record_job_outcome(
            &mut q.current_handle,
            &mut JobTally {
                completed: &mut q.completed,
                failures: &mut q.failures,
                cancelled: &mut q.cancelled,
                current_index: &mut q.current_index,
            },
            outcome,
        );
        drop(guard);
    }
    start_next_export_job(ui, render_ctx, queue);
}

/// Books a finished job into the queue: the running handle is released, the outcome is
/// recorded and the index moves on. A failed worker launch takes this same path.
fn record_job_outcome(
    handle: &mut Option<export_thread::ExportHandle>,
    tally: &mut JobTally<'_>,
    outcome: export_thread::ExportOutcome,
) {
    *handle = None;
    match outcome {
        export_thread::ExportOutcome::Completed(path) => tally.completed.push(path),
        export_thread::ExportOutcome::Cancelled => *tally.cancelled = true,
        export_thread::ExportOutcome::Failed(failure) => tally.failures.push(failure.message),
    }
    *tally.current_index += 1;
}

/// The queue's result counters, borrowed for [`record_job_outcome`].
struct JobTally<'a> {
    completed: &'a mut Vec<PathBuf>,
    failures: &'a mut Vec<String>,
    cancelled: &'a mut bool,
    current_index: &'a mut usize,
}

mod dialog_progress;
mod finish;
mod overlay;
mod running;
#[cfg(test)]
mod tests;
