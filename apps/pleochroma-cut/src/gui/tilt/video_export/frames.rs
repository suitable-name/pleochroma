//! The tilt video's frame loop, free of any window: renders every frame of a sweep in
//! order, overlays the selected metrics and writes a numbered PNG sequence.
//!
//! Both the queue and direct exports supply a locked, revision-checked frame set.
//! Frames can be skipped only when that set verifies a committed file.

mod tray;

use super::{
    metrics, overlay,
    ownership::{FramePicture, OwnedFrames},
    params, render,
    run::VideoExportRequest,
};
use crate::{
    bridge::{
        export_thread::{
            AccumulationCarry, ComputeTarget, ExportProgress, RenderTaps, SceneSnapshot,
        },
        optical_overlay::export::DiagnosticError,
    },
    gui::{picture_timeline::PictureTimeline, tilt::tilt_hover_preview},
    publish::write_new,
    settings::LocalComputeTarget,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_render_jobs::JobStage;
use pleochroma_solid::text::TextError;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

use tray::tilt_frame_scene;
#[cfg(test)]
pub use tray::radii_measured;
pub use tray::{TiltTrayEffects, apply_tray_effects, distance_for, stone_radius, video_distance};

/// The tray reflection a tilt video uses when "Tray Reflection" is on in its section and the Live
/// Render's own Tray Reflection is Off: 4 %, the value the showcase renders used. (The Lighting
/// tab's Tray Reflection slider has no starting value of its own: it starts Off.)
pub const DEFAULT_VIDEO_TRAY_REFLECTION: f32 = 0.04;

/// Progress inside frame `index` (0-based) of `total`.
pub struct FrameProgress {
    /// The frame, counted from 0.
    pub index: usize,
    /// The frames of the video.
    pub total: usize,
    /// The frame's bar, 0 to 1.
    pub fraction: f32,
    /// What runs instead of the samples.
    pub stage: Option<JobStage>,
    /// A sentence for the cutter that came with this message.
    pub note: Option<String>,
    /// The frame is known to have lost light (`ExportProgress::LostLight`).
    pub lost_light: bool,
}

/// Receives the frame loop's progress. Called from the thread that renders.
pub trait FrameReporter {
    /// Progress inside a frame.
    fn frame_progress(&mut self, progress: FrameProgress);

    /// Frame `index` (0-based) is on disk. `frames_done` counts every frame now on disk,
    /// including the ones that were already there.
    fn frame_saved(&mut self, index: usize, frames_done: usize, total: usize, frame_secs: f32);

    /// The share (0..=1) of this run's rendering work that is done, said right before each
    /// [`Self::frame_saved`]. A frame that repeats an earlier pose costs nothing,
    /// so a time estimate follows this rather than the frame count. The default ignores it.
    fn work_done(&mut self, _fraction: f64) {}
}

/// How a run of the frame loop ended.
pub enum FramesOutcome {
    /// Every frame is on disk. The paths are in frame order.
    Done(Vec<PathBuf>),
    /// `cancel` was observed before every frame was on disk.
    Cancelled {
        /// Frames on disk when it stopped.
        frames_done: usize,
    },
    /// A frame's render or its PNG write failed outright.
    Failed {
        /// One plain sentence naming the frame and the problem.
        message: String,
        /// Frames on disk when it failed.
        frames_done: usize,
    },
}

/// The path of frame `index_zero_based` of `total` inside `dir`.
pub fn frame_path(dir: &Path, index_zero_based: usize, total: usize) -> PathBuf {
    dir.join(params::frame_file_name(index_zero_based + 1, total))
}

/// For each frame of `total`, whether its PNG already exists in `dir`.
#[cfg(test)]
pub fn existing_frames(dir: &Path, total: usize) -> Vec<bool> {
    (0..total)
        .map(|index| frame_path(dir, index, total).is_file())
        .collect()
}

#[cfg(test)]
fn holds_frames(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("frame_") && name.ends_with(".png")
        })
}

