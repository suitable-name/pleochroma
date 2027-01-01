//! The background thread that renders every frame and writes the PNG sequence.
//!
//! It overlays the selected metrics and hands off to `encode` once the sweep finishes or is
//! cancelled. Kept separate from `mod.rs`'s UI-thread wiring so neither file grows past
//! clippy's function-length lint.
//!
//! # Pausing the live viewport for the whole video
//!
//! A local video renders on the GPU adapter and CPU that the live viewport also uses
//! (`render::render_frame_rgba`), so it follows the same rule as a still-image export:
//! the app runs one GPU program at a time. The run holds a `LiveViewHold`, which
//! `direct.rs::start_video_run` takes before [`spawn`]. The thread owns it and drops it when
//! the run ends, also after a panic and when the thread cannot start, so the viewport
//! cannot stay paused once the video ends.
//!
//! A `RemoteOnly` video holds none ([`pauses_viewport`]). It traces nothing locally,
//! so the viewport stays usable for the whole video.

use crate::gui::messages::MessageKind;
use super::{
    encode::{self, EncodeOutcome, Mp4Support, mp4_support},
    finish::{KeptFrames, encode_outcome_message, settle_frames},
    frames::{self, FrameProgress, FrameReporter, FramesOutcome},
    metrics,
    ownership::VideoFolder,
    params,
};
use crate::{
    ActivityModel, MainWindow, TiltModel, TiltVideoExportModel,
    bridge::{
        export_thread::{RemoteSelection, RenderTaps, SceneSnapshot},
        solve_note::with_solve_note,
    },
    gui::{
        background::guarded,
        live_view_hold::LiveViewHold,
        progress_eta::{EtaEstimator, PercentSteps, format_eta},
    },
    settings::LocalComputeTarget,
};
use pleochroma::{
    color::ColorSpace,
    renderer::{accel::PathCacheSettings, adaptive::AdaptiveSettings},
};
use pleochroma_render_jobs::JobStage;
use slint::ComponentHandle;
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
    time::Instant,
};

/// Everything one video export run needs, built once on the UI thread.
///
/// Every field is `Send`, the same bar as `bridge::export_thread::spawn_export`'s request
/// state. Render jobs build the same request (`gui::render_jobs::convert`) and run it through
/// [`frames::render_frames_tapped`].
pub struct VideoExportRequest {
    pub scene: SceneSnapshot,
    /// The sweep axes in play order (indices into `PROFILE_AZIMUTHS_DEG`), never empty.
    /// Each axis is one `start -> end` pass; several run back to back (`params::frame_poses`).
    pub axes: Vec<usize>,
    pub start_deg: f64,
    pub end_deg: f64,
    pub step_deg: f64,
    pub total_frames: usize,
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub samples_per_pixel: u32,
    pub color_space: ColorSpace,
    pub out_dir: PathBuf,
    pub out_name: String,
    pub selection: metrics::MetricSelection,
    /// One set of curves per entry of `axes`, in the same order.
    pub curves: Vec<metrics::MetricCurves>,
    pub keep_frames: bool,
    /// The "Compute" choice (`RemoteOnly` traces nothing locally, see the module doc), the
    /// remote endpoint (`AppSettings::remote`) and the "Transfer" choice.
    pub remote: RemoteSelection,
    /// The persisted CPU/CPU+GPU/GPU setting (`RenderContext::local_compute_target`).
    pub local_compute: LocalComputeTarget,
    /// "Adaptive Sampling": each frame stops its tiles once they are clean enough, with
    /// `samples_per_pixel` as the cap. `None` is the plain render.
    pub adaptive: Option<AdaptiveSettings>,
    /// "Path Cache": each frame shades its stone from cached light paths. `persist` is
    /// "Keep Path Cache for This Video". `None` is the plain render.
    pub path_cache: Option<PathCacheSettings>,
}

impl VideoExportRequest {
    /// The frames of the video and which of them repeat a picture.
    #[must_use]
    pub fn plan(&self) -> params::FramePlan {
        params::FramePlan::of(&self.axes, self.start_deg, self.end_deg, self.step_deg)
    }
}

