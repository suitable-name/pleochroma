//! The one executor that renders a render job, without a window.
//!
//! The desktop queue and `pleochroma-cli render` / `tilt-video` both call [`execute_job`],
//! so a queued job, a job run from a script and a picture exported directly all go through
//! the same code:
//!
//! - a **still** is rendered and written by `run_export_tapped`, the export dialog's own
//!   function;
//! - a **tilt video** locks its folder from the ownership check to the final encode. The frame
//!   loop renders only the frames that are not recorded for the run's revision.
//!
//! # The estimator
//!
//! A run renders with the process default estimator (`default_estimator()`, set at start-up by
//! the app or per run by the command line). [`job_for_estimator`] lays the job out for it before
//! anything renders:
//!
//! - the effective estimator is part of the frame revision. A tilt video's owner token
//!   remains stable when the estimator changes; a still keeps its estimator-derived token;
//! - under exit collection the job's own path cache is dropped ([`accel_for_estimator`]) with a
//!   note, because it replays coin-flip paths.

use super::{
    convert,
    edit::video_curves::{Unmeasured, with_current_curves},
    headless::changed_token,
    video_revision::frame_revision,
};
use crate::{
    bridge::{
        export_thread::{
            ExportOutcome, ExportParams, ExportProgress, RemoteSelection, RenderTaps,
            SceneSnapshot, StillExport, run_export_tapped,
        },
        solve_note::with_solve_note,
    },
    gui::{
        background::panic_text,
        picture_timeline::PictureTimeline,
        tilt::video_export::{
            encode::{self, EncodeOutcome, Mp4Support, mp4_support},
            finish::{encode_outcome_message, settle_frames},
            frames::{self, FramesOutcome},
            ownership::{OwnedFrames, VideoFolder},
            params::FramePlan,
            run::VideoExportRequest,
        },
    },
    settings::{LocalComputeTarget, WorkerSettings},
};
use pleochroma::{
    optics::raytracer::{Estimator, default_estimator},
    renderer::{
        accel::{PathCacheSettings, RenderAccel},
        adaptive::AdaptiveSettings,
        path_cache::EXIT_COLLECTION_NOTE,
    },
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobKind, JobOutcome, JobProgress, JobSink, RenderJobFile,
    StillJob, TiltVideoJob, TransferChoice,
};
use std::{
    borrow::Cow,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};
#[cfg(test)]
use crate::gui::{
    progress_eta::{EtaEstimator, PercentSteps},
    tilt::video_export::frames::{FrameProgress, FrameReporter},
};
#[cfg(test)]
use pleochroma_render_jobs::JobStage;

mod reporter;

use reporter::SinkReporter;

/// Where and how one job runs on this machine: everything that is machine configuration
/// rather than render content, plus the command line's overrides.
pub struct ExecContext {
    /// The folder relative paths in the job resolve against.
    pub base_dir: PathBuf,
    /// The local engines (processor, graphics card or both).
    pub local_compute: LocalComputeTarget,
    /// The remote worker to use, read from the settings (app) or the flags (command line).
    pub worker: Option<WorkerSettings>,
    /// Replaces the job's compute target.
    pub compute_override: Option<ComputeChoice>,
    /// Replaces the job's transfer choice.
    pub transfer_override: Option<TransferChoice>,
    /// Replaces the job's "this computer renders a share too" choice.
    pub contribute_local_override: Option<bool>,
    /// A still: the PNG path. A video: the frame folder. Replaces the job's own.
    pub output_override: Option<PathBuf>,
    /// A video: deliberately commit a fresh frame generation before rendering.
    pub restart_frames: bool,
}

/// [`execute_job_tapped`] without taps, with a panic turned into a failed outcome.
///
/// The outcome is always delivered, which the queue relies on to release the live viewport.
pub fn execute_job_catching(
    job: &RenderJobFile,
    ctx: &ExecContext,
    cancel: &AtomicBool,
    sink: &mut dyn JobSink,
) -> JobOutcome {
    execute_job_catching_tapped(job, ctx, &RenderTaps::default(), cancel, sink)
}