/// The local engines the frame loop sets up for `compute_target`: the app's own choice,
/// except under `RemoteOnly`, where the owner chose to keep this computer free and no local
/// GPU context or hybrid probe may exist.
const fn frame_local_compute(
    compute_target: ComputeTarget,
    local_compute: LocalComputeTarget,
) -> LocalComputeTarget {
    match compute_target {
        ComputeTarget::RemoteOnly => LocalComputeTarget::Cpu,
        ComputeTarget::LocalOnly | ComputeTarget::Both => local_compute,
    }
}

/// The legend file of a diagnostic video, one for the whole folder.
pub(super) const LEGEND_FILE: &str = "optical.txt";

/// The sentence of the diagnostic legend about the angles the video visits.
fn sweep_line(request: &VideoExportRequest) -> String {
    let (start, end, step) = (request.start_deg, request.end_deg, request.step_deg);
    if let [axis] = request.axes.as_slice() {
        format!(
            "Sweep about the {} degree axis; start {start}; end {end}; step {step} degrees; every frame is traced at its exact signed pose.",
            super::axis_degrees(*axis)
        )
    } else {
        let axes: Vec<String> = request
            .axes
            .iter()
            .map(|&axis| super::axis_degrees(axis))
            .collect();
        format!(
            "Sweep about the {} degree axes in turn, each rocked 0 -> end -> start -> 0; start {start}; end {end}; step {step} degrees; every frame is traced at its exact signed pose.",
            axes.join(", ")
        )
    }
}

/// A legend is published once. A collision is acceptable only if it already describes these frames.
fn prepare_legend(request: &VideoExportRequest) -> Result<(), String> {
    use crate::bridge::optical_overlay::export::{refusal, sweep_legend};
    if let Some(reason) = refusal(&request.scene) {
        return Err(reason.to_string());
    }
    let path = request.out_dir.join(LEGEND_FILE);
    let sweep = sweep_line(request);
    let Some(legend) = sweep_legend(&request.scene, request.width, request.height, &sweep) else {
        return Ok(());
    };
    match write_new(&path, legend.as_bytes()) {
        Err(error)
            if error.kind() == std::io::ErrorKind::AlreadyExists
                && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file())
                && std::fs::read(&path).is_ok_and(|bytes| bytes == legend.as_bytes()) =>
        {
            Ok(())
        }
        result => result.map_err(|error| format!("Diagnostic legend {}: {error}", path.display())),
    }
}

/// The GPU backend a sweep traces with: acquired only when the local compute target uses
/// the GPU and some frame still has to be rendered. One function for every build: the
/// `gpu` feature only changes what `GpuBackend::acquire` finds.
fn acquire_gpu(local_compute: LocalComputeTarget, needs_render: bool) -> GpuBackend {
    if uses_gpu(local_compute, needs_render) {
        GpuBackend::acquire()
    } else {
        GpuBackend::disabled()
    }
}

/// Whether a sweep that still has frames to render (`needs_render`) traces on the GPU under
/// `local_compute`.
const fn uses_gpu(local_compute: LocalComputeTarget, needs_render: bool) -> bool {
    needs_render
        && matches!(
            local_compute,
            LocalComputeTarget::CpuGpu | LocalComputeTarget::Gpu
        )
}

/// The image roll, in radians, added to the scene's own for frames about `axis_index` in a
/// video over `axes`: the first axis's azimuth minus this one's.
///
/// Table-up, the camera's image basis turns with the azimuth (`Camera::new`), so without
/// this every axis would show the face-up stone turned by the angle between the axes and a
/// multi-axis video would jump at each joint. Rolled back by that angle, the stone keeps
/// the orientation the first axis shows it in, and each axis tilts it in its own direction
/// on screen. Zero for the first axis, so a one-axis video is unchanged.
#[must_use]
pub fn axis_roll(axes: &[usize], axis_index: usize) -> f32 {
    let azimuth = |index: usize| {
        pleochroma::color::metrics::PROFILE_AZIMUTHS_DEG
            .get(index)
            .copied()
            .unwrap_or(0.0)
    };
    let first = axes.first().copied().unwrap_or(axis_index);
    (azimuth(first) - azimuth(axis_index)).to_radians()
}

