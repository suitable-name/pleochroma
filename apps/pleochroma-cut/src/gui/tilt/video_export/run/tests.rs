use super::{
    super::frames::tests::{request, test_dir},
    *,
};
use crate::{
    bridge::{
        export_thread::ComputeTarget, render_thread::RenderContext, solve_note::SOLVE_NOTE,
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use std::sync::{Mutex, atomic::Ordering};

mod cancel;
mod ends;

/// Fails if the finished video's message drops the failed-solve note.
#[test]
fn the_finished_video_message_keeps_the_solve_note() {
    let done = done_message("Saved.".to_owned(), true);
    assert_eq!(done, format!("Saved. {SOLVE_NOTE}."));
    assert_eq!(done_message("Saved.".to_owned(), false), "Saved.");
}

#[test]
fn a_finished_job_says_what_a_frame_lost_whatever_its_note_says() {
    let mut reporter = SlintFrameReporter {
        ui_weak: slint::Weak::default(),
        activity_id: 0,
        eta: EtaEstimator::default(),
        work: None,
        lost_light: false,
        status: StatusLine::default(),
        percent: PercentSteps::default(),
    };
    let sentence = format!("{SOLVE_NOTE}.");
    for (note, lost_light, expected) in [
        (Some(sentence.as_str()), false, false),
        (Some("Rendering."), true, true),
        (None, false, true),
    ] {
        reporter.frame_progress(FrameProgress {
            index: 0,
            total: 2,
            fraction: 0.5,
            stage: None,
            note: note.map(str::to_owned),
            lost_light,
        });
        assert_eq!(reporter.lost_light, expected, "{note:?}");
    }
    assert_eq!(
        done_message("Saved.".to_owned(), reporter.lost_light),
        format!("Saved. {sentence}")
    );
}

/// The line is the stage, else the last note, and it is answered only when it changed.
#[test]
fn the_status_line_shows_the_stage_then_the_last_note_and_writes_only_changes() {
    let mut line = StatusLine::default();
    let shadow = |f| Some(JobStage::StoneShadow { fraction: f });
    let text = |words: &str| Some(words.to_owned());
    assert_eq!(line.next(None, None), text("Rendering..."));
    assert_eq!(line.next(None, None), None);
    assert_eq!(
        line.next(shadow(0.0), None),
        text("Computing the stone shadow...")
    );
    assert_eq!(line.next(shadow(0.004), None), None);
    assert_eq!(
        line.next(shadow(0.45), None),
        text("Computing the stone shadow... 45%")
    );
    assert_eq!(line.next(None, None), text("Rendering..."));
    assert_eq!(
        line.next(None, text("The coordinator is slow.")),
        text("The coordinator is slow.")
    );
    assert_eq!(line.next(None, None), None);
    assert_eq!(
        line.next(Some(JobStage::Diagnostics), text("Second.")),
        text("Tracing Optical Diagnostics")
    );
    assert_eq!(line.next(None, None), text("Second."));
}

/// The folder of a dialog video under `dir` and a three-frame request that writes into it.
fn claimed(dir: &Path) -> (VideoFolder, VideoExportRequest) {
    let folder = VideoFolder::for_one_run(&dir.join("clip")).expect("a free folder");
    let mut wanted = request(dir);
    wanted.out_dir = folder.root().to_path_buf();
    (folder, wanted)
}

/// Raises `cancel` when `at` frames are on disk; 0 never does.
struct CancelAt<'a> {
    cancel: &'a AtomicBool,
    at: usize,
}

impl FrameReporter for CancelAt<'_> {
    fn frame_progress(&mut self, _progress: FrameProgress) {}

    fn frame_saved(&mut self, _index: usize, frames_done: usize, _total: usize, _secs: f32) {
        if frames_done == self.at {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }
}

impl VideoReporter for CancelAt<'_> {
    fn encode_progress(&mut self, _share: f32) {}
}

/// One report of a run, in the order it came.
#[derive(Debug, PartialEq)]
enum Report {
    Saved,
    Encode(f32),
}

