//! High-resolution still export, run off the interactive render thread.
//!
//! The live viewport owns a buffer sized to its widget, so an export must not touch or block
//! it. The export takes its own read-only [`SceneSnapshot`] under a short lock, accumulates
//! into its own buffer sized to the export, runs on its own worker thread (parallel inside via
//! `thread::scope`) and reports progress and cancellation through an [`ExportHandle`].
//!
//! # Wide-gamut export
//!
//! Tone-mapping branches on the `ColorSpace`. `Srgb` uses the `xyz_to_srgb_gamma` path. Other
//! spaces use `ColorSpace::encode` with `ToneMap::AcesFilmic { exposure: 1.0 }`, which matches
//! `xyz_to_srgb_gamma`'s brightness, so only the primaries and transfer curve change. The PNG
//! embeds an ICC profile for every non-`Srgb` space so pixels are never read as sRGB.
//!
//! `ColorSpace::AcesCg` is not offered by `export_dialog.slint`: it is scene-linear, and 8-bit
//! quantization of that data would band.
//!
//! This file holds the entry point (`spawn_export`) and its handle and outcome types. Each
//! submodule says in its own doc what it does; `worker` is where an export runs.

// `pub` because `bridge::preview_render` reuses `batch::render_batch_with_threads` for its CPU
// fallback; the other items in `batch` stay `pub(super)`.
pub mod batch;
mod cache_run;
pub mod filename_template;
mod params;
pub mod path_cache_memory;
mod preview;
mod progress;
mod publication;
pub mod remote;
mod round;
mod sample_cursor;
mod scene_snapshot;
pub mod stop_step;
mod tonemap_png;
mod worker;

#[cfg(test)]
mod cache_run_tests;
#[cfg(test)]
mod hybrid_export_tests;
#[cfg(test)]
mod launch_tests;
#[cfg(test)]
mod render_setup_pins;
#[cfg(test)]
mod scene_snapshot_inclusions_tests;
#[cfg(test)]
mod tests;

pub use filename_template::{DEFAULT_TEMPLATE, TemplateContext};
pub use params::{
    ComputeTarget, ExportParams, LocalPart, RemoteSelection, validate_export_params,
};
pub use progress::{ExportProgress, TracingTick};
pub use remote::{RemoteUnavailable, forget_final_picture_refusals, probe_remote};
pub use scene_snapshot::facet_finishes_for;
pub use scene_snapshot::{SceneSnapshot, StoneLook, TrayOptions};
// Per-image render entry points, also used by `gui::tilt::video_export` for each frame.
pub use worker::{
    AccumulationCarry, LinearImage, LinearImageKind, RawTapSink, RenderSetup, RenderTaps,
    RenderedImage, StillExport, render_image_rgba,
};

use crate::{gui::background::panic_text, settings::LocalComputeTarget};
use pleochroma::{
    color::ColorSpace,
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use pleochroma_render_jobs::FailureKind;
use slint::{ComponentHandle, Weak};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
// `run_export` (no taps) is called only by the tests; the app's exports pass their taps.
#[cfg(test)]
pub use worker::run_export;
pub use worker::run_export_tapped;

/// The serializable scene a render job stores: the remote wire's `SceneState` for `snapshot`
/// at `width x height`, at the snapshot's own camera.
///
/// The remote dispatch uses the same conversion, so a job holds what a worker would receive.
/// The HDR map is named by hash only; the caller stores its path (`gui::render_jobs::convert`).
#[must_use]
pub fn scene_state_for_job(
    snapshot: &SceneSnapshot,
    width: u32,
    height: u32,
) -> pleochroma_net::SceneState {
    scene_state_for_job_with(
        snapshot,
        width,
        height,
        pleochroma::optics::raytracer::default_estimator(),
    )
}

/// [`scene_state_for_job`] for the scene's `estimator` instead of the process default.
#[must_use]
pub fn scene_state_for_job_with(
    snapshot: &SceneSnapshot,
    width: u32,
    height: u32,
    estimator: pleochroma::optics::raytracer::Estimator,
) -> pleochroma_net::SceneState {
    remote::scene_state_from_snapshot_with(
        snapshot,
        width,
        height,
        snapshot.yaw,
        snapshot.pitch,
        estimator,
    )
}

/// How an export ended.
#[derive(Debug)]
pub enum ExportOutcome {
    Completed(PathBuf),
    Cancelled,
    Failed(ExportFailure),
}

/// Why an export failed: the sentence for the cutter, and what kind of problem it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportFailure {
    /// What kind of problem it was.
    pub kind: FailureKind,
    /// One plain sentence for the cutter.
    pub message: String,
}

impl ExportFailure {
    /// The settings or files of the export cannot be used.
    #[must_use]
    pub fn input(message: impl Into<String>) -> Self {
        Self::of(FailureKind::Input, message)
    }

    /// A file or folder could not be written.
    #[must_use]
    pub fn output(message: impl Into<String>) -> Self {
        Self::of(FailureKind::Output, message)
    }

    /// The render itself failed.
    #[must_use]
    pub fn render(message: impl Into<String>) -> Self {
        Self::of(FailureKind::Render, message)
    }

    fn of(kind: FailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

/// The outcome of `run`, with a panic turned into a failed render.
fn ended(run: impl FnOnce() -> ExportOutcome) -> ExportOutcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|payload| {
        let message = panic_text(payload.as_ref());
        ExportOutcome::Failed(ExportFailure::render(format!(
            "Export failed unexpectedly: {message}"
        )))
    })
}