/// Draws the optical diagnostics over frame `(index, total)`'s `rgba`, when the scene asks for
/// them, and says whether it did (the frame then needs its caption,
/// [`overlay::draw_diagnostic_caption`]). They fill the second half of the frame's progress.
fn overlay_diagnostics(
    request: &VideoExportRequest,
    scene: &crate::bridge::export_thread::SceneSnapshot,
    pose: [f32; 2],
    (index, total): (usize, usize),
    rgba: &mut [u8],
    cancel: &AtomicBool,
    reporter: &mut dyn FrameReporter,
) -> Result<bool, DiagnosticError> {
    let mut report_diagnostics = |fraction: f32| {
        reporter.frame_progress(FrameProgress {
            index,
            total,
            fraction: fraction.mul_add(0.5, 0.5),
            stage: Some(JobStage::Diagnostics),
            note: None,
            lost_light: false,
        });
    };
    let applied = crate::bridge::optical_overlay::export::apply(
        scene,
        pose,
        crate::bridge::optical_overlay::export::Picture {
            width: request.width,
            height: request.height,
            color_space: request.color_space,
            rgba: &mut *rgba,
        },
        cancel,
        &mut report_diagnostics,
    )?;
    Ok(applied.is_some())
}

/// The failure of a frame whose file `path` could not be written.
fn write_failure(path: &Path, error: &dyn std::fmt::Display, frames_done: usize) -> FramesOutcome {
    FramesOutcome::Failed {
        message: format!("Failed to write {}: {error}", path.display()),
        frames_done,
    }
}

/// The share of a frame's progress the beauty render fills: with diagnostics it fills the first
/// half and the diagnostic pass the second half.
const fn beauty_share(request: &VideoExportRequest) -> f32 {
    if request.scene.optical_diagnostics.is_some() {
        0.5
    } else {
        1.0
    }
}

/// `done` of `total` frames to render as a share (0..=1); nothing to render counts as done.
fn work_share(done: usize, total: usize) -> f64 {
    if total == 0 {
        1.0
    } else {
        done as f64 / total as f64
    }
}

/// How a sweep ends when the diagnostic pass of a frame stops with `error`.
fn diagnostics_stopped(error: DiagnosticError, frames_done: usize) -> FramesOutcome {
    let message = match error {
        DiagnosticError::Cancelled => return FramesOutcome::Cancelled { frames_done },
        DiagnosticError::Refused(reason) => reason.to_owned(),
        DiagnosticError::Failed(reason) => reason,
    };
    FramesOutcome::Failed {
        message,
        frames_done,
    }
}

/// The shaper of the frames' texts, or the failure that ends the video when the fonts did not
/// open (`opened`): no frame is written without its text.
fn frame_text(
    opened: Result<overlay::OverlayText, TextError>,
    frames_done: usize,
) -> Result<overlay::OverlayText, FramesOutcome> {
    opened.map_err(|error| FramesOutcome::Failed {
        message: format!("The text of the video frames cannot be drawn: {error}"),
        frames_done,
    })
}

/// The failure that ends the video when a letter of the texts of frame `(index, total)` was too
/// large to draw (the frame would be written with missing text), `None` when all were drawn.
fn skipped_letters(
    text: &overlay::OverlayText,
    (index, total): (usize, usize),
    frames_done: usize,
) -> Option<FramesOutcome> {
    (text.skipped_glyphs() > 0).then(|| FramesOutcome::Failed {
        message: format!(
            "Frame {} of {total}: a letter of its text is too large to draw",
            index + 1
        ),
        frames_done,
    })
}