/// Records the saved frames and the shares of the encode, and cancels like [`CancelAt`].
struct Recording<'a> {
    stop: CancelAt<'a>,
    reports: Vec<Report>,
}

impl FrameReporter for Recording<'_> {
    fn frame_progress(&mut self, _progress: FrameProgress) {}

    fn frame_saved(&mut self, index: usize, frames_done: usize, total: usize, secs: f32) {
        self.reports.push(Report::Saved);
        self.stop.frame_saved(index, frames_done, total, secs);
    }
}

impl VideoReporter for Recording<'_> {
    fn encode_progress(&mut self, share: f32) {
        self.reports.push(Report::Encode(share));
    }
}

#[test]
fn a_finished_loop_is_followed_by_the_encode() {
    for (name, at) in [
        ("encode_after_loop", 0),
        ("encode_cancel_first", 1),
        ("encode_cancel_last", 3),
    ] {
        let dir = test_dir(name);
        let (folder, wanted) = claimed(&dir);
        let cancel = AtomicBool::new(false);
        let mut reporter = Recording {
            stop: CancelAt {
                cancel: &cancel,
                at,
            },
            reports: Vec::new(),
        };

        let end = produce(&wanted, &folder, &cancel, &mut reporter, mp4_support);

        let reports = reporter.reports;
        let first_encode = reports
            .iter()
            .position(|report| matches!(report, Report::Encode(_)));
        if at == 0 {
            assert!(matches!(end, RunEnd::Finished { .. }), "{end:?}");
            assert_eq!(first_encode, Some(3), "{reports:?}");
            assert_eq!(reports[..3], [Report::Saved, Report::Saved, Report::Saved]);
            assert_eq!(reports[3], Report::Encode(0.0), "{reports:?}");
            assert_eq!(reports.last(), Some(&Report::Encode(1.0)), "{reports:?}");
        } else {
            assert!(matches!(end, RunEnd::Cancelled { .. }), "{end:?}");
            assert_eq!(first_encode, None, "{name}: {reports:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_section_is_told_that_it_encodes() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let progressed = Calls::<(i32, f32)>::default();
        let sink = progressed.sink();
        ui.global::<ActivityModel>()
            .on_progress_external(move |id, share| sink((id, share)));
        let model = ui.global::<TiltVideoExportModel>();
        model.set_is_exporting(true);
        model.set_eta_text("about 1 min left".into());

        show_encoding(&ui, 0.4, 7);

        assert!(model.get_encoding());
        assert_eq!(model.get_progress().to_bits(), 0.4_f32.to_bits());
        assert_eq!(model.get_eta_text(), "");
        assert_eq!(model.get_status_message(), "Encoding the video...");
        assert_eq!(progressed.take(), [(7, 0.4)]);

        let finished = RunEnd::Finished {
            outcome: EncodeOutcome::Mp4 {
                path: PathBuf::from("out/v.mp4"),
                reduced_to: None,
            },
            kept: None,
        };
        show_end(&ui, &end_report(&finished, Path::new("out"), false), 7);
        assert!(!model.get_encoding());
    });
}

/// [`produce`] with the cancel flag raised when `at` frames are on disk.
fn produce_cancelled_at(wanted: &VideoExportRequest, folder: &VideoFolder, at: usize) -> RunEnd {
    let cancel = AtomicBool::new(false);
    let mut reporter = CancelAt {
        cancel: &cancel,
        at,
    };
    produce(wanted, folder, &cancel, &mut reporter, mp4_support)
}

/// The videos and GIFs in `folder` and below it.
fn videos_under(folder: &Path) -> Vec<PathBuf> {
    files_under(folder)
        .into_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "mp4" || ext == "gif")
        })
        .collect()
}