/// Claims a free folder for a video of this run only and puts its path into `request`.
///
/// A video of the dialog cannot be continued, so its folder keeps no bookkeeping.
///
/// # Errors
///
/// The sentence for the cutter; `request` keeps the wanted path then.
fn claim(request: &mut VideoExportRequest) -> Result<VideoFolder, String> {
    let folder = VideoFolder::for_one_run(&request.out_dir).map_err(|error| {
        format!(
            "Could not claim the video folder {}: {error}",
            request.out_dir.display()
        )
    })?;
    request.out_dir = folder.root().to_path_buf();
    Ok(folder)
}

/// Spawns the background render loop for `request`, without blocking the UI thread.
///
/// The thread claims the folder first ([`claim`]); `request.out_dir` is the wanted place.
///
/// `cancel` is read before each frame, inside it (between samples, tiles and remote answers)
/// and by the encoder. A stopped frame is not written.
///
/// `activity_id` is the `crate::ActivityModel` id registered for this run. Every exit
/// path finishes it, and each frame reports its progress to it. `hold` is the run's pause of
/// the live viewport (see the module doc).
pub(super) fn spawn(
    ui_weak: slint::Weak<MainWindow>,
    hold: Option<LiveViewHold>,
    request: VideoExportRequest,
    cancel: Arc<AtomicBool>,
    activity_id: i32,
) {
    let ui_refused = ui_weak.clone();
    // The thread takes the request, and a refused start still has to name the place.
    let wanted = request.out_dir.clone();
    let started = crate::gui::thread_start::start_thread("tilt-video-export", move || {
        let _writing = crate::gui::export_run::writing();
        let mut request = request;
        let mut claimed = None;
        let mut reporter = SlintFrameReporter {
            ui_weak: ui_weak.clone(),
            activity_id,
            eta: EtaEstimator::default(),
            work: None,
            lost_light: false,
            status: StatusLine::default(),
            percent: PercentSteps::default(),
        };
        // The pause ends here, before the end of the run is reported.
        let end = run_held(hold, || match claim(&mut request) {
            Ok(folder) => {
                let folder = claimed.insert(folder);
                produce(&request, folder, &cancel, &mut reporter, mp4_support)
            }
            Err(message) => RunEnd::Failed {
                message,
                frames_done: 0,
            },
        })
        .unwrap_or_else(|text| RunEnd::Failed {
            message: format!("Video export failed unexpectedly: {text}"),
            // How far the work came is not known: count what is there.
            frames_done: claimed
                .as_ref()
                .map_or(0, |folder| existing_png_count(folder.root())),
        });
        // Before the report, so that the folder is finished when the message appears. A
        // folder that was not claimed has nothing to give back.
        if let Some(folder) = claimed {
            finish_run(&end, folder);
        }
        report_end(&ui_weak, &request.out_dir, &end, reporter.lost_light, activity_id);
    });
    if let Err(error) = started {
        // The same end as a failed run: the running flag and the activity go back. The hold
        // was dropped with the closure.
        let end = RunEnd::Failed {
            message: crate::gui::thread_start::refusal_sentence(
                "The video export could not start",
                &error,
            ),
            frames_done: 0,
        };
        report_end(&ui_refused, &wanted, &end, false, activity_id);
    }
}

/// Runs `work` and gives `hold` back afterwards, also when `work` panics.
///
/// # Errors
///
/// The text of the panic of `work`.
fn run_held<T>(hold: Option<LiveViewHold>, work: impl FnOnce() -> T) -> Result<T, String> {
    let ended = guarded("tilt-video-export", work);
    drop(hold);
    ended
}

/// Whether `request`'s run pauses the live viewport: false only under `RemoteOnly`,
/// which traces nothing on this computer. `direct.rs::start_video_run` takes a
/// `LiveViewHold` exactly when this is true.
pub(super) const fn pauses_viewport(request: &VideoExportRequest) -> bool {
    request.remote.compute_target.pauses_live_viewport()
}

