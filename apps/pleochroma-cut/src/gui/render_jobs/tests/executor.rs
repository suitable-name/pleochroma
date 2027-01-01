//! The job executor: resumed videos, the frame-folder guards, the HDR checks, the still picture
//! and the compute choices of a job.

use super::*;
use crate::gui::{
    render_jobs::{
        edit::video_curves::measure_job_curves,
        execute::{execute_job, execute_job_catching, remote_selection_for},
        headless::{HeadlessOptions, run_job},
    },
    tilt::video_export::frames,
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobKind, JobOutcome, JobProgress, JobSink, JobStage, LocalEngines,
    TransferChoice,
    job::{MetricCurvesData, OverlayMetric, OverlaySelection},
    paths::{FRAME_MARKER_FILE, marker_text},
};

/// Records what the executor reports, and can raise `cancel` after a given frame.
struct Recorder<'a> {
    finished: Vec<u32>,
    progress_ticks: usize,
    cancel_after: Option<(u32, &'a AtomicBool)>,
}

impl<'a> Recorder<'a> {
    const fn new() -> Self {
        Self {
            finished: Vec::new(),
            progress_ticks: 0,
            cancel_after: None,
        }
    }

    const fn cancelling_after(frames: u32, cancel: &'a AtomicBool) -> Self {
        Self {
            finished: Vec::new(),
            progress_ticks: 0,
            cancel_after: Some((frames, cancel)),
        }
    }
}