#[test]
fn a_cancel_in_the_loop_makes_no_video() {
    let dir = test_dir("cancel_in_loop");
    let (folder, wanted) = claimed(&dir);

    let end = produce_cancelled_at(&wanted, &folder, 1);

    assert!(
        matches!(
            end,
            RunEnd::Cancelled {
                left: FramesLeft::Kept(1)
            }
        ),
        "{end:?}"
    );
    let pictures = pictures_under(folder.root());
    assert_eq!(pictures, [folder.root().join("frame_1.png")]);
    assert_eq!(videos_under(folder.root()), [] as [PathBuf; 0]);
    assert!(!folder.root().join("README.txt").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cancel with "Keep PNG Frames" off leaves no file and no folder.
#[test]
fn a_cancelled_direct_video_leaves_nothing_behind() {
    let dir = test_dir("cancel_leaves_nothing");
    let (folder, mut wanted) = claimed(&dir);
    wanted.keep_frames = false;
    let root = folder.root().to_path_buf();

    let end = produce_cancelled_at(&wanted, &folder, 1);

    assert!(
        matches!(
            end,
            RunEnd::Cancelled {
                left: FramesLeft::Deleted(1)
            }
        ),
        "{end:?}"
    );
    folder.release(false).unwrap();
    assert!(!root.exists());
    assert!(root.parent().is_some_and(Path::is_dir));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancel_keeps_the_frames_the_cutter_asked_for() {
    for (name, at) in [("cancel_keeps_first", 1), ("cancel_keeps_all", 3)] {
        let dir = test_dir(name);
        let (folder, mut wanted) = claimed(&dir);
        wanted.keep_frames = true;
        let root = folder.root().to_path_buf();

        let end = produce_cancelled_at(&wanted, &folder, at);

        let RunEnd::Cancelled { left } = &end else {
            panic!("{name}: expected a cancel, got {end:?}");
        };
        assert_eq!(*left, FramesLeft::Kept(at), "{name}");
        finish_run(&end, folder);
        assert_eq!(pictures_under(&root).len(), at, "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn what_a_cancel_leaves_is_decided_once() {
    let denied = FramesLeft::NotDeleted {
        count: 2,
        error: "denied".to_owned(),
    };
    for (done, keep, refusal, expected, asked) in [
        (0, false, None, FramesLeft::None, 0),
        (0, true, None, FramesLeft::None, 0),
        (1, true, None, FramesLeft::Kept(1), 0),
        (1, false, None, FramesLeft::Deleted(1), 1),
        (2, false, Some("denied"), denied, 1),
    ] {
        let mut calls = 0;
        let left = frames_left(done, keep, || {
            calls += 1;
            refusal.map_or(Ok(()), |text: &str| Err(io::Error::other(text)))
        });
        assert_eq!(left, expected, "{done}, keep {keep}");
        assert_eq!(calls, asked, "{done}, keep {keep}");
    }
}

#[test]
fn a_foreign_file_stays_and_keeps_the_folder() {
    let dir = test_dir("cancel_foreign_file");
    let (folder, mut wanted) = claimed(&dir);
    wanted.keep_frames = false;
    let root = folder.root().to_path_buf();
    std::fs::write(root.join("notes.txt"), "mine").unwrap();

    let end = produce_cancelled_at(&wanted, &folder, 1);

    assert!(matches!(end, RunEnd::Cancelled { .. }), "{end:?}");
    folder.release(false).unwrap();
    assert_eq!(files_under(&root), [root.join("notes.txt")]);
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "mine"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_panic_counts_the_frames_that_are_there() {
    let dir = test_dir("count_pictures");
    for name in ["frame_1.png", "frame_2.png", "clip.gif", "frame_1.txt"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    let empty = dir.join("empty");
    std::fs::create_dir(&empty).unwrap();

    assert_eq!(existing_png_count(&dir), 2);
    assert_eq!(existing_png_count(&empty), 0);
    assert_eq!(existing_png_count(&dir.join("missing")), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cancel_after_the_last_frame_makes_no_video() {
    let dir = test_dir("cancel_after_last");
    let (folder, wanted) = claimed(&dir);

    let end = produce_cancelled_at(&wanted, &folder, 3);

    assert!(
        matches!(
            end,
            RunEnd::Cancelled {
                left: FramesLeft::Kept(3)
            }
        ),
        "{end:?}"
    );
    assert_eq!(pictures_under(folder.root()).len(), 3);
    assert_eq!(videos_under(folder.root()), [] as [PathBuf; 0]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_whole_run_makes_a_video_and_drops_its_frames() {
    for (name, keep_frames, dropped) in [
        ("whole_run_dropped", false, true),
        ("whole_run_kept", true, false),
    ] {
        let dir = test_dir(name);
        let (folder, mut wanted) = claimed(&dir);
        wanted.keep_frames = keep_frames;

        let end = produce_cancelled_at(&wanted, &folder, 0);

        let RunEnd::Finished { outcome, .. } = &end else {
            panic!("{name}: expected a video, got {end:?}");
        };
        let (EncodeOutcome::Mp4 { path, .. } | EncodeOutcome::Gif { path, .. }) = outcome else {
            panic!("{name}: expected a video, got {end:?}");
        };
        assert!(std::fs::metadata(path).is_ok_and(|meta| meta.len() > 0));
        // A GIF, which a machine without ffmpeg writes, never replaces the frames.
        let left = if dropped && !outcome.needs_the_frames() {
            0
        } else {
            3
        };
        assert_eq!(pictures_under(folder.root()).len(), left, "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_run_that_cannot_render_says_why() {
    // Only a folder that can be continued reads manifests, so only it can fail to prepare.
    let dir = test_dir("cannot_prepare");
    let folder =
        VideoFolder::acquire_unique(&dir.join("clip"), "token", &[]).expect("a free folder");
    let mut wanted = request(&dir);
    wanted.out_dir = folder.root().to_path_buf();
    std::fs::create_dir(folder.root().join(".video-generation.json")).unwrap();
    let end = produce_cancelled_at(&wanted, &folder, 0);
    let RunEnd::Failed {
        message,
        frames_done: 0,
    } = &end
    else {
        panic!("expected a failure before the first frame, got {end:?}");
    };
    assert!(
        message.starts_with("Could not prepare the video frames: "),
        "{message}"
    );
    let _ = std::fs::remove_dir_all(&dir);

    let dir = test_dir("wrong_total");
    let (folder, mut wanted) = claimed(&dir);
    wanted.total_frames = 4;
    let end = produce_cancelled_at(&wanted, &folder, 0);
    let RunEnd::Failed {
        message,
        frames_done: 0,
    } = &end
    else {
        panic!("expected a failure before the first frame, got {end:?}");
    };
    assert_eq!(message, "The sweep gives 3 frames, but the video expects 4.");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Asks [`end_of_encode`] about three frames in `out`, with `settled` as the answer of
/// `settle`, and compares the end and how often `discard` and `settle` were asked.
fn check_end(
    outcome: EncodeOutcome,
    settled: Result<Option<KeptFrames>, String>,
    expected: &RunEnd,
    (discards, settles): (usize, usize),
) {
    let (mut discarded, mut asked) = (0, 0);
    let row = format!("{outcome:?}, settled {settled:?}");
    let end = end_of_encode(
        outcome,
        (3, Path::new("out")),
        false,
        || {
            discarded += 1;
            Ok(())
        },
        |_| {
            asked += 1;
            settled
        },
    );
    assert_eq!(format!("{end:?}"), format!("{expected:?}"), "{row}");
    assert_eq!((discarded, asked), (discards, settles), "{row}");
}

#[test]
fn a_run_ends_as_its_frames_were_settled() {
    let mp4 = || EncodeOutcome::Mp4 {
        path: PathBuf::from("out/v.mp4"),
        reduced_to: None,
    };
    let gif = || EncodeOutcome::Gif {
        path: PathBuf::from("out/v.gif"),
        mp4_failure_reason: None,
    };
    let kept = || KeptFrames {
        dir: PathBuf::from("out"),
        readme: None,
    };
    let finished = |outcome, kept| RunEnd::Finished { outcome, kept };
    let failed = |message: &str| RunEnd::Failed {
        message: message.to_owned(),
        frames_done: 0,
    };

    check_end(mp4(), Ok(None), &finished(mp4(), None), (0, 1));
    check_end(
        gif(),
        Ok(Some(kept())),
        &finished(gif(), Some(kept())),
        (0, 1),
    );
    check_end(mp4(), Err("denied".to_owned()), &failed("denied"), (0, 1));
    let only_frames = EncodeOutcome::FramesOnly {
        error: "no".to_owned(),
    };
    let unencoded = format!(
        "The video could not be made. no The PNG frames are in {}.",
        Path::new("out").display()
    );
    check_end(only_frames, Ok(Some(kept())), &failed(&unencoded), (0, 1));
    let cancelled = RunEnd::Cancelled {
        left: FramesLeft::Deleted(3),
    };
    check_end(EncodeOutcome::Cancelled, Ok(None), &cancelled, (1, 0));
}

#[test]
fn each_end_has_its_text_and_its_message_kind() {
    let out = Path::new("out");
    let note = format!("{SOLVE_NOTE}.");
    let mp4 = RunEnd::Finished {
        outcome: EncodeOutcome::Mp4 {
            path: out.join("v.mp4"),
            reduced_to: None,
        },
        kept: None,
    };
    let gif = RunEnd::Finished {
        outcome: EncodeOutcome::Gif {
            path: out.join("v.gif"),
            mp4_failure_reason: None,
        },
        kept: None,
    };
    for (end, kind) in [(&mp4, MessageKind::Success), (&gif, MessageKind::Info)] {
        for lost_light in [false, true] {
            let report = end_report(end, out, lost_light);
            assert_eq!(report.toast, kind, "{end:?}");
            assert!(report.finished && !report.failed && !report.only_when_closed);
            assert_eq!(report.text.ends_with(&note), lost_light, "{}", report.text);
        }
    }
    let exported = format!("Exported {}", out.join("v.mp4").display());
    assert_eq!(end_report(&mp4, out, false).text, exported);

    let cancelled = RunEnd::Cancelled {
        left: FramesLeft::None,
    };
    let report = end_report(&cancelled, out, false);
    assert_eq!(report.text, "Video export cancelled.");
    assert_eq!(report.toast, MessageKind::Info);
    assert!(report.only_when_closed && !report.failed && !report.finished);

    let failed = RunEnd::Failed {
        message: "x".to_owned(),
        frames_done: 0,
    };
    let report = end_report(&failed, out, false);
    assert_eq!(report.text, "x");
    assert_eq!(report.toast, MessageKind::Error);
    assert!(report.failed && !report.finished && !report.only_when_closed);
}

#[test]
fn the_end_of_a_run_frees_the_section() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let ended = Calls::<i32>::default();
        ui.global::<ActivityModel>()
            .on_finish_external(ended.sink());
        let model = ui.global::<TiltVideoExportModel>();
        let finished = || RunEnd::Finished {
            outcome: EncodeOutcome::Mp4 {
                path: PathBuf::from("out/v.mp4"),
                reduced_to: None,
            },
            kept: None,
        };
        let cancelled = || RunEnd::Cancelled {
            left: FramesLeft::None,
        };
        let failed = || RunEnd::Failed {
            message: "x".to_owned(),
            frames_done: 0,
        };
        // The end, whether the dialog is open, and whether a toast is due.
        for (end, dialog_open, told) in [
            (finished(), true, true),
            (cancelled(), true, false),
            (cancelled(), false, true),
            (failed(), true, true),
        ] {
            let report = end_report(&end, Path::new("out"), false);
            model.set_is_exporting(true);
            model.set_has_error(!report.failed);
            model.set_progress(0.4);
            model.set_eta_text("about 1 min left".into());
            ui.global::<TiltModel>().set_dialog_open(dialog_open);
            let before = ui.get_toast_message();

            show_end(&ui, &report, 7);

            assert!(!model.get_is_exporting(), "{end:?}");
            assert_eq!(model.get_eta_text(), "", "{end:?}");
            assert_eq!(ended.take(), [7], "{end:?}");
            let progress: f32 = if report.finished { 1.0 } else { 0.4 };
            assert_eq!(model.get_progress().to_bits(), progress.to_bits(), "{end:?}");
            assert_eq!(model.get_has_error(), report.failed, "{end:?}");
            assert_eq!(model.get_status_message(), report.text.as_str(), "{end:?}");
            let toast = ui.get_toast_message();
            if told {
                assert_eq!(toast, report.text.as_str(), "{end:?}");
            } else {
                assert_eq!(toast, before, "{end:?}");
            }
        }
    });
}

/// The pause is given back exactly once, whatever the work does.
#[test]
fn a_run_that_panics_gives_the_live_view_back_once() {
    let ctx = Arc::new(Mutex::new(RenderContext {
        export_active_count: 1,
        ..Default::default()
    }));
    let count = || RenderContext::lock(&ctx).export_active_count;

    let panicked = run_held::<()>(Some(LiveViewHold::acquire(&ctx)), || panic!("boom"));
    assert_eq!(panicked, Err("boom".to_owned()));
    assert_eq!(count(), 1);

    let held = run_held(Some(LiveViewHold::acquire(&ctx)), || {
        assert_eq!(count(), 2);
        7
    });
    assert_eq!(held, Ok(7));
    assert_eq!(count(), 1);

    assert_eq!(run_held(None, || 7), Ok(7));
    assert_eq!(count(), 1);
}

/// The files in `folder` and below it.
fn files_under(folder: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .expect("a readable folder")
        .filter_map(Result::ok)
        .flat_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

/// The pictures in `folder` and below it.
fn pictures_under(folder: &Path) -> Vec<PathBuf> {
    files_under(folder)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "png"))
        .collect()
}

/// The thread claims the folder: the next free name, and the reason where none can be made.
#[test]
fn a_folder_that_cannot_be_claimed_ends_the_run_with_its_reason() {
    let dir = test_dir("claim");
    let mut wanted = request(&dir);

    wanted.out_dir = dir.join("clip");
    let first = claim(&mut wanted).expect("a free folder");
    assert_eq!(wanted.out_dir, first.root());
    assert!(wanted.out_dir.is_dir());

    wanted.out_dir = dir.join("clip");
    let second = claim(&mut wanted).expect("the next free folder");
    assert_eq!(wanted.out_dir, dir.join("clip (2)"));
    assert_eq!(second.root(), wanted.out_dir);

    std::fs::write(dir.join("file"), b"a file").expect("the file is written");
    let refused = dir.join("file").join("clip");
    wanted.out_dir.clone_from(&refused);
    let Err(message) = claim(&mut wanted) else {
        panic!("no folder can be made below a file");
    };
    assert_eq!(wanted.out_dir, refused);
    let start = format!("Could not claim the video folder {}: ", refused.display());
    assert!(message.starts_with(&start), "{message}");

    drop((first, second));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A start that the system refuses drops the hold with the closure of the thread.
#[test]
fn a_refused_video_thread_gives_the_pause_back() {
    let dir = test_dir("refused_thread");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let mut wanted = request(&dir);
    wanted.out_dir = dir.join("clip");

    let fault = refuse_next_thread("tilt-video-export");
    spawn(
        slint::Weak::default(),
        Some(LiveViewHold::acquire(&ctx)),
        wanted,
        Arc::new(AtomicBool::new(false)),
        1,
    );

    assert!(fault.reached());
    assert_eq!(RenderContext::lock(&ctx).export_active_count, 0);
    // The folder is claimed on the thread, which never ran.
    assert!(!dir.join("clip").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A hold is taken exactly when the run renders on this computer.
#[test]
fn only_a_run_that_renders_here_pauses_the_live_view() {
    let dir = test_dir("pause_per_target");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let mut wanted = request(&dir);
    for (target, held) in [
        (ComputeTarget::LocalOnly, 1),
        (ComputeTarget::Both, 1),
        (ComputeTarget::RemoteOnly, 0),
    ] {
        wanted.remote.compute_target = target;
        let hold = pauses_viewport(&wanted).then(|| LiveViewHold::acquire(&ctx));
        assert_eq!(hold.is_some(), held == 1, "{target:?}");
        assert_eq!(
            RenderContext::lock(&ctx).export_active_count,
            held,
            "{target:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