/// What a sweep has to do, worked out before the first frame.
struct Sweep {
    /// The full pose list, not a per-index computation: at most four axes rocked at the finest
    /// 0.01° step (~72k small poses, about a megabyte), negligible next to the per-frame RGBA
    /// buffers the loop deliberately never holds more than one of at a time.
    ///
    /// A pose the video shows again (the way back of a rocking axis, face-up between its legs)
    /// is the same picture. It gets no file while the video is made: ffmpeg gets the file of
    /// the frame that showed it first.
    plan: params::FramePlan,
    /// For each frame, whether its picture is already on disk (all `false` unless resuming).
    existing: Vec<bool>,
    /// How many frames have their picture on disk already.
    frames_done: usize,
    /// This run's rendering work: the pictures not on disk yet.
    to_render: usize,
}

impl Sweep {
    /// The plan of `request`, after its legend was checked.
    ///
    /// # Errors
    ///
    /// The outcome that ends the video before any frame: the sweep and the video disagree on
    /// the frame count, or the diagnostic legend does not match the frames on disk.
    fn plan(request: &VideoExportRequest, existing: Vec<bool>) -> Result<Self, FramesOutcome> {
        let plan = request.plan();
        let total = request.total_frames;
        if plan.total() != total {
            let on_disk = existing.iter().filter(|&&present| present).count();
            return Err(FramesOutcome::Failed {
                message: format!(
                    "The sweep gives {} frames, but the video expects {total}.",
                    plan.total()
                ),
                frames_done: on_disk,
            });
        }
        let mut sweep = Self {
            plan,
            existing,
            frames_done: 0,
            to_render: 0,
        };
        sweep.frames_done = (0..total).filter(|&index| sweep.is_on_disk(index)).count();
        sweep.to_render = (0..total)
            .filter(|&index| !sweep.is_on_disk(index) && !sweep.plan.is_repeat(index))
            .count();
        prepare_legend(request).map_err(|message| FramesOutcome::Failed {
            message,
            frames_done: sweep.frames_done,
        })?;
        Ok(sweep)
    }

    /// Whether frame `index` is on disk already.
    fn is_on_disk(&self, index: usize) -> bool {
        self.existing.get(index).copied().unwrap_or(false)
    }
}

/// The compute setup, once for the whole video: the GPU backend, the accumulation carry and the
/// compute configuration.
///
/// Adapter acquisition, remote probing, and hybrid/remote calibration are all far too slow to
/// repeat every frame -- see `AccumulationCarry`'s own doc comment for what the carry seeds
/// forward from frame to frame. A sweep with nothing left to render (`needs_render` false)
/// acquires nothing.
fn compute_setup(
    request: &VideoExportRequest,
    taps: &RenderTaps,
    needs_render: bool,
) -> (GpuBackend, AccumulationCarry, render::VideoComputeConfig) {
    // `Remote only` traces nothing here: `local_compute` becomes the CPU alone (no hybrid
    // calibration probe, which would trace locally) and no GPU adapter is acquired.
    let local_compute = frame_local_compute(request.remote.compute_target, request.local_compute);
    let gpu = acquire_gpu(
        if request.scene.engine.is_ray() {
            LocalComputeTarget::Cpu
        } else {
            local_compute
        },
        needs_render,
    );
    // The caller's adaptive settings (the command line's flags) win over the request's own
    // ("Adaptive Sampling" in the section, or the job file); with neither, the taps are
    // the caller's, byte for byte.
    let mut frame_taps = taps.clone();
    if frame_taps.adaptive.is_none() {
        frame_taps.adaptive = request.adaptive;
    }
    // The same for the path cache: the caller's (`--path-cache`) wins, else the request's.
    if frame_taps.path_cache.is_none() {
        frame_taps.path_cache = request.path_cache;
    }
    let config = render::VideoComputeConfig {
        remote: request.remote.clone(),
        local_compute,
    };
    (gpu, AccumulationCarry::with_taps(frame_taps), config)
}