/// What a cancelled run did with the frames it had rendered.
#[derive(Debug, PartialEq, Eq)]
enum FramesLeft {
    /// No frame had been rendered.
    None,
    /// This many frames were removed.
    Deleted(usize),
    /// This many frames are in the folder, because the cutter asked to keep them.
    Kept(usize),
    /// The frames could not be removed.
    NotDeleted { count: usize, error: String },
}

/// Deals with the `done` frames of a cancelled run.
///
/// `discard` removes them; it is asked only when there are frames and they are not kept.
fn frames_left(done: usize, keep: bool, discard: impl FnOnce() -> io::Result<()>) -> FramesLeft {
    if done == 0 {
        return FramesLeft::None;
    }
    if keep {
        return FramesLeft::Kept(done);
    }
    match discard() {
        Ok(()) => FramesLeft::Deleted(done),
        Err(error) => FramesLeft::NotDeleted {
            count: done,
            error: error.to_string(),
        },
    }
}

/// Gives the folder of a run back, however the run ended.
///
/// The diagnostic legend stays when it describes a video or frames that are there; the marker
/// goes, and the folder too when nothing is left in it.
fn finish_run(end: &RunEnd, folder: VideoFolder) {
    let keep_legend = !matches!(
        end,
        RunEnd::Cancelled {
            left: FramesLeft::None | FramesLeft::Deleted(_)
        }
    );
    let root = folder.root().to_path_buf();
    if let Err(error) = folder.release(keep_legend) {
        tracing::warn!(
            "Could not give back the video folder {}: {error}",
            root.display()
        );
    }
}

/// The number of frame pictures in `folder`; 0 when it cannot be read.
fn existing_png_count(folder: &Path) -> usize {
    std::fs::read_dir(folder).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| {
                let name = entry.file_name();
                name.to_str().is_some_and(|name| {
                    name.starts_with("frame_")
                        && Path::new(name).extension().is_some_and(|ext| ext == "png")
                })
            })
            .count()
    })
}

/// The sentence about how a video in `folder` ended.
fn end_text(end: &RunEnd, folder: &Path) -> String {
    match end {
        RunEnd::Finished { outcome, kept } => {
            encode_outcome_message(outcome, kept.as_ref(), folder).1
        }
        RunEnd::Cancelled { left } => cancelled_text(left, folder),
        RunEnd::Failed {
            message,
            frames_done: 0,
        } => message.clone(),
        RunEnd::Failed { message, .. } => {
            // The messages of the frame loop end without a full stop.
            let stop = if message.ends_with(['.', '!', '?']) {
                ""
            } else {
                "."
            };
            format!(
                "{message}{stop} The frames rendered so far are in {}.",
                folder.display()
            )
        }
    }
}

/// The sentence about a cancelled video and its frames.
fn cancelled_text(left: &FramesLeft, folder: &Path) -> String {
    const CANCELLED: &str = "Video export cancelled.";
    let folder = folder.display();
    match left {
        FramesLeft::None => CANCELLED.to_owned(),
        FramesLeft::Deleted(1) => format!("{CANCELLED} Its 1 frame was deleted."),
        FramesLeft::Deleted(count) => format!("{CANCELLED} Its {count} frames were deleted."),
        FramesLeft::Kept(1) => format!("{CANCELLED} Its 1 frame is in {folder}."),
        FramesLeft::Kept(count) => format!("{CANCELLED} Its {count} frames are in {folder}."),
        FramesLeft::NotDeleted { count: 1, error } => format!(
            "{CANCELLED} Its 1 frame could not be deleted and is in {folder}: {error}"
        ),
        FramesLeft::NotDeleted { count, error } => format!(
            "{CANCELLED} Its {count} frames could not be deleted and are in {folder}: {error}"
        ),
    }
}