/// [`execute_job_catching`] with the optional [`RenderTaps`] (sample offset, linear-image sink).
pub fn execute_job_catching_tapped(
    job: &RenderJobFile,
    ctx: &ExecContext,
    taps: &RenderTaps,
    cancel: &AtomicBool,
    sink: &mut dyn JobSink,
) -> JobOutcome {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        execute_job_tapped(job, ctx, taps, cancel, sink)
    }))
    .unwrap_or_else(|payload| panic_failure(&*payload, None))
}

/// Renders `job` and reports how it ended. Cancelling through `cancel` ends the run as
/// [`JobOutcome::Stopped`] at the next sample batch (still) or the next frame (video).
///
/// The tests' entry point; the app and the CLI go through [`execute_job_catching`] and
/// [`execute_job_catching_tapped`].
#[cfg(test)]
pub fn execute_job(
    job: &RenderJobFile,
    ctx: &ExecContext,
    cancel: &AtomicBool,
    sink: &mut dyn JobSink,
) -> JobOutcome {
    execute_job_tapped(job, ctx, &RenderTaps::default(), cancel, sink)
}

/// Renders `job` with the optional [`RenderTaps`] and reports how it ended.
///
/// Every rendered picture starts at `taps.sample_offset` and publishes its linear image to
/// `taps.sink`. With [`RenderTaps::default`] the render is the untapped one, byte for byte.
/// Cancelling through `cancel` ends the run as [`JobOutcome::Stopped`] at the next sample batch
/// (still) or the next frame (video).
///
/// A video whose tilt curves are stale is measured again first, on a copy of the job
/// ([`with_current_curves`]); a job that cannot be measured writes nothing.
pub fn execute_job_tapped(
    job: &RenderJobFile,
    ctx: &ExecContext,
    taps: &RenderTaps,
    cancel: &AtomicBool,
    sink: &mut dyn JobSink,
) -> JobOutcome {
    let stopped = || cancel.load(std::sync::atomic::Ordering::Relaxed);
    let current = match with_current_curves(job, &mut |_| !stopped()) {
        Ok(current) => current,
        Err(Unmeasured::Stopped) => return JobOutcome::Stopped { frames_done: None },
        Err(Unmeasured::Failed(message)) => return failed(FailureKind::Input, message, None),
    };
    let job: &RenderJobFile = &current;
    if let Err(e) = job.validate() {
        return failed(FailureKind::Input, e.to_string(), None);
    }
    let EstimatorJob { job, notes, .. } = job_for_estimator(job, default_estimator());
    let taps = &taps_with_job_adaptive(&job, taps);
    let scope = RunScope {
        job: &job,
        ctx,
        taps,
        cancel,
    };
    match &job.kind {
        JobKind::TiltVideo(video) => execute_video(&scope, video, &notes, sink),
        JobKind::Still(still) => {
            let scene = match load_scene(&scope) {
                Ok(scene) => scene,
                Err((kind, message)) => return failed(kind, message, Some(0)),
            };
            let remote = remote_selection_for(&job, ctx);
            announce_notes(&job, &notes, sink, 0);
            execute_still(&scope, still, &scene, &remote, sink)
        }
    }
}

/// The accelerations a job renders with under `estimator`, and a note for each one dropped.
///
/// Exit collection does not use the path cache, which replays coin-flip paths: under it the path
/// cache is dropped. Under [`Estimator::Branching`] nothing changes. Adaptive sampling is never
/// touched.
pub(super) fn accel_for_estimator(
    accel: &RenderAccel,
    estimator: Estimator,
) -> (RenderAccel, Vec<&'static str>) {
    let mut accel = accel.clone();
    let mut notes = Vec::new();
    if estimator == Estimator::ExitCollection && accel.path_cache.take().is_some() {
        notes.push(EXIT_COLLECTION_NOTE);
    }
    (accel, notes)
}