impl JobSink for Recorder<'_> {
    fn progress(&mut self, _progress: &JobProgress) {
        self.progress_ticks += 1;
    }

    fn frame_finished(&mut self, frames_done: u32, _frames_total: u32) {
        self.finished.push(frames_done);
        if let Some((after, cancel)) = self.cancel_after
            && frames_done == after
        {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// A video stopped after one frame keeps it, and the next run renders only the missing
/// frames, leaving the first frame's file untouched.
#[test]
fn a_resumed_video_skips_the_frames_already_on_disk() {
    let dir = test_dir("t2");
    let job = video_job(&dir, true);
    let ctx = context(&dir);

    let cancel = AtomicBool::new(false);
    let mut first = Recorder::cancelling_after(1, &cancel);
    let outcome = execute_job(&job, &ctx, &cancel, &mut first);
    assert_eq!(
        outcome,
        JobOutcome::Stopped {
            frames_done: Some(1)
        }
    );
    assert_eq!(frames::existing_frames(&dir, 3), vec![true, false, false]);
    assert!(
        dir.join(FRAME_MARKER_FILE).is_file(),
        "the marker names the job"
    );
    let frame_one = frames::frame_path(&dir, 0, 3);
    let bytes = std::fs::read(&frame_one).unwrap();
    let modified = std::fs::metadata(&frame_one).unwrap().modified().unwrap();

    let mut second = Recorder::new();
    let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut second);
    let JobOutcome::Done { result, .. } = outcome else {
        panic!("the resumed video must finish, got {outcome:?}");
    };
    assert_eq!(
        second.finished,
        vec![2, 3],
        "only the missing frames render"
    );
    assert!(second.progress_ticks > 0);
    assert!(
        result.exists(),
        "the video, the GIF or the frame folder is reported"
    );
    assert_eq!(std::fs::read(&frame_one).unwrap(), bytes);
    assert_eq!(
        std::fs::metadata(&frame_one).unwrap().modified().unwrap(),
        modified,
        "the first frame must not be written again"
    );
    // The queue never gives its folder back: a continued job lives on these files.
    assert!(dir.join(FRAME_MARKER_FILE).is_file());
    let receipts = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .ends_with(".record.json")
        })
        .count();
    assert_eq!(receipts, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The encoding is a stage of the job: it follows the last frame, with a share of its own and a
/// full bar.
#[test]
fn a_queued_video_shows_its_encoding() {
    /// One message of the run, in the order it came.
    enum Seen {
        Progress(JobProgress),
        Frame(u32, u32),
    }
    struct Keeps(Vec<Seen>);
    impl JobSink for Keeps {
        fn progress(&mut self, progress: &JobProgress) {
            self.0.push(Seen::Progress(progress.clone()));
        }
        fn frame_finished(&mut self, frames_done: u32, frames_total: u32) {
            self.0.push(Seen::Frame(frames_done, frames_total));
        }
    }

    let dir = test_dir("encoding_stage");
    let mut sink = Keeps(Vec::new());
    let outcome = execute_job(
        &video_job(&dir, true),
        &context(&dir),
        &AtomicBool::new(false),
        &mut sink,
    );
    assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");

    let last_frame = sink
        .0
        .iter()
        .position(|seen| matches!(seen, Seen::Frame(3, 3)))
        .expect("the last frame");
    let encoding = |seen: &Seen| match seen {
        Seen::Progress(progress) => match progress.stage {
            Some(JobStage::Encoding { fraction }) => Some((fraction, progress.clone())),
            _ => None,
        },
        Seen::Frame(..) => None,
    };
    assert!(sink.0[..last_frame].iter().all(|seen| encoding(seen).is_none()));
    let after: Vec<(f32, JobProgress)> = sink.0[last_frame..].iter().filter_map(encoding).collect();
    assert_eq!(after.first().map(|(fraction, _)| *fraction), Some(0.0));
    assert_eq!(after.last().map(|(fraction, _)| *fraction), Some(1.0));
    for (_, progress) in &after {
        assert_eq!(progress.frames_done, 3, "{progress:?}");
        assert_eq!(progress.fraction.to_bits(), 1.0_f32.to_bits());
        assert_eq!(progress.eta_secs, None);
        assert_eq!(progress.note, None);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// [`video_job`] at 128 x 128 with the brilliance overlay, holding made-up curves of figure
/// model `model`.
fn overlay_video(dir: &Path, model: u32) -> RenderJobFile {
    let mut job = video_job(dir, true);
    (job.scene.width, job.scene.height) = (128, 128);
    let JobKind::TiltVideo(video) = &mut job.kind else {
        panic!("a video");
    };
    video.overlay = OverlaySelection::default().with(OverlayMetric::Brilliance, true);
    let flat = vec![0.5_f32; 181];
    video.set_curves(
        vec![MetricCurvesData {
            brilliance: flat.clone(),
            windowing: flat.clone(),
            extinction: flat,
        }],
        model,
    );
    job
}

/// The three frames of a whole run of `job`, as their bytes.
fn frames_of(job: &RenderJobFile, dir: &Path) -> Vec<Vec<u8>> {
    let mut recorder = Recorder::new();
    let outcome = execute_job(job, &context(dir), &AtomicBool::new(false), &mut recorder);
    assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(recorder.finished, vec![1, 2, 3], "every frame renders");
    let newest = dir.join("frames-generation-1");
    let folder = if newest.is_dir() {
        newest
    } else {
        dir.to_path_buf()
    };
    (0..3)
        .map(|index| std::fs::read(frames::frame_path(&folder, index, 3)).unwrap())
        .collect()
}

/// A queued video whose overlay curves are of an older figure model is measured before
/// it starts: its frames are those of a job that holds the measured curves, not those of
/// the stored ones. Fails when `validate` refuses it, or the stored curves are drawn.
#[test]
fn a_queued_video_with_stale_curves_is_measured_before_it_starts() {
    let stale_dir = test_dir("stale_curves");
    let stale = overlay_video(&stale_dir, 1);
    let original = stale.clone();
    let drawn = frames_of(&stale, &stale_dir);
    assert_eq!(stale, original, "the job is not rewritten");

    let fresh_dir = test_dir("measured_curves");
    let mut fresh = overlay_video(&fresh_dir, 2);
    let measured = measure_job_curves(&fresh, &[0]).expect("the curves measure");
    let JobKind::TiltVideo(video) = &mut fresh.kind else {
        panic!("a video");
    };
    video.set_curves(measured, 2);
    assert_eq!(frames_of(&fresh, &fresh_dir), drawn);

    // The headless runner of the command line passes through the same step.
    let headless_dir = test_dir("headless_stale_curves");
    let outcome = run_job(
        &overlay_video(&headless_dir, 1),
        &headless_dir,
        &HeadlessOptions {
            local: LocalEngines::Cpu,
            ..HeadlessOptions::default()
        },
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
    let headless: Vec<Vec<u8>> = (0..3)
        .map(|index| std::fs::read(frames::frame_path(&headless_dir, index, 3)).unwrap())
        .collect();
    assert_eq!(headless, drawn);
    let _ = std::fs::remove_dir_all(headless_dir);

    let flat_dir = test_dir("flat_curves");
    let flat = frames_of(&overlay_video(&flat_dir, 2), &flat_dir);
    assert_ne!(flat, drawn, "control: the curves are visible in the frames");
    for dir in [stale_dir, fresh_dir, flat_dir] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// D8, `no_mixed_frame_generations`: frames of another recipe are not reused, with and without
/// an overlay; the run equals a fresh one, and the next run reuses its frames. Fails when a
/// frame recorded under another revision joins the video.
#[test]
fn no_mixed_frame_generations() {
    for overlay in [false, true] {
        let dir = test_dir("mixed_generations");
        let fresh_dir = test_dir("mixed_generations_fresh");
        let job_of = |dir: &Path| {
            if overlay {
                overlay_video(dir, 1)
            } else {
                video_job(dir, true)
            }
        };
        let job = job_of(&dir);
        let cancel = AtomicBool::new(false);
        let mut first = Recorder::cancelling_after(1, &cancel);
        let outcome = execute_job(&job, &context(&dir), &cancel, &mut first);
        assert_eq!(
            outcome,
            JobOutcome::Stopped {
                frames_done: Some(1)
            }
        );
        // The same frame, recorded under the revision of an older recipe.
        let key = dir.join(".video-revision.json");
        let current: String = serde_json::from_slice(&std::fs::read(&key).unwrap()).unwrap();
        let (estimator, hash) = current.split_once(':').expect("estimator and hash");
        let older = format!("{estimator}:{}", "0".repeat(hash.len()));
        let frame = frames::frame_path(&dir, 0, 3);
        let name = frame.file_name().unwrap().to_str().unwrap();
        for file in [key, dir.join(format!(".{name}.record.json"))] {
            let text = std::fs::read_to_string(&file).unwrap();
            std::fs::write(&file, text.replace(&current, &older)).unwrap();
        }
        assert!(frame.is_file());

        let redrawn = frames_of(&job, &dir);
        assert_eq!(redrawn, frames_of(&job_of(&fresh_dir), &fresh_dir));
        assert!(!frame.exists(), "the frame of the older recipe is removed");
        let mut next = Recorder::new();
        let outcome = execute_job(&job, &context(&dir), &AtomicBool::new(false), &mut next);
        assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
        assert_eq!(next.finished, [] as [u32; 0], "current frames are reused");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&fresh_dir);
    }
}

mod restart;

/// A job of an unknown figure model and a stop during the measurement write nothing.
#[test]
fn a_refused_or_stopped_stale_video_writes_no_output() {
    let dir = test_dir("stale_refused");
    let outcome = execute_job(
        &overlay_video(&dir, 3),
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Input, message, frames_done: None }
            if message.contains("figure model 3")),
        "{outcome:?}"
    );
    let outcome = execute_job(
        &overlay_video(&dir, 1),
        &context(&dir),
        &AtomicBool::new(true),
        &mut Recorder::new(),
    );
    assert_eq!(outcome, JobOutcome::Stopped { frames_done: None });
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The frame folder guards and the restart.
#[test]
fn the_frame_folder_guards_protect_other_exports() {
    // Another job's marker.
    let dir = test_dir("t3_marker");
    let job = video_job(&dir, true);
    std::fs::write(
        dir.join(FRAME_MARKER_FILE),
        marker_text("ffffffffffffffffffffffffffffffff"),
    )
    .unwrap();
    let outcome = execute_job(
        &job,
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Input, message, frames_done: None }
            if message.contains("belongs to another render job")),
        "{outcome:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.join(FRAME_MARKER_FILE)).unwrap(),
        marker_text("ffffffffffffffffffffffffffffffff")
    );
    let _ = std::fs::remove_dir_all(&dir);

    // Frames from another export, no marker.
    let dir = test_dir("t3_foreign");
    let job = video_job(&dir, true);
    let foreign = frames::frame_path(&dir, 0, 3);
    std::fs::write(&foreign, b"not a picture").unwrap();
    let outcome = execute_job(
        &job,
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Input, message, frames_done: None }
            if message.contains("already holds frames from another export")),
        "{outcome:?}"
    );
    assert_eq!(std::fs::read(&foreign).unwrap(), b"not a picture");

    // Explicit restart is not permission to replace a foreign file.
    let restart = ExecContext {
        restart_frames: true,
        ..context(&dir)
    };
    let outcome = execute_job(
        &job,
        &restart,
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(
            outcome,
            JobOutcome::Failed {
                kind: FailureKind::Input,
                frames_done: None,
                ..
            }
        ),
        "{outcome:?}"
    );
    assert_eq!(std::fs::read(&foreign).unwrap(), b"not a picture");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A missing HDR map and a changed one fail the job with a plain sentence.
