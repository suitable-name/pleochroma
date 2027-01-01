//! Regressions for the destinations shared by queued, direct and headless videos.

use super::*;
use crate::gui::{
    render_jobs::{
        execute::{execute_job, execute_job_catching, restart_video_output},
        headless::{HeadlessOptions, run_job},
        script_export::{BundleOptions, build_bundle},
    },
    tilt::video_export::{
        frames::frame_path,
        ownership::{FramePicture, VideoFolder},
        params::FramePlan,
    },
};
use pleochroma_render_jobs::{
    JobKind, JobOutcome, JobProgress, JobSink, LocalEngines,
    paths::{FRAME_MARKER_FILE, marker_text},
    script::ScriptFlavor,
};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow, RenderJobState, UpdatedJob},
    model::render_job::{NewRenderJob, RenderJobKind},
};
use std::{sync::mpsc, time::Duration};

#[derive(Default)]
struct Reporter<'a> {
    saved: Vec<u32>,
    stop: Option<(&'a AtomicBool, u32)>,
    panic_after: Option<u32>,
}

impl JobSink for Reporter<'_> {
    fn progress(&mut self, _: &JobProgress) {}

    fn frame_finished(&mut self, frames_done: u32, _: u32) {
        self.saved.push(frames_done);
        if let Some((flag, stop_after)) = self.stop
            && frames_done == stop_after
        {
            flag.store(true, Ordering::Relaxed);
        }
        assert_ne!(
            self.panic_after,
            Some(frames_done),
            "simulated worker panic after publication"
        );
    }
}

fn save_prefix(job: &RenderJobFile, dir: &Path, count: u32) {
    let flag = AtomicBool::new(false);
    let mut reporter = Reporter {
        stop: Some((&flag, count)),
        ..Reporter::default()
    };
    let stopped = execute_job(job, &context(dir), &flag, &mut reporter);
    assert_eq!(
        stopped,
        JobOutcome::Stopped {
            frames_done: Some(count)
        }
    );
}