/// How a direct export ended.
#[derive(Debug)]
enum RunEnd {
    /// `outcome` is an MP4 or a GIF; `kept` the frames that stay beside it.
    Finished {
        outcome: EncodeOutcome,
        kept: Option<KeptFrames>,
    },
    /// The cutter stopped it; `left` says what became of the frames.
    Cancelled { left: FramesLeft },
    /// `message` says why, with `frames_done` frames on disk that it does not name itself.
    Failed { message: String, frames_done: usize },
}

/// A [`FrameReporter`] that is also told about the encode of the finished frames.
trait VideoReporter: FrameReporter {
    /// The share (0..=1) of the frames that are encoded.
    fn encode_progress(&mut self, share: f32);
}

/// Renders and encodes `request` into `folder`, and says how it ended.
fn produce(
    request: &VideoExportRequest,
    folder: &VideoFolder,
    cancel: &AtomicBool,
    reporter: &mut impl VideoReporter,
    support: fn() -> Mp4Support,
) -> RunEnd {
    let plan = request.plan();
    let (owned, existing) = match folder.frames("direct", &plan) {
        Ok(prepared) => prepared,
        Err(error) => {
            return RunEnd::Failed {
                message: format!("Could not prepare the video frames: {error}"),
                frames_done: 0,
            };
        }
    };
    // This direct run is the only run that can own this token, and starts with no frames.
    let outcome = frames::render_frames_tapped(
        request,
        &owned,
        existing,
        &RenderTaps::default(),
        cancel,
        reporter,
    );
    let frame_paths = match outcome {
        FramesOutcome::Done(paths) => paths,
        FramesOutcome::Cancelled { frames_done } => {
            let left = frames_left(frames_done, request.keep_frames, || {
                owned.discard(&numbered_frames(owned.dir(), request.total_frames))
            });
            return RunEnd::Cancelled { left };
        }
        FramesOutcome::Failed {
            message,
            frames_done,
        } => {
            return RunEnd::Failed {
                message,
                frames_done,
            };
        }
    };
    let job = encode::EncodeJob {
        out_dir: folder.root(),
        frame_paths: &frame_paths,
        fps: request.fps,
        size: (request.width, request.height),
        color_space: request.color_space,
        out_name: &request.out_name,
    };
    let encoded = encode::encode(&job, cancel, support, &mut |share| {
        reporter.encode_progress(share);
    });
    end_of_encode(
        encoded,
        (frame_paths.len(), owned.dir()),
        request.keep_frames,
        || owned.discard(&numbered_frames(owned.dir(), request.total_frames)),
        |outcome| settle_frames(&owned, &job, outcome, request.keep_frames, &plan),
    )
}

/// The numbered path of every frame of a video of `total` frames in `dir`.
fn numbered_frames(dir: &Path, total: usize) -> Vec<PathBuf> {
    (0..total)
        .map(|index| frames::frame_path(dir, index, total))
        .collect()
}

/// The end of a run whose encoder answered `outcome`.
///
/// `count` frames lie in `dir`. After a cancel `discard` deletes them unless they are kept.
/// Every other outcome is settled by `settle` (see [`settle_frames`]).
fn end_of_encode(
    outcome: EncodeOutcome,
    (count, dir): (usize, &Path),
    keep: bool,
    discard: impl FnOnce() -> io::Result<()>,
    settle: impl FnOnce(&EncodeOutcome) -> Result<Option<KeptFrames>, String>,
) -> RunEnd {
    if matches!(outcome, EncodeOutcome::Cancelled) {
        return RunEnd::Cancelled {
            left: frames_left(count, keep, discard),
        };
    }
    let kept = match settle(&outcome) {
        Ok(kept) => kept,
        Err(message) => {
            return RunEnd::Failed {
                message,
                frames_done: 0,
            };
        }
    };
    // The sentence names the folder of the frames itself.
    if matches!(outcome, EncodeOutcome::FramesOnly { .. }) {
        return RunEnd::Failed {
            message: encode_outcome_message(&outcome, kept.as_ref(), dir).1,
            frames_done: 0,
        };
    }
    RunEnd::Finished { outcome, kept }
}