/// The picture of a rendered frame, or the outcome that ends the video (cancelled, or the
/// render's failure naming frame `(index, total)`).
fn rendered_rgba(
    outcome: render::FrameOutcome,
    (index, total): (usize, usize),
    frames_done: usize,
) -> Result<Vec<u8>, FramesOutcome> {
    match outcome {
        render::FrameOutcome::Rendered(rgba) => Ok(rgba),
        render::FrameOutcome::Cancelled => Err(FramesOutcome::Cancelled { frames_done }),
        render::FrameOutcome::Failed(message) => Err(FramesOutcome::Failed {
            message: format!("Frame {} of {total}: {message}", index + 1),
            frames_done,
        }),
    }
}

/// One pose shared by the rendered frame, its diagnostics and its captions.
struct FrameTexts<'a> {
    request: &'a VideoExportRequest,
    scene: &'a SceneSnapshot,
    /// The camera's yaw.
    yaw: f32,
    /// The camera's pitch.
    pitch: f32,
    axis_index: usize,
    tilt_deg: f64,
    /// The frame's `(index, total)`, zero-based.
    position: (usize, usize),
}

impl<'a> FrameTexts<'a> {
    fn for_pose(
        request: &'a VideoExportRequest,
        scene: &'a mut SceneSnapshot,
        pose: &params::FramePose,
        position: (usize, usize),
    ) -> Self {
        let tilt_deg = pose.tilt_deg;
        let (yaw, pitch) = tilt_hover_preview::camera_pose_for_axis_tilt(pose.axis_index, tilt_deg);
        scene.camera_roll = request.scene.camera_roll + axis_roll(&request.axes, pose.axis_index);
        Self {
            request,
            scene,
            yaw,
            pitch,
            axis_index: pose.axis_index,
            tilt_deg,
            position,
        }
    }

    const fn render_request(&self) -> render::FrameRequest<'_> {
        render::FrameRequest {
            scene: self.scene,
            width: self.request.width,
            height: self.request.height,
            samples_per_pixel: self.request.samples_per_pixel,
            pose: (self.yaw, self.pitch),
            color_space: self.request.color_space,
        }
    }
}

/// Draws the texts of a frame into `rgba`: the optical diagnostics and their caption, then the
/// readout of the selected metrics. The outcome that ends the video is the error: the
/// diagnostics stopped (cancelled or failed), or a letter was too large to draw.
fn draw_frame_texts(
    frame: &FrameTexts<'_>,
    rgba: &mut [u8],
    (text, angle): (&mut overlay::OverlayText, overlay::AngleFormat),
    (cancel, reporter): (&AtomicBool, &mut dyn FrameReporter),
    frames_done: usize,
) -> Result<(), FramesOutcome> {
    let request = frame.request;
    match overlay_diagnostics(
        request,
        frame.scene,
        [frame.yaw, frame.pitch],
        frame.position,
        rgba,
        cancel,
        reporter,
    ) {
        Ok(true) => overlay::draw_diagnostic_caption(text, rgba, request.width, request.height),
        Ok(false) => {}
        Err(error) => return Err(diagnostics_stopped(error, frames_done)),
    }
    let curves = request
        .axes
        .iter()
        .position(|&axis| axis == frame.axis_index)
        .and_then(|slot| request.curves.get(slot));
    if request.selection.count() > 0
        && let Some(curves) = curves
    {
        let readings = metrics::readings_for_frame(request.selection, curves, frame.tilt_deg);
        overlay::draw_overlay(text, rgba, request.width, request.height, &readings, angle);
    }
    skipped_letters(text, frame.position, frames_done).map_or(Ok(()), Err)
}

/// The frame `rgba` of `request` as it goes to disk.
const fn finished_picture<'a>(request: &VideoExportRequest, rgba: &'a [u8]) -> FramePicture<'a> {
    FramePicture {
        width: request.width,
        height: request.height,
        rgba,
        color_space: request.color_space,
    }
}