/// A job laid out for one estimator.
pub(super) struct EstimatorJob {
    pub(super) job: RenderJobFile,
    #[cfg(test)]
    pub(super) change: Option<TokenChange>,
    pub(super) notes: Vec<&'static str>,
}

#[cfg(test)]
pub(super) struct TokenChange {
    pub(super) recorded: Estimator,
    pub(super) old_token: String,
}

/// `job` laid out for a run that renders with `estimator`.
///
/// The scene records the effective estimator. A still's token follows it when overridden.
/// A video's stable owner stays the same and its effective frame revision changes instead.
/// Its accelerations follow [`accel_for_estimator`].
///
/// The Ray-Traced engine has no estimator and caches no light paths: its job comes back as it was,
/// with no token change and no notes.
pub(super) fn job_for_estimator(job: &RenderJobFile, estimator: Estimator) -> EstimatorJob {
    let mut job = job.clone();
    if job.engine.is_ray() {
        return EstimatorJob {
            job,
            #[cfg(test)]
            change: None,
            notes: Vec::new(),
        };
    }
    #[cfg(test)]
    let change = (job.scene.estimator != estimator).then(|| TokenChange {
        recorded: job.scene.estimator,
        old_token: job.token.clone(),
    });
    if job.scene.estimator != estimator {
        if matches!(job.kind, JobKind::Still(_)) {
            job.token = changed_token(&job.token, &format!("estimator={}", estimator.cli_word()));
        }
        job.scene.estimator = estimator;
    }
    let notes = match &mut job.kind {
        JobKind::Still(still) => {
            let (accel, notes) = accel_for_estimator(&still.accel, estimator);
            still.accel = accel;
            notes
        }
        JobKind::TiltVideo(video) => {
            let (accel, notes) = accel_for_estimator(&video.accel, estimator);
            video.accel = accel;
            if estimator == Estimator::ExitCollection {
                video.keep_path_cache = false;
            }
            notes
        }
    };
    EstimatorJob {
        job,
        #[cfg(test)]
        change,
        notes,
    }
}