/// Writes frame progress into `TiltVideoExportModel` and the status strip's `ActivityChip`.
struct SlintFrameReporter {
    ui_weak: slint::Weak<MainWindow>,
    activity_id: i32,
    eta: EtaEstimator,
    /// Rendering work done as of the next saved frame (`FrameReporter::work_done`). Copied
    /// frames cost nothing, so the estimate follows this, not the frame count.
    work: Option<f64>,
    /// Whether a frame reported light lost to a failed field solve: the finished video's
    /// message says so again, since it replaces the progress note.
    lost_light: bool,
    /// The line under the video's bar.
    status: StatusLine,
    /// The encode is posted once for each whole percent.
    percent: PercentSteps,
}

/// The line under the video's bar: the stage, else the last note, else "Rendering...".
#[derive(Default)]
struct StatusLine {
    last_note: Option<String>,
    shown: String,
}

impl StatusLine {
    /// The text to write, only when it differs from what is shown.
    fn next(&mut self, stage: Option<JobStage>, note: Option<String>) -> Option<String> {
        if note.is_some() {
            self.last_note = note;
        }
        let text = stage
            .map(JobStage::text)
            .or_else(|| self.last_note.clone())
            .unwrap_or_else(|| "Rendering...".to_owned());
        if text == self.shown {
            return None;
        }
        self.shown.clone_from(&text);
        Some(text)
    }
}

/// The finished video's message, with the solve note when a frame lost light.
fn done_message(message: String, lost_light: bool) -> String {
    with_solve_note(Some(message.into()), lost_light)
        .unwrap_or_default()
        .into_owned()
}

impl FrameReporter for SlintFrameReporter {
    fn frame_progress(&mut self, progress: FrameProgress) {
        self.lost_light |= progress.lost_light;
        let status = self.status.next(progress.stage, progress.note);
        report_frame_progress(
            &self.ui_weak,
            progress.index,
            progress.total,
            progress.fraction,
            status,
            self.activity_id,
        );
    }

    fn frame_saved(&mut self, _index: usize, frames_done: usize, total: usize, frame_secs: f32) {
        let now = Instant::now();
        let by_count = frames_done as f64 / total.max(1) as f64;
        let work = self.work.take().unwrap_or(by_count);
        self.eta.observe(now, work);
        report_progress(
            &self.ui_weak,
            frames_done,
            total,
            frame_secs,
            format_eta(self.eta.eta(now)),
            self.activity_id,
        );
    }

    fn work_done(&mut self, fraction: f64) {
        self.work = Some(fraction);
    }
}

impl VideoReporter for SlintFrameReporter {
    fn encode_progress(&mut self, share: f32) {
        let Some(share) = self.percent.step(share) else {
            return;
        };
        let activity_id = self.activity_id;
        let _ = self
            .ui_weak
            .upgrade_in_event_loop(move |ui| show_encoding(&ui, share, activity_id));
    }
}

/// Shows that `share` of the finished frames is encoded.
///
/// It goes to the video section and to the activity `activity_id`.
fn show_encoding(ui: &MainWindow, share: f32, activity_id: i32) {
    let model = ui.global::<TiltVideoExportModel>();
    model.set_encoding(true);
    model.set_progress(share);
    model.set_eta_text(String::new().into());
    model.set_status_message("Encoding the video...".into());
    ui.global::<ActivityModel>()
        .invoke_progress_external(activity_id, share);
}

/// Reports one completed frame: its counter, its time, and the status strip's fraction.
///
/// [`report_frame_progress`] adds sample progress within the frame, so the bar moves
/// continuously.
///
/// The caller formats `eta_text` (`gui::progress_eta::format_eta`), which keeps this a
/// plain UI-thread setter.
fn report_progress(
    ui_weak: &slint::Weak<MainWindow>,
    done: usize,
    total: usize,
    last_frame_secs: f32,
    eta_text: String,
    activity_id: i32,
) {
    let ui_weak = ui_weak.clone();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        let model = ui.global::<TiltVideoExportModel>();
        model.set_current_frame(i32::try_from(done).unwrap_or(i32::MAX));
        let fraction = params::export_progress_fraction(done, total);
        model.set_progress(fraction);
        model.set_last_frame_seconds(last_frame_secs);
        model.set_eta_text(eta_text.into());
        // Same fraction as the dialog bar above, for the status strip's `ActivityChip`.
        ui.global::<ActivityModel>()
            .invoke_progress_external(activity_id, fraction);
    });
}