/// Renders the missing pictures in order. A frame that repeats a pose renders nothing: its
/// path in the answer is that of the picture.
/// The caller keeps the same destination lock through animation publication.
pub(in crate::gui) fn render_frames_tapped(
    request: &VideoExportRequest,
    owned: &OwnedFrames<'_>,
    existing: Vec<bool>,
    taps: &RenderTaps,
    cancel: &AtomicBool,
    reporter: &mut dyn FrameReporter,
) -> FramesOutcome {
    let sweep = match Sweep::plan(request, existing) {
        Ok(sweep) => sweep,
        Err(outcome) => return outcome,
    };
    let (poses, total) = (sweep.plan.poses(), request.total_frames);
    let to_render = sweep.to_render;
    let mut frame_paths = Vec::with_capacity(total);
    let mut frames_done = sweep.frames_done;
    let mut rendered = 0_usize;
    // What a repeated frame reports as its time: the last rendered frame's.
    let mut last_frame_secs = 0.0_f32;
    let beauty_share = beauty_share(request);
    let (gpu, mut carry, config) = compute_setup(request, taps, to_render > 0);
    // Only the image roll changes from axis to axis (`axis_roll`); one copy of the scene
    // for the whole video carries it. The framing (centred, fitted distance) is the video's
    // own and the same for every frame, so the joints between axes do not jump.
    let mut scene = tilt_frame_scene(&request.scene, request.width, request.height);
    // The shaper of the readout and the caption: its caches last for the whole video, so a
    // frame that prints the same words shapes nothing.
    let mut text = match frame_text(overlay::OverlayText::new(request.color_space), frames_done) {
        Ok(text) => text,
        Err(outcome) => return outcome,
    };
    // One format of the angle for the whole video, so the numbers do not jump.
    let angle =
        overlay::AngleFormat::for_sweep(request.start_deg, request.end_deg, request.step_deg);

    for (index, pose) in poses.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return FramesOutcome::Cancelled { frames_done };
        }
        let path = frame_path(owned.dir(), sweep.plan.picture_of(index), total);
        if sweep.is_on_disk(index) {
            frame_paths.push(path);
            continue;
        }
        // The picture of a repeat is on disk by now (rendered or already there).
        if sweep.plan.is_repeat(index) {
            frame_paths.push(path);
            frames_done += 1;
            reporter.work_done(work_share(rendered, to_render));
            reporter.frame_saved(index, frames_done, total, last_frame_secs);
            continue;
        }
        let started = Instant::now();
        let frame = FrameTexts::for_pose(request, &mut scene, pose, (index, total));
        if taps.sink.is_some() {
            carry.set_frame_name(
                path.file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned()),
            );
        }

        let mut timeline = PictureTimeline::default();
        let outcome = render::render_frame_rgba(
            &frame.render_request(),
            &config,
            &gpu,
            &mut carry,
            cancel,
            |progress| {
                timeline.take(Instant::now(), &progress);
                let lost_light = matches!(progress, ExportProgress::LostLight);
                reporter.frame_progress(FrameProgress {
                    index,
                    total,
                    fraction: timeline.fraction() * beauty_share,
                    stage: timeline.stage(),
                    note: progress.into_note(),
                    lost_light,
                });
            },
        );
        let mut rgba = match rendered_rgba(outcome, (index, total), frames_done) {
            Ok(rgba) => rgba,
            Err(outcome) => return outcome,
        };
        if let Err(outcome) = draw_frame_texts(
            &frame,
            &mut rgba,
            (&mut text, angle),
            (cancel, &mut *reporter),
            frames_done,
        ) {
            return outcome;
        }

        if let Err(e) = owned.publish_png(&path, &finished_picture(request, &rgba)) {
            return write_failure(&path, &e, frames_done);
        }
        frame_paths.push(path);
        frames_done += 1;
        rendered += 1;
        last_frame_secs = started.elapsed().as_secs_f32();
        reporter.work_done(work_share(rendered, to_render));
        reporter.frame_saved(index, frames_done, total, last_frame_secs);
    }
    FramesOutcome::Done(frame_paths)
}

#[cfg(test)]
pub(super) mod tests;