#[test]
fn a_missing_or_changed_hdr_map_fails_the_job() {
    let dir = test_dir("t4");

    let missing = dir.join("missing.hdr");
    let job = hdr_job(&missing, &[7; 32]);
    let (kind, message) = convert::load_hdr(&job, &dir).unwrap_err();
    assert_eq!(kind, FailureKind::Input);
    assert_eq!(
        message,
        format!("The HDR map {} is missing.", missing.display())
    );
    let outcome = execute_job(
        &job,
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Input, message, frames_done: Some(0) }
            if message.ends_with("is missing.")),
        "{outcome:?}"
    );

    let path = write_test_hdr(&dir);
    let bytes = std::fs::read(&path).unwrap();
    let hash = pleochroma_net::messages::content_hash(&bytes);
    let job = hdr_job(&path, &hash);
    let loaded = convert::load_hdr(&job, &dir).expect("the unchanged map loads");
    assert!(loaded.is_some());

    let mut changed = bytes;
    changed.push(0);
    std::fs::write(&path, changed).unwrap();
    let (kind, message) = convert::load_hdr(&job, &dir).unwrap_err();
    assert_eq!(kind, FailureKind::Input);
    assert!(
        message.contains("changed since the job was added"),
        "{message}"
    );

    let mut no_hdr = job;
    no_hdr.hdr = None;
    no_hdr.scene.environment = SceneEnvironment::Studio;
    assert!(convert::load_hdr(&no_hdr, &dir).unwrap().is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_still_job_renders_and_never_overwrites_an_existing_picture() {
    let dir = test_dir("still");
    let remote = RemoteSelection::local_only();
    let output = dir.join("gem.png");
    let job = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &remote,
            &output,
        ),
        0,
    )
    .unwrap();
    let ctx = context(&dir);

    let mut recorder = Recorder::new();
    let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut recorder);
    assert_eq!(
        outcome,
        JobOutcome::Done {
            result: output.clone(),
            note: None
        }
    );
    assert!(recorder.progress_ticks > 0);

    let outcome = execute_job(&job, &ctx, &AtomicBool::new(false), &mut Recorder::new());
    let JobOutcome::Done { result, .. } = outcome else {
        panic!("the second run must finish");
    };
    assert_eq!(result, dir.join("gem (2).png"));
    assert!(output.is_file() && result.is_file());

    let stopped = execute_job(&job, &ctx, &AtomicBool::new(true), &mut Recorder::new());
    assert_eq!(
        stopped,
        JobOutcome::Stopped {
            frames_done: Some(0)
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A still whose output cannot be made is an output failure, and a cancelled one stops.
#[test]
fn a_still_that_cannot_be_written_is_an_output_failure() {
    let dir = test_dir("still_blocked");
    std::fs::write(dir.join("taken"), b"x").unwrap();
    let job_for = |output: &Path| {
        convert::build_still_job(
            &still_inputs(
                &capture(RenderContext::default()),
                tiny_params(),
                &RemoteSelection::local_only(),
                output,
            ),
            0,
        )
        .unwrap()
    };
    let outcome = execute_job(
        &job_for(&dir.join("taken/gem.png")),
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Output, message, frames_done: Some(0) }
            if message.starts_with("Could not create output directory: ")),
        "{outcome:?}"
    );
    let stopped = execute_job(
        &job_for(&dir.join("gem.png")),
        &context(&dir),
        &AtomicBool::new(true),
        &mut Recorder::new(),
    );
    assert_eq!(
        stopped,
        JobOutcome::Stopped {
            frames_done: Some(0)
        }
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A sink that panics the first time it hears of the run.
struct Panics;

impl JobSink for Panics {
    fn progress(&mut self, _: &JobProgress) {
        panic!("sink gave up");
    }

    fn frame_finished(&mut self, _: u32, _: u32) {}
}

/// A run says `None` where it ended before it looked at its frames, and a count where it
/// knows one.
#[test]
fn a_run_says_none_where_it_did_not_look() {
    let dir = test_dir("unknown_count");
    let mut invalid = video_job(&dir.join("invalid"), true);
    let JobKind::TiltVideo(video) = &mut invalid.kind else {
        panic!("a video");
    };
    video.fps = 0;
    let outcome = execute_job(
        &invalid,
        &context(&dir),
        &AtomicBool::new(false),
        &mut Recorder::new(),
    );
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Input, frames_done: None, .. }),
        "{outcome:?}"
    );

    let video = video_job(&dir.join("frames"), true);
    let stopped = execute_job(
        &video,
        &context(&dir),
        &AtomicBool::new(true),
        &mut Recorder::new(),
    );
    assert_eq!(
        stopped,
        JobOutcome::Stopped {
            frames_done: Some(0)
        }
    );

    let outcome =
        execute_job_catching(&video, &context(&dir), &AtomicBool::new(false), &mut Panics);
    assert!(
        matches!(&outcome, JobOutcome::Failed { frames_done: Some(0), message, .. }
            if message.starts_with("The render stopped unexpectedly: ")),
        "{outcome:?}"
    );

    let still = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &RemoteSelection::local_only(),
            &dir.join("gem.png"),
        ),
        0,
    )
    .unwrap();
    let outcome =
        execute_job_catching(&still, &context(&dir), &AtomicBool::new(false), &mut Panics);
    assert!(
        matches!(&outcome, JobOutcome::Failed { kind: FailureKind::Render, frames_done: None, message }
            if message.starts_with("The render stopped unexpectedly: ")),
        "{outcome:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_queued_still_returns_the_suffix_selected_after_a_late_legend_arrives() {
    struct LateLegend(PathBuf);

    impl JobSink for LateLegend {
        fn progress(&mut self, _: &JobProgress) {
            if !self.0.exists() {
                std::fs::write(&self.0, b"late optical sidecar").unwrap();
            }
        }

        fn frame_finished(&mut self, _: u32, _: u32) {}
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let wanted = path.join("gem.png");
    let legend = wanted.with_extension("optical.txt");
    let job = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &RemoteSelection::local_only(),
            &wanted,
        ),
        0,
    )
    .unwrap();
    let outcome = execute_job(
        &job,
        &context(path),
        &AtomicBool::new(false),
        &mut LateLegend(legend.clone()),
    );
    let resolved = path.join("gem (2).png");
    assert_eq!(
        outcome,
        JobOutcome::Done {
            result: resolved.clone(),
            note: None
        }
    );
    assert!(image::open(resolved).is_ok());
    assert!(!wanted.exists());
    assert_eq!(std::fs::read(legend).unwrap(), b"late optical sidecar");
}