/// Handle returned by `spawn_export`. Cancellation is cooperative: the worker checks the
/// flag between sample batches.
pub struct ExportHandle {
    cancel: Arc<AtomicBool>,
}

impl ExportHandle {
    /// Requests cancellation; the running job stops at its next check.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// One export's own identity: the frozen scene, the output parameters and path, the PNG's
/// color space, the remote selection, the local compute choice and the dialog's sampling
/// and path cache choices.
pub struct ExportRequest {
    pub scene: SceneSnapshot,
    pub params: ExportParams,
    /// `None` is the ordinary render, for the next one as well.
    pub adaptive: Option<AdaptiveSettings>,
    pub path_cache: Option<PathCacheSettings>,
    pub color_space: ColorSpace,
    pub output_path: PathBuf,
    pub remote: RemoteSelection,
    pub local_compute: LocalComputeTarget,
}

/// Spawns the export worker thread.
///
/// `on_progress` runs on the UI event loop after each sample batch; `on_done` runs exactly
/// once, when the export finishes, is cancelled or fails. `request.color_space` selects the
/// PNG's gamut and transfer curve. `request.remote` selects the engines, endpoint and transfer.
/// `adaptive` and `path_cache` are the dialog's sampling and path cache choices; `None` is
/// the ordinary render. Without the `adaptive-sampling` feature the adaptive option is always
/// `None` here, and a job file that carries it renders without it, with a note.
///
/// # `on_done` fires on every exit path, including a panic
///
/// The worker body runs inside `std::panic::catch_unwind`. Otherwise a panic would skip
/// `on_done` and leave `RenderContext::export_active` set, freezing the live viewport.
/// A caught panic is reported as `ExportOutcome::Failed`.
///
/// # A worker that cannot start
///
/// When the operating system refuses the thread, the call returns [`ExportLaunchError`] and
/// `on_done` does not run: the caller owns the failure and reports it through its own
/// completion path.
///
/// # Errors
///
/// [`ExportLaunchError`] when the worker thread could not be created.
pub fn spawn_export<T, P, D>(
    ui_weak: Weak<T>,
    request: ExportRequest,
    on_progress: P,
    on_done: D,
) -> Result<ExportHandle, ExportLaunchError>
where
    T: ComponentHandle + 'static,
    P: Fn(&T, ExportProgress) + Send + 'static + Clone,
    D: Fn(&T, ExportOutcome) + Send + 'static + Clone,
{
    spawn_export_with(os_thread_spawner, ui_weak, request, on_progress, on_done)
}

/// Why the export worker could not be started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportLaunchError(String);

impl ExportLaunchError {
    /// The message for the cutter.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ExportLaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ExportLaunchError {}

/// The body of an export worker, boxed for a thread spawner.
type WorkerBody = Box<dyn FnOnce() + Send + 'static>;

/// The production spawner: the named OS thread of a window action, whose creation can fail.
///
/// It goes through `gui::thread_start`, so the UI harness can refuse it from the Start
/// Export button down.
fn os_thread_spawner(body: WorkerBody) -> std::io::Result<()> {
    crate::gui::thread_start::start_thread("export-worker", body).map(|_| ())
}

/// Hands `body` to `spawn`; a refusal becomes the launch error, with `body` dropped unrun.
fn launch_worker<S>(spawn: S, body: WorkerBody) -> Result<(), ExportLaunchError>
where
    S: FnOnce(WorkerBody) -> std::io::Result<()>,
{
    spawn(body).map_err(|err| {
        ExportLaunchError(format!(
            "The export could not start: the worker thread could not be created ({err})."
        ))
    })
}

/// [`spawn_export`] with the thread creation injected, so a refusal can be tested.
fn spawn_export_with<T, P, D, S>(
    spawn: S,
    ui_weak: Weak<T>,
    request: ExportRequest,
    on_progress: P,
    on_done: D,
) -> Result<ExportHandle, ExportLaunchError>
where
    T: ComponentHandle + 'static,
    P: Fn(&T, ExportProgress) + Send + 'static + Clone,
    D: Fn(&T, ExportOutcome) + Send + 'static + Clone,
    S: FnOnce(WorkerBody) -> std::io::Result<()>,
{
    let ExportRequest {
        scene,
        params,
        adaptive,
        path_cache,
        color_space,
        output_path,
        remote,
        local_compute,
    } = request;
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_worker = cancel.clone();
    let ui_weak_done = ui_weak.clone();

    let body = move || {
        let progress_ui_weak = ui_weak;
        let report_progress = move |progress: ExportProgress| {
            let on_progress = on_progress.clone();
            let _ = progress_ui_weak.upgrade_in_event_loop(move |ui| on_progress(&ui, progress));
        };
        let taps = RenderTaps {
            adaptive,
            path_cache,
            ..RenderTaps::default()
        };
        let outcome = ended(|| {
            run_export_tapped(
                StillExport {
                    scene: &scene,
                    params,
                    color_space,
                    output_path: &output_path,
                    remote: &remote,
                    local_compute,
                },
                &taps,
                &cancel_worker,
                report_progress,
            )
        });
        let _ = ui_weak_done.upgrade_in_event_loop(move |ui| on_done(&ui, outcome));
    };

    launch_worker(spawn, Box::new(body))?;
    Ok(ExportHandle { cancel })
}