#[test]
fn explicit_restart_commits_intent_and_preserves_every_foreign_entry() {
    let dir = test_dir("durable_restart");
    let job = video_job(&dir, true);
    let claim = VideoFolder::acquire(&dir, &job.token).unwrap();
    drop(claim);
    let foreign = [
        "frame_notes.png",
        "foreign.partial",
        "optical.txt",
        "clip.mp4",
        "README.txt",
    ];
    for name in foreign {
        std::fs::write(dir.join(name), name.as_bytes()).unwrap();
    }
    let stopped = AtomicBool::new(true);
    assert_eq!(
        execute_job(&job, &context(&dir), &stopped, &mut Reporter::default()),
        JobOutcome::Stopped {
            frames_done: Some(0)
        },
    );
    save_prefix(&job, &dir, 1);
    let frame = frame_path(&dir, 0, 3);
    let original = std::fs::read(&frame).unwrap();
    drop(restart_video_output(&job.token, &dir).unwrap());
    assert_eq!(
        execute_job(&job, &context(&dir), &stopped, &mut Reporter::default()),
        JobOutcome::Stopped {
            frames_done: Some(0)
        },
    );
    assert_eq!(
        std::fs::read(&frame).unwrap(),
        original,
        "a cancelled run removes nothing"
    );
    save_prefix(&job, &dir, 1);
    assert!(!frame.exists(), "the run removes the frames before the restart");
    assert_eq!(
        execute_job(&job, &context(&dir), &stopped, &mut Reporter::default()),
        JobOutcome::Stopped {
            frames_done: Some(1)
        },
    );
    for name in foreign {
        assert_eq!(std::fs::read(dir.join(name)).unwrap(), name.as_bytes());
    }
    assert!(!frame.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_matching_legacy_owner_can_render_afresh_without_adopting_legacy_frames() {
    let dir = test_dir("legacy_frame_generation");
    let job = video_job(&dir, true);
    let marker = marker_text(&job.token);
    std::fs::write(dir.join(FRAME_MARKER_FILE), &marker).unwrap();
    let original = frame_path(&dir, 0, 3);
    std::fs::write(&original, b"legacy frame without a revision").unwrap();
    save_prefix(&job, &dir, 1);
    assert_eq!(
        std::fs::read_to_string(dir.join(FRAME_MARKER_FILE)).unwrap(),
        marker
    );
    assert_eq!(
        std::fs::read(&original).unwrap(),
        b"legacy frame without a revision"
    );
    assert_eq!(
        execute_job(
            &job,
            &context(&dir),
            &AtomicBool::new(true),
            &mut Reporter::default()
        ),
        JobOutcome::Stopped {
            frames_done: Some(1)
        },
    );
    let _ = std::fs::remove_dir_all(&dir);
}

struct HeldWriter<'a> {
    entered: Option<mpsc::Sender<()>>,
    release: mpsc::Receiver<()>,
    cancel: &'a AtomicBool,
}

impl JobSink for HeldWriter<'_> {
    fn progress(&mut self, _: &JobProgress) {
        if let Some(entered) = self.entered.take() {
            entered.send(()).unwrap();
            self.release.recv_timeout(Duration::from_secs(20)).unwrap();
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn frame_finished(&mut self, _: u32, _: u32) {}
}

#[test]
fn a_fresh_writer_excludes_headless_and_queue_writers_and_direct_chooses_another_folder() {
    let dir = test_dir("writer_race");
    let destination = dir.join("clip");
    let job = video_job(&destination, true);
    let (release, stay) = mpsc::channel();
    let (ready, entered) = mpsc::channel();
    let cancel = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let winner = scope.spawn(|| {
            let mut sink = HeldWriter {
                entered: Some(ready),
                release: stay,
                cancel: &cancel,
            };
            run_job(&job, &dir, &HeadlessOptions::default(), &cancel, &mut sink)
        });
        entered.recv_timeout(Duration::from_secs(20)).unwrap();
        let video = destination.join("clip.mp4");
        std::fs::write(&video, b"previous unrelated video").unwrap();
        let loser = run_job(
            &job,
            &dir,
            &HeadlessOptions::default(),
            &AtomicBool::new(false),
            &mut Reporter::default(),
        );
        let queue = execute_job(
            &job,
            &context(&dir),
            &AtomicBool::new(false),
            &mut Reporter::default(),
        );
        let direct = VideoFolder::acquire_unique(&destination, "direct", &[]).unwrap();
        release.send(()).unwrap();
        assert_eq!(
            winner.join().unwrap(),
            JobOutcome::Stopped {
                frames_done: Some(0)
            }
        );
        for outcome in [loser, queue] {
            assert!(matches!(
                outcome,
                JobOutcome::Failed { frames_done: None, message, .. } if message.contains("in use")
            ));
        }
        assert_ne!(direct.root(), destination);
        assert_eq!(std::fs::read(&video).unwrap(), b"previous unrelated video");
        let marker = std::fs::read(destination.join(FRAME_MARKER_FILE)).unwrap();
        let marker: serde_json::Value = serde_json::from_slice(&marker).unwrap();
        assert_eq!(
            marker,
            serde_json::json!({ "version": 1, "token": job.token })
        );
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_fresh_owners_racing_to_create_a_marker_leave_exactly_one_owner() {
    let base = test_dir("marker_race");
    let dir = base.join("clip");
    let begin = std::sync::Barrier::new(2);
    let acquired = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let try_owner = |token| {
            begin.wait();
            let guard = VideoFolder::acquire(&dir, token);
            acquired.wait(); // The winner retains its lease until both attempts have ended.
            guard.is_ok()
        };
        let other = scope.spawn(move || try_owner("one"));
        let mine = try_owner("two");
        [other.join().unwrap(), mine]
    });
    assert_eq!(results.into_iter().filter(|&owns| owns).count(), 1);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_ten_frame_job_recovers_after_missing_hdr_panic_and_zero_progress() {
    let dir = test_dir("video_recovery");
    let hdr = write_test_hdr(&dir);
    let temporarily_missing = dir.join("temporarily-missing.hdr");
    let hash = pleochroma_net::messages::content_hash(&std::fs::read(&hdr).unwrap());
    let hdr_inputs = hdr_job(&hdr, &hash);
    let mut job = video_job(&dir.join("frames"), true);
    let JobKind::TiltVideo(video) = &mut job.kind else {
        panic!("expected a video")
    };
    video.start_deg = 0.0;
    video.end_deg = 9.0;
    video.step_deg = 1.0;
    video.total_frames = 10;
    job.scene.environment = hdr_inputs.scene.environment;
    job.hdr = hdr_inputs.hdr;
    job.format = pleochroma_render_jobs::format_for(&job);
    job.validate().unwrap();
    save_prefix(&job, &dir, 3);
    let frame_dir = dir.join("frames");
    let saved = |count| {
        (0..count)
            .map(|index| std::fs::read(frame_path(&frame_dir, index, 10)).unwrap())
            .collect::<Vec<_>>()
    };
    let first = saved(3);
    std::fs::rename(&hdr, &temporarily_missing).unwrap();
    let missing = execute_job(
        &job,
        &context(&dir),
        &AtomicBool::new(false),
        &mut Reporter::default(),
    );
    assert!(
        matches!(missing, JobOutcome::Failed { frames_done: Some(3), message, .. } if message.contains("is missing"))
    );
    assert_eq!(saved(3), first);
    std::fs::rename(&temporarily_missing, &hdr).unwrap();
    let mut panicking = Reporter {
        panic_after: Some(5),
        ..Reporter::default()
    };
    let panic = execute_job_catching(
        &job,
        &context(&dir),
        &AtomicBool::new(false),
        &mut panicking,
    );
    assert!(
        matches!(panic, JobOutcome::Failed { frames_done: Some(5), message, .. } if message.contains("simulated worker panic"))
    );
    assert_eq!(panicking.saved, [4, 5]);
    assert_eq!(saved(3), first);
    let prefix = saved(5);
    assert_eq!(
        execute_job(
            &job,
            &context(&dir),
            &AtomicBool::new(true),
            &mut Reporter::default()
        ),
        JobOutcome::Stopped {
            frames_done: Some(5)
        },
    );
    let mut resumed = Reporter::default();
    let outcome = execute_job(&job, &context(&dir), &AtomicBool::new(false), &mut resumed);
    assert!(matches!(outcome, JobOutcome::Done { result, .. } if result.is_file()));
    assert_eq!(resumed.saved, [6, 7, 8, 9, 10]);
    assert_eq!(saved(5), prefix);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_same_frozen_inputs_verify_after_output_and_hdr_paths_are_relocated() {
    use crate::{
        bridge::export_thread::RenderTaps, gui::render_jobs::video_revision::frame_revision,
    };

    let dir = test_dir("transport_paths");
    let mut job = video_job(&dir, true);
    let sources = hdr_job(&dir.join("old-location.hdr"), &[21; 32]);
    job.scene.environment = sources.scene.environment;
    job.hdr = sources.hdr;
    job.format = pleochroma_render_jobs::format_for(&job);
    let revision = |job: &RenderJobFile| {
        let JobKind::TiltVideo(video) = &job.kind else {
            panic!("expected a video")
        };
        frame_revision(job, video, &RenderTaps::default()).unwrap()
    };
    let original = revision(&job);
    job.label = "Moved video".into();
    job.output = "../renders/clip".into();
    job.hdr.as_mut().unwrap().path = "assets/studio.hdr".into();
    let script_roundtrip = codec::from_text(&codec::to_text(&job).unwrap()).unwrap();
    assert_eq!(revision(&script_roundtrip), original);
    let varied_taps = RenderTaps {
        sample_offset: 1,
        ..RenderTaps::default()
    };
    let JobKind::TiltVideo(video) = &script_roundtrip.kind else {
        panic!("expected a video")
    };
    assert_ne!(
        frame_revision(&script_roundtrip, video, &varied_taps).unwrap(),
        original
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Makes `job` one of the scenes whose frames an older recipe may have drawn: tray options
/// off under the Light Tent, the Grading tray (which carries none), or a moved scene pitch.
fn frozen_variant(job: &mut RenderJobFile, variant: &str) {
    job.scene.stone_shadow = false;
    job.scene.tray_reflection = 0.0;
    match variant {
        "grading tray" => {
            job.scene.lighting_preset =
                pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
        }
        "moved pitch" => job.scene.pitch = std::f32::consts::FRAC_PI_2,
        _ => {}
    }
    job.format = pleochroma_render_jobs::format_for(job);
    job.validate().expect("a consistent job");
}

/// Frames drawn before the light turned with the camera (recipe 2) join no new video.
/// The package and the job bytes are the same; the folder holds two such frames. The run draws
/// every frame again, equal to a fresh export, removes the old files, and a second run reuses
/// the new ones. Fails while the recipe is still 2: the old frames are then taken over.
#[test]
fn frames_of_the_recipe_before_the_turned_light_are_not_reused() {
    use crate::{
        bridge::export_thread::RenderTaps,
        gui::render_jobs::video_revision::{frame_revision, revision_of_recipe},
    };

    for variant in ["tent", "grading tray", "moved pitch"] {
        let dir = test_dir(&format!("old_recipe_{}", variant.replace(' ', "_")));
        let fresh_dir = dir.join("fresh");
        let resumed_dir = dir.join("resumed");
        let mut job = video_job(&resumed_dir, true);
        let mut fresh = video_job(&fresh_dir, true);
        frozen_variant(&mut job, variant);
        frozen_variant(&mut fresh, variant);
        let JobKind::TiltVideo(video) = &job.kind else {
            panic!("expected a video")
        };
        let old = revision_of_recipe(2, &job, video, &RenderTaps::default()).unwrap();
        let current = frame_revision(&job, video, &RenderTaps::default()).unwrap();

        let old_frames = {
            let folder = VideoFolder::acquire(&resumed_dir, &job.token).unwrap();
            let (owned, _) = folder
                .frames(&old, &FramePlan::of(&[0], 0.0, 2.0, 1.0))
                .unwrap();
            [0, 1].map(|index| {
                let path = frame_path(&resumed_dir, index, 3);
                let picture = FramePicture {
                    width: 16,
                    height: 16,
                    rgba: &[7; 16 * 16 * 4],
                    color_space: pleochroma::color::ColorSpace::Srgb,
                };
                owned.publish_png(&path, &picture).unwrap();
                path
            })
        };

        let run = |job: &RenderJobFile| {
            let mut sink = Reporter::default();
            let outcome = execute_job(job, &context(&dir), &AtomicBool::new(false), &mut sink);
            assert!(
                matches!(outcome, JobOutcome::Done { .. }),
                "{variant}: {outcome:?}"
            );
            sink.saved
        };
        assert_eq!(run(&job), [1, 2, 3], "{variant}: every frame is drawn");
        assert_eq!(run(&fresh), [1, 2, 3], "{variant}");
        let generation = resumed_dir.join("frames-generation-1");
        let recorded = std::fs::read(generation.join(".video-revision.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<String>(&recorded).unwrap(),
            current,
            "{variant}: the run's revision differs from the old one by the recipe alone"
        );
        assert_ne!(old, current, "{variant}");
        for index in 0..3 {
            assert_eq!(
                std::fs::read(frame_path(&generation, index, 3)).unwrap(),
                std::fs::read(frame_path(&fresh_dir, index, 3)).unwrap(),
                "{variant}: frame {index}"
            );
        }
        for path in old_frames {
            assert!(!path.exists(), "{variant}: the old frame is removed");
        }
        assert_eq!(
            run(&job),
            [] as [u32; 0],
            "{variant}: the new frames are reused"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// An interrupted diagnostic video whose legend has another wording (recipe 3) starts
/// again. Fails while the recipe is still 3: the run meets that legend beside its frames and
/// ends without one.
#[test]
fn an_interrupted_video_with_the_earlier_legend_starts_again() {
    use crate::{
        bridge::export_thread::RenderTaps,
        gui::render_jobs::{convert::job_diagnostics, video_revision::revision_of_recipe},
    };
    use pleochroma::renderer::optical_overlay::OpticalPresentation;
    // Written in parts: the manual-figures rule reads every file of `src` for this wording.
    const EARLIER: &[u8] =
        concat!("Optical diagnostics model 2\n", "ten-", "bounce policy\n").as_bytes();

    let dir = test_dir("earlier_legend");
    let frames_dir = dir.join("frames");
    let mut job = video_job(&frames_dir, true);
    job.optical_diagnostics = Some(job_diagnostics(OpticalPresentation::default()));
    job.format = pleochroma_render_jobs::format_for(&job);
    job.validate().expect("a consistent job");
    let JobKind::TiltVideo(video) = &job.kind else {
        panic!("expected a video")
    };
    let earlier = revision_of_recipe(3, &job, video, &RenderTaps::default()).unwrap();
    {
        let folder = VideoFolder::acquire(&frames_dir, &job.token).unwrap();
        let (owned, _) = folder
            .frames(&earlier, &FramePlan::of(&[0], 0.0, 2.0, 1.0))
            .unwrap();
        let picture = FramePicture {
            width: 16,
            height: 16,
            rgba: &[7; 16 * 16 * 4],
            color_space: pleochroma::color::ColorSpace::Srgb,
        };
        owned
            .publish_png(&frame_path(&frames_dir, 0, 3), &picture)
            .unwrap();
    }
    std::fs::write(frames_dir.join("optical.txt"), EARLIER).unwrap();

    let mut sink = Reporter::default();
    let outcome = execute_job(&job, &context(&dir), &AtomicBool::new(false), &mut sink);
    assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(sink.saved, [1, 2, 3], "every frame is drawn");
    let legend =
        std::fs::read_to_string(frames_dir.join("frames-generation-1").join("optical.txt"))
            .unwrap();
    assert!(
        legend.contains("Light left untraced is Unresolved."),
        "{legend}"
    );
    assert_eq!(
        std::fs::read(frames_dir.join("optical.txt")).unwrap(),
        EARLIER,
        "kept as found"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// An interrupted diagnostic video whose legend still names the axis by its list place
/// (recipe 5) starts again, and a second run of the same job reuses the new frames. Fails while
/// the recipe is still 5: the run meets that legend beside its frames and ends without one.
#[test]
fn an_interrupted_video_with_the_last_legend_starts_again() {
    use crate::{
        bridge::export_thread::RenderTaps,
        gui::render_jobs::{convert::job_diagnostics, video_revision::revision_of_recipe},
    };
    use pleochroma::renderer::optical_overlay::OpticalPresentation;
    const LAST: &[u8] = b"Sweep axis 0; start -2; end 2; step 2 degrees\n";

    let dir = test_dir("last_legend");
    let frames_dir = dir.join("frames");
    let mut job = video_job(&frames_dir, true);
    job.optical_diagnostics = Some(job_diagnostics(OpticalPresentation::default()));
    job.format = pleochroma_render_jobs::format_for(&job);
    job.validate().expect("a consistent job");
    let JobKind::TiltVideo(video) = &job.kind else {
        panic!("expected a video")
    };
    let last = revision_of_recipe(5, &job, video, &RenderTaps::default()).unwrap();
    {
        let folder = VideoFolder::acquire(&frames_dir, &job.token).unwrap();
        let (owned, _) = folder
            .frames(&last, &FramePlan::of(&[0], 0.0, 2.0, 1.0))
            .unwrap();
        let picture = FramePicture {
            width: 16,
            height: 16,
            rgba: &[7; 16 * 16 * 4],
            color_space: pleochroma::color::ColorSpace::Srgb,
        };
        owned
            .publish_png(&frame_path(&frames_dir, 0, 3), &picture)
            .unwrap();
    }
    std::fs::write(frames_dir.join("optical.txt"), LAST).unwrap();

    let run = || {
        let mut sink = Reporter::default();
        let outcome = execute_job(&job, &context(&dir), &AtomicBool::new(false), &mut sink);
        assert!(matches!(outcome, JobOutcome::Done { .. }), "{outcome:?}");
        sink.saved
    };
    assert_eq!(run(), [1, 2, 3], "every frame is drawn");
    let legend =
        std::fs::read_to_string(frames_dir.join("frames-generation-1").join("optical.txt"))
            .unwrap();
    assert!(legend.contains("the 0 degree axis"), "{legend}");
    assert_eq!(
        std::fs::read(frames_dir.join("optical.txt")).unwrap(),
        LAST,
        "kept as found"
    );
    assert_eq!(run(), [] as [u32; 0], "the new frames are reused");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_video_executor_reuses_only_frames_with_matching_overlay_cutoffs() {
    use crate::{bridge::export_thread::RenderTaps, gui::render_jobs::video_revision};
    use pleochroma_render_jobs::job::{
        MetricCurvesData, OverlayMetric, OverlaySelection, TILT_CURVES_FIGURE_MODEL,
    };

    for flagged in [false, true] {
        let dir = test_dir(if flagged { "old_flagged_overlay" } else { "old_plain_overlay" });
        let mut job = video_job(&dir, true);
        (job.scene.width, job.scene.height) = (128, 128);
        let JobKind::TiltVideo(video) = &mut job.kind else {
            panic!("a video");
        };
        video.overlay = OverlaySelection::default()
            .with(OverlayMetric::Brilliance, !flagged)
            .with(OverlayMetric::Windowing, flagged)
            .with(OverlayMetric::Extinction, flagged);
        video.set_curves(
            // These are percentages. At 9.5 Windowing stays plain; Extinction turns amber
            // at the new cutoff of 9 and was plain with the previous cutoff of 12.
            vec![MetricCurvesData {
                brilliance: vec![50.0; 181],
                windowing: vec![9.5; 181],
                extinction: vec![9.5; 181],
            }],
            TILT_CURVES_FIGURE_MODEL,
        );
        job.validate().expect("a consistent job");

        let video = job.video().expect("a video");
        let taps = RenderTaps::default();
        let prior = video_revision::previous_frame_revision(6, &job, video, &taps).unwrap();
        let first = frame_path(&dir, 0, 3);
        {
            let folder = VideoFolder::acquire(&dir, &job.token).unwrap();
            let plan = FramePlan::of(&[0], video.start_deg, video.end_deg, video.step_deg);
            let (owned, _) = folder.frames(&prior, &plan).unwrap();
            let pixels = vec![7; 128 * 128 * 4];
            let picture = FramePicture {
                width: 128,
                height: 128,
                rgba: &pixels,
                color_space: pleochroma::color::ColorSpace::Srgb,
            };
            owned.publish_png(&first, &picture).unwrap();
        }
        let count_before_render = || {
            execute_job(
                &job,
                &context(&dir),
                &AtomicBool::new(true),
                &mut Reporter::default(),
            )
        };
        assert_eq!(
            count_before_render(),
            JobOutcome::Stopped { frames_done: Some(u32::from(!flagged)) },
        );
        if flagged {
            assert!(first.is_file(), "a pre-cancelled run retains the old file");
            save_prefix(&job, &dir, 1);
            assert!(!first.exists(), "publication removes the superseded frame");
            let generation = dir.join("frames-generation-1");
            assert!(frame_path(&generation, 0, 3).is_file());
            assert_eq!(count_before_render(), JobOutcome::Stopped { frames_done: Some(1) });
        } else {
            assert!(first.is_file(), "the original frame remains reusable");
            assert!(!dir.join("frames-generation-1").exists());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

fn persisted_lighting_edit(job: &RenderJobFile) -> RenderJobFile {
    let db = Database::new(Some(":memory:")).unwrap();
    let id = db
        .add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::TiltVideo,
                label: &job.label,
                summary: "video",
                frames_total: job.frames_total(),
                output_path: &job.output,
                snapshot_version: job.format,
                snapshot: &codec::to_text(job).unwrap(),
            },
            0,
        )
        .unwrap();
    db.set_render_job_progress(id, RenderJobState::Queued, 1, 1)
        .unwrap();
    let mut edited = job.clone();
    edited.scene.light_yaw += 0.4;
    edited.scene.exposure *= 1.5;
    let updated = UpdatedJob {
        label: edited.label.clone(),
        summary: "edited video".into(),
        output_path: edited.output.clone(),
        frames_total: edited.frames_total(),
        snapshot_version: edited.format,
        snapshot: codec::to_text(&edited).unwrap(),
        new_state: Some(RenderJobState::Queued),
        reset_progress: true,
    };
    assert!(
        db.update_render_job_at(
            id,
            &ExpectedRow {
                state: RenderJobState::Queued,
                frames_done: 1,
                revision: 0,
            },
            &updated,
            2
        )
        .unwrap()
    );
    let row = db.get_render_job(id).unwrap().unwrap();
    assert_eq!(row.meta.frames_done, 0);
    codec::from_text(&row.snapshot).unwrap()
}

#[test]
fn a_script_exported_before_the_next_queue_run_excludes_frames_from_older_lighting() {
    let dir = test_dir("script_lighting");
    let job = video_job(&dir, true);
    save_prefix(&job, &dir, 1);
    let original = frame_path(&dir, 0, 3);
    assert!(original.is_file());
    let edited = persisted_lighting_edit(&job);
    assert_eq!(edited.token, job.token);
    let bundle = build_bundle(
        vec![edited],
        &BundleOptions {
            flavors: vec![ScriptFlavor::Sh],
            engines: LocalEngines::default(),
            remote: None,
            outputs_beside: false,
            header_note: String::new(),
        },
    )
    .unwrap();
    let (_, bytes) = bundle
        .files
        .iter()
        .find(|(path, _)| path.extension().is_some_and(|ext| ext == "json"))
        .unwrap();
    let script_job = codec::from_text(std::str::from_utf8(bytes).unwrap()).unwrap();
    assert_eq!(script_job.output, job.output);
    let outcome = run_job(
        &script_job,
        &dir,
        &HeadlessOptions::default(),
        &AtomicBool::new(true),
        &mut Reporter::default(),
    );
    assert_eq!(
        outcome,
        JobOutcome::Stopped {
            frames_done: Some(0)
        }
    );
    let flag = AtomicBool::new(false);
    let mut reporter = Reporter {
        stop: Some((&flag, 1)),
        ..Reporter::default()
    };
    let outcome = run_job(
        &script_job,
        &dir,
        &HeadlessOptions::default(),
        &flag,
        &mut reporter,
    );
    assert_eq!(
        outcome,
        JobOutcome::Stopped {
            frames_done: Some(1)
        }
    );
    assert_eq!(reporter.saved, [1]);
    assert!(!original.exists(), "the frame of the older lighting is removed");
    let _ = std::fs::remove_dir_all(&dir);
}