/// Shows each of `notes` (the accelerations the estimator dropped) to `sink` before the render
/// starts.
fn announce_notes(
    job: &RenderJobFile,
    notes: &[&'static str],
    sink: &mut dyn JobSink,
    frames_done: u32,
) {
    let frames_total = job.frames_total();
    for note in notes {
        sink.progress(&JobProgress {
            frames_done,
            frames_total,
            fraction: frames_done as f32 / frames_total.max(1) as f32,
            eta_secs: None,
            stage: None,
            note: Some((*note).to_string()),
        });
    }
}

/// The adaptive-sampling settings a job asks for, capped at the job's own samples per pixel.
#[must_use]
pub fn job_adaptive_settings(job: &RenderJobFile) -> Option<AdaptiveSettings> {
    job.accel().adaptive.map(|settings| AdaptiveSettings {
        max_spp: job.samples_per_pixel(),
        ..settings
    })
}

/// The path-cache settings a job asks for. A still keeps its `accel.path_cache` as it is; a tilt
/// video's frame caches reach the disk only when the job says `keep_path_cache`.
#[must_use]
pub fn job_path_cache_settings(job: &RenderJobFile) -> Option<PathCacheSettings> {
    match &job.kind {
        JobKind::Still(still) => still.accel.path_cache,
        JobKind::TiltVideo(video) => video.accel.path_cache.map(|cache| PathCacheSettings {
            persist: video.keep_path_cache,
            ..cache
        }),
    }
}

/// `taps`, with the job's own adaptive and path-cache settings when the caller (the command
/// line) set none: flags override the job. A job with none returns `taps` unchanged.
fn taps_with_job_adaptive(job: &RenderJobFile, taps: &RenderTaps) -> RenderTaps {
    let mut effective = taps.clone();
    if effective.adaptive.is_none() {
        effective.adaptive = job_adaptive_settings(job);
    }
    if effective.path_cache.is_none() {
        effective.path_cache = job_path_cache_settings(job);
    }
    effective
}

/// A frame count at the `u32` the job records use; saturates instead of wrapping.
fn count_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

const fn failed(kind: FailureKind, message: String, frames_done: Option<u32>) -> JobOutcome {
    JobOutcome::Failed {
        kind,
        message,
        frames_done,
    }
}

/// The job's compute choices with the context's overrides applied, and the worker the
/// context names.
pub(super) fn remote_selection_for(job: &RenderJobFile, ctx: &ExecContext) -> RemoteSelection {
    let mut compute = job.compute;
    if let Some(target) = ctx.compute_override {
        compute.target = target;
    }
    if let Some(transfer) = ctx.transfer_override {
        compute.transfer = transfer;
    }
    if let Some(contribute) = ctx.contribute_local_override {
        compute.contribute_local = contribute;
    }
    if !crate::bridge::render_thread::remote_allowed(job.engine) {
        compute.target = ComputeChoice::Local;
    }
    convert::remote_selection(compute, ctx.worker.clone())
}

fn output_of(job: &RenderJobFile, ctx: &ExecContext) -> PathBuf {
    ctx.output_override
        .clone()
        .unwrap_or_else(|| job.output_path(&ctx.base_dir))
}

// ---- Still ---------------------------------------------------------------------------

/// What every kind of run shares: the job, its context, the taps and the cancel flag.
#[derive(Clone, Copy)]
struct RunScope<'a> {
    job: &'a RenderJobFile,
    ctx: &'a ExecContext,
    taps: &'a RenderTaps,
    cancel: &'a AtomicBool,
}

/// The job progress of one message of a still, received at `now`.
fn still_progress(
    timeline: &mut PictureTimeline,
    now: Instant,
    message: ExportProgress,
) -> JobProgress {
    timeline.take(now, &message);
    JobProgress {
        frames_done: 0,
        frames_total: 1,
        fraction: timeline.fraction(),
        eta_secs: timeline.time_left(now).map(|left| left.as_secs_f64()),
        stage: timeline.stage(),
        note: message.into_note(),
    }
}

fn execute_still(
    scope: &RunScope<'_>,
    still: &StillJob,
    scene: &SceneSnapshot,
    remote: &RemoteSelection,
    sink: &mut dyn JobSink,
) -> JobOutcome {
    let RunScope {
        job,
        ctx,
        taps,
        cancel,
    } = *scope;
    let params = ExportParams {
        engine: job.engine,
        width: job.scene.width,
        height: job.scene.height,
        samples_per_pixel: still.samples_per_pixel,
        max_bounces: job.scene.max_bounces,
    };
    let out = output_of(job, ctx);
    let mut timeline = PictureTimeline::default();
    let mut lost_light = false;
    let outcome = run_export_tapped(
        StillExport {
            scene,
            params,
            color_space: convert::color_space_of(still.color_space),
            output_path: &out,
            remote,
            local_compute: ctx.local_compute,
        },
        taps,
        cancel,
        |message: ExportProgress| {
            lost_light |= matches!(message, ExportProgress::LostLight);
            sink.progress(&still_progress(&mut timeline, Instant::now(), message));
        },
    );
    match outcome {
        ExportOutcome::Completed(result) => JobOutcome::Done {
            result,
            note: with_solve_note(None, lost_light).map(Cow::into_owned),
        },
        ExportOutcome::Cancelled => JobOutcome::Stopped {
            frames_done: Some(0),
        },
        ExportOutcome::Failed(failure) => failed(failure.kind, failure.message, Some(0)),
    }
}

// ---- Tilt video ----------------------------------------------------------------------

