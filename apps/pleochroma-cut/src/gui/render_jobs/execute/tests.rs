//! What a finished or failed run says, outside the frame loop.

use super::*;

#[test]
fn a_queued_video_made_smaller_says_so_in_its_row() {
    let path = PathBuf::from("out/v.mp4");
    let mp4 = |reduced_to| EncodeOutcome::Mp4 {
        path: path.clone(),
        reduced_to,
    };
    let gif = EncodeOutcome::Gif {
        path: PathBuf::from("out/v.gif"),
        mp4_failure_reason: None,
    };
    let folder = Path::new("out");
    let row_note = |outcome: &EncodeOutcome| {
        let (_, message) = encode_outcome_message(outcome, None, folder);
        finished_note(outcome, message)
    };
    let full_mp4 = mp4(None);
    let reduced_mp4 = mp4(Some((7632, 4656)));
    assert_eq!(row_note(&full_mp4), None);
    assert_eq!(
        row_note(&reduced_mp4),
        Some(format!(
            "Exported {} at 7632 x 4656 to fit this app's H.264 frame size limit. \
             The full-size PNG frames are in {}.",
            path.display(),
            folder.display()
        ))
    );
    assert_eq!(
        row_note(&gif),
        Some(format!(
            "ffmpeg was not found, so the video is an animated GIF: {}. The PNG frames are in {}.",
            Path::new("out/v.gif").display(),
            folder.display()
        ))
    );
}

#[test]
fn a_finished_job_says_what_a_frame_lost_whatever_its_note_says() {
    struct Ignores;
    impl JobSink for Ignores {
        fn progress(&mut self, _: &JobProgress) {}
        fn frame_finished(&mut self, _: u32, _: u32) {}
    }

    let mut sink = Ignores;
    let mut reporter = SinkReporter {
        sink: &mut sink,
        eta: EtaEstimator::default(),
        frames_done: 0,
        work: None,
        lost_light: false,
        percent: PercentSteps::default(),
        now: &Instant::now,
    };
    let sentence = "Some pixels are missing light because a crystal boundary solve failed.";
    for (note, lost_light, expected) in [
        (Some(sentence), false, false),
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
    let done = with_solve_note(Some("Saved.".into()), reporter.lost_light);
    assert_eq!(done.as_deref(), Some(format!("Saved. {sentence}").as_str()));
}

/// Without ffmpeg the queue keeps the frames beside the GIF and says where they are.
#[test]
fn a_run_without_ffmpeg_keeps_its_frames_in_the_queue() {
    struct Ignores;
    impl JobSink for Ignores {
        fn progress(&mut self, _: &JobProgress) {}
        fn frame_finished(&mut self, _: u32, _: u32) {}
    }
    fn no_ffmpeg() -> Mp4Support {
        Mp4Support::NoProgram
    }

    let dir = std::env::temp_dir().join(format!("queue_no_ffmpeg_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let job = crate::gui::render_jobs::tests::video_job(&dir, false);
    let JobKind::TiltVideo(video) = &job.kind else {
        panic!("expected a video")
    };
    let folder = VideoFolder::acquire(&dir, &job.token).unwrap();
    let scene = convert::snapshot_from_job(&job, None);
    let request = convert::video_request_from_job(
        &job,
        video,
        scene,
        dir.clone(),
        RemoteSelection::local_only(),
        LocalComputeTarget::Cpu,
    );
    let plan = request.plan();
    let (owned, existing) = folder.frames("revision", &plan).unwrap();
    let cancel = AtomicBool::new(false);
    let mut sink = Ignores;
    let mut reporter = SinkReporter::starting(&mut sink, 0, &Instant::now);
    let frames = frames::render_frames_tapped(
        &request,
        &owned,
        existing,
        &RenderTaps::default(),
        &cancel,
        &mut reporter,
    );
    let FramesOutcome::Done(paths) = frames else {
        panic!("expected every frame");
    };

    let outcome = finish_video(
        video,
        &request,
        folder.root(),
        (&owned, &paths, &plan),
        no_ffmpeg,
        &cancel,
        &mut reporter,
    );

    let JobOutcome::Done {
        note: Some(note), ..
    } = outcome
    else {
        panic!("expected a note, got {outcome:?}");
    };
    assert!(note.contains(&dir.display().to_string()), "{note}");
    let pictures = (0..3)
        .filter(|&index| frames::frame_path(&dir, index, 3).is_file())
        .count();
    assert_eq!(pictures, 3);
    assert!(dir.join("README.txt").is_file());
    drop(folder);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_failure_outside_the_frame_loop_knows_no_count() {
    let stopped = "The render stopped unexpectedly: boom";
    assert_eq!(
        panic_failure(&"boom", None),
        failed(FailureKind::Render, stopped.to_owned(), None)
    );
    assert_eq!(
        panic_failure(&String::from("boom"), Some(7)),
        failed(FailureKind::Render, stopped.to_owned(), Some(7))
    );
    for (error_kind, expected) in [
        (std::io::ErrorKind::PermissionDenied, FailureKind::Input),
        (std::io::ErrorKind::NotFound, FailureKind::Output),
    ] {
        let outcome = folder_failure(Path::new("out"), &std::io::Error::from(error_kind));
        assert!(
            matches!(&outcome, JobOutcome::Failed { kind, message, frames_done: None }
                if *kind == expected
                    && message.starts_with("Could not use the video folder out: ")),
            "{outcome:?}"
        );
    }
}