/// Reports one sample-batch tick from `ExportProgress` inside a frame.
///
/// The fraction is blended with the `frame_index` frames already done, so the bar advances
/// through a frame instead of jumping at frame boundaries.
///
/// `status`, when the line changed, goes to the status message: the line is the stage, else the
/// last note ([`StatusLine`]).
fn report_frame_progress(
    ui_weak: &slint::Weak<MainWindow>,
    frame_index: usize,
    total_frames: usize,
    frame_fraction: f32,
    status: Option<String>,
    activity_id: i32,
) {
    let overall_fraction = (frame_index as f32 + frame_fraction) / (total_frames.max(1) as f32);
    let ui_weak = ui_weak.clone();
    let _ = ui_weak.upgrade_in_event_loop(move |ui| {
        let model = ui.global::<TiltVideoExportModel>();
        model.set_progress(overall_fraction);
        if let Some(status) = status {
            model.set_status_message(status.into());
        }
        ui.global::<ActivityModel>()
            .invoke_progress_external(activity_id, overall_fraction);
    });
}

/// What the window shows when a run has ended.
struct EndReport {
    /// The status line and the toast.
    text: String,
    /// The kind of the toast.
    toast: MessageKind,
    /// The section shows the text as an error.
    failed: bool,
    /// The bar is full.
    finished: bool,
    /// The toast is shown only while the dialog is closed.
    only_when_closed: bool,
}

/// The report of `end` for a video in `folder`.
///
/// `lost_light` says that a frame lost light to a failed field solve.
fn end_report(end: &RunEnd, folder: &Path, lost_light: bool) -> EndReport {
    let text = end_text(end, folder);
    match end {
        RunEnd::Finished { outcome, .. } => {
            EndReport {
                text: done_message(text, lost_light),
                toast: if matches!(outcome, EncodeOutcome::Mp4 { .. }) {
                    MessageKind::Success
                } else {
                    MessageKind::Info
                },
                failed: false,
                finished: true,
                only_when_closed: false,
            }
        }
        // In the dialog the status line says it; run in the background, nothing on screen would.
        RunEnd::Cancelled { .. } => EndReport {
            text,
            toast: MessageKind::Info,
            failed: false,
            finished: false,
            only_when_closed: true,
        },
        RunEnd::Failed { .. } => EndReport {
            text,
            toast: MessageKind::Error,
            failed: true,
            finished: false,
            only_when_closed: false,
        },
    }
}

/// Puts `report` into the video section and ends the activity `activity_id`.
fn show_end(ui: &MainWindow, report: &EndReport, activity_id: i32) {
    let model = ui.global::<TiltVideoExportModel>();
    model.set_is_exporting(false);
    model.set_encoding(false);
    model.set_has_error(report.failed);
    if report.finished {
        model.set_progress(1.0);
    }
    // A toast too: the dialog may be closed (run in the background).
    if !report.only_when_closed || !ui.global::<TiltModel>().get_dialog_open() {
        crate::gui::show_toast(ui, &report.text, report.toast);
    }
    model.set_status_message(report.text.as_str().into());
    model.set_eta_text(String::new().into());
    ui.global::<ActivityModel>()
        .invoke_finish_external(activity_id);
}

/// Hands the end of a run to the window thread.
fn report_end(
    ui_weak: &slint::Weak<MainWindow>,
    folder: &Path,
    end: &RunEnd,
    lost_light: bool,
    activity_id: i32,
) {
    let report = end_report(end, folder, lost_light);
    let _ = ui_weak.upgrade_in_event_loop(move |ui| show_end(&ui, &report, activity_id));
}

#[cfg(test)]
mod tests;