fn execute_video(
    scope: &RunScope<'_>,
    video: &TiltVideoJob,
    notes: &[&'static str],
    sink: &mut dyn JobSink,
) -> JobOutcome {
    let dir = output_of(scope.job, scope.ctx);
    let folder = match VideoFolder::acquire(&dir, &scope.job.token) {
        Ok(folder) => folder,
        Err(error) => return folder_failure(&dir, &error),
    };
    let revision = match frame_revision(scope.job, video, scope.taps) {
        Ok(revision) => revision,
        Err(error) => return failed(FailureKind::Input, error.to_string(), None),
    };
    if scope.ctx.restart_frames
        && let Err(error) = folder.restart()
    {
        return folder_failure(&dir, &error);
    }
    let axes: Vec<usize> = video.axes_iter().map(|axis| axis as usize).collect();
    // A plan that does not have `video.total_frames` frames is refused by the frame loop.
    let plan = FramePlan::of(&axes, video.start_deg, video.end_deg, video.step_deg);
    let (owned, existing) = match folder.frames(&revision, &plan) {
        Ok(prepared) => prepared,
        Err(error) => return folder_failure(&dir, &error),
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_video(scope, video, (&folder, &owned), existing, notes, sink)
    }));
    result.unwrap_or_else(|payload| {
        let frames_done = count_u32(owned.verified_count(&plan));
        panic_failure(&*payload, Some(frames_done))
    })
}

fn folder_failure(dir: &Path, error: &std::io::Error) -> JobOutcome {
    let kind = if error.kind() == std::io::ErrorKind::PermissionDenied {
        FailureKind::Input
    } else {
        FailureKind::Output
    };
    failed(
        kind,
        format!("Could not use the video folder {}: {error}", dir.display()),
        None,
    )
}

/// Commits explicit restart intent under the same lock used by every video writer.
pub(super) fn restart_video_output(token: &str, path: &Path) -> std::io::Result<VideoFolder> {
    let folder = VideoFolder::acquire(path, token)?;
    folder.restart()?;
    Ok(folder)
}

fn panic_failure(payload: &(dyn std::any::Any + Send), frames_done: Option<u32>) -> JobOutcome {
    let message = panic_text(payload);
    failed(
        FailureKind::Render,
        format!("The render stopped unexpectedly: {message}"),
        frames_done,
    )
}

fn count_existing(existing: &[bool]) -> u32 {
    count_u32(existing.iter().filter(|&&present| present).count())
}

fn load_scene(scope: &RunScope<'_>) -> Result<SceneSnapshot, (FailureKind, String)> {
    let job = scope.job;
    let env_map = convert::load_hdr(job, &scope.ctx.base_dir)?;
    let scene = convert::snapshot_from_job(job, env_map);
    if let Some(reason) = crate::bridge::optical_overlay::export::refusal(&scene) {
        return Err((FailureKind::Input, reason.to_string()));
    }
    Ok(scene)
}