/// A video queued with "Remote only" freezes that choice, keeps it through the job file's
/// text, and runs as `RemoteOnly` with the worker read at run time (never stored in the job).
#[test]
fn a_queued_video_keeps_its_compute_choice_through_the_job_file() {
    use crate::bridge::export_thread::ComputeTarget;
    let dir = test_dir("video_compute");
    let remote = RemoteSelection {
        compute_target: ComputeTarget::RemoteOnly,
        worker: None,
        transfer: crate::settings::ExportTransfer::FullData,
        contribute_local: false,
    };
    let job = video_job_with(&dir, false, remote);
    assert_eq!(job.compute.target, ComputeChoice::Remote);
    let back =
        codec::from_text(&codec::to_text(&job).expect("the job encodes")).expect("the job decodes");
    assert_eq!(back.compute.target, ComputeChoice::Remote);

    let worker = crate::settings::WorkerSettings {
        address: "render-box.local:7878".to_string(),
        ..crate::settings::WorkerSettings::default()
    };
    let ctx = ExecContext {
        worker: Some(worker.clone()),
        ..context(&dir)
    };
    let selection = remote_selection_for(&back, &ctx);
    assert_eq!(selection.compute_target, ComputeTarget::RemoteOnly);
    assert_eq!(selection.worker, Some(worker));

    // The default for a local video stays local.
    assert_eq!(video_job(&dir, false).compute.target, ComputeChoice::Local);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn overrides_replace_the_jobs_compute_choices_and_the_worker_comes_from_the_context() {
    let dir = test_dir("override");
    let remote = RemoteSelection::local_only();
    let output = dir.join("gem.png");
    let job = convert::build_still_job(
        &still_inputs(
            &capture(RenderContext::default()),
            tiny_params(),
            &remote,
            &output,
        ),
        0,
    )
    .unwrap();
    assert_eq!(job.compute.target, ComputeChoice::Local);

    let plain = remote_selection_for(&job, &context(&dir));
    assert_eq!(plain, remote);

    let worker = crate::settings::WorkerSettings {
        address: "render-box.local:7878".to_string(),
        ..crate::settings::WorkerSettings::default()
    };
    let ctx = ExecContext {
        worker: Some(worker.clone()),
        compute_override: Some(ComputeChoice::Remote),
        transfer_override: Some(TransferChoice::FinalPicture),
        contribute_local_override: Some(true),
        ..context(&dir)
    };
    let overridden = remote_selection_for(&job, &ctx);
    assert_eq!(
        overridden.compute_target,
        crate::bridge::export_thread::ComputeTarget::RemoteOnly
    );
    assert_eq!(
        overridden.transfer,
        crate::settings::ExportTransfer::FinalPicture
    );
    assert!(overridden.contribute_local);
    assert_eq!(overridden.worker, Some(worker));
    let _ = std::fs::remove_dir_all(&dir);
}