fn run_video(
    scope: &RunScope<'_>,
    video: &TiltVideoJob,
    (folder, owned): (&VideoFolder, &OwnedFrames<'_>),
    existing: Vec<bool>,
    notes: &[&'static str],
    sink: &mut dyn JobSink,
) -> JobOutcome {
    let found = count_existing(&existing);
    if scope.cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return JobOutcome::Stopped {
            frames_done: Some(found),
        };
    }
    let scene = match load_scene(scope) {
        Ok(scene) => scene,
        Err((kind, message)) => return failed(kind, message, Some(found)),
    };
    let total = video.total_frames as usize;
    let remote = remote_selection_for(scope.job, scope.ctx);
    let request = convert::video_request_from_job(
        scope.job,
        video,
        scene,
        owned.dir().to_path_buf(),
        remote,
        scope.ctx.local_compute,
    );
    announce_notes(scope.job, notes, sink, found);
    remove_earlier_frames(scope, (folder, owned), found, sink);
    let mut reporter = SinkReporter::starting(sink, found as usize, &Instant::now);
    reporter.report(
        found as usize,
        total,
        found as f32 / total.max(1) as f32,
        None,
        None,
    );
    let frames = frames::render_frames_tapped(
        &request,
        owned,
        existing,
        scope.taps,
        scope.cancel,
        &mut reporter,
    );
    match frames {
        FramesOutcome::Done(paths) => {
            let ended = finish_video(
                video,
                &request,
                folder.root(),
                (owned, &paths, &request.plan()),
                mp4_support,
                scope.cancel,
                &mut reporter,
            );
            match ended {
                JobOutcome::Done { result, note } => JobOutcome::Done {
                    result,
                    note: with_solve_note(note.map(Cow::Owned), reporter.lost_light)
                        .map(Cow::into_owned),
                },
                other => other,
            }
        }
        FramesOutcome::Cancelled { frames_done } => JobOutcome::Stopped {
            frames_done: Some(count_u32(frames_done)),
        },
        FramesOutcome::Failed {
            message,
            frames_done,
        } => failed(FailureKind::Render, message, Some(count_u32(frames_done))),
    }
}

/// Removes the frames of older generations, which no run can use again. The scene is loaded and
/// no frame is drawn yet. Many gigabytes are read for their hash, so the row says what it waits
/// for. A removal that fails leaves files behind and the run goes on.
fn remove_earlier_frames(
    scope: &RunScope<'_>,
    (folder, owned): (&VideoFolder, &OwnedFrames<'_>),
    found: u32,
    sink: &mut dyn JobSink,
) {
    if owned.number() == 0 {
        return;
    }
    announce_notes(
        scope.job,
        &["Removing this video's earlier frames"],
        sink,
        found,
    );
    if let Err(error) = folder.drop_superseded(owned.number(), scope.cancel) {
        tracing::warn!(folder = %folder.root().display(), %error, "older video frames could not be removed");
    }
}

/// The note of a finished video: `message` when the video is not an MP4 in the asked size.
fn finished_note(outcome: &EncodeOutcome, message: String) -> Option<String> {
    matches!(
        outcome,
        EncodeOutcome::Gif { .. }
            | EncodeOutcome::Mp4 {
                reduced_to: Some(_),
                ..
            }
    )
    .then_some(message)
}

fn finish_video(
    video: &TiltVideoJob,
    request: &VideoExportRequest,
    dir: &Path,
    (owned, paths, plan): (&OwnedFrames<'_>, &[PathBuf], &FramePlan),
    support: fn() -> Mp4Support,
    cancel: &AtomicBool,
    reporter: &mut SinkReporter<'_>,
) -> JobOutcome {
    let job = encode::EncodeJob {
        out_dir: dir,
        frame_paths: paths,
        fps: video.fps,
        size: (request.width, request.height),
        color_space: request.color_space,
        out_name: &video.video_name,
    };
    let outcome = encode::encode(&job, cancel, support, &mut |share| {
        reporter.encode_progress(share);
    });
    let frames_done = count_u32(paths.len());
    if matches!(outcome, EncodeOutcome::Cancelled) {
        return JobOutcome::Stopped {
            frames_done: Some(frames_done),
        };
    }
    let kept = match settle_frames(owned, &job, &outcome, video.keep_frames, plan) {
        Ok(kept) => kept,
        Err(text) => return failed(FailureKind::Output, text, Some(frames_done)),
    };
    let (result, message) = encode_outcome_message(&outcome, kept.as_ref(), owned.dir());
    if matches!(outcome, EncodeOutcome::FramesOnly { .. }) {
        return failed(FailureKind::Output, message, Some(frames_done));
    }
    let note = finished_note(&outcome, message);
    JobOutcome::Done { result, note }
}

#[cfg(test)]
mod progress_tests;
#[cfg(test)]
mod reporter_tests;
#[cfg(test)]
mod tests;
