//! A cancel inside a frame, and the sentences about the frames a run leaves.

use super::*;

/// Raises `cancel` in the middle of the second frame.
struct CancelInFrame<'a> {
    cancel: &'a AtomicBool,
}

impl FrameReporter for CancelInFrame<'_> {
    fn frame_progress(&mut self, progress: FrameProgress) {
        if progress.index == 1 && progress.fraction > 0.0 && progress.fraction < 1.0 {
            self.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn frame_saved(&mut self, _index: usize, _frames_done: usize, _total: usize, _secs: f32) {}
}

impl VideoReporter for CancelInFrame<'_> {
    fn encode_progress(&mut self, _share: f32) {}
}

/// The cancel flag is read inside a frame, and a stopped frame is not written.
#[test]
fn a_cancel_inside_a_frame_writes_no_frame() {
    let dir = test_dir("cancel_in_frame");
    let (folder, mut wanted) = claimed(&dir);
    wanted.samples_per_pixel = 16;
    wanted.keep_frames = true;
    let cancel = AtomicBool::new(false);
    let mut reporter = CancelInFrame { cancel: &cancel };

    let end = produce(&wanted, &folder, &cancel, &mut reporter, mp4_support);

    assert!(
        matches!(
            end,
            RunEnd::Cancelled {
                left: FramesLeft::Kept(1)
            }
        ),
        "{end:?}"
    );
    assert!(folder.root().join("frame_1.png").exists());
    assert!(!folder.root().join("frame_2.png").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every end drops the marker; the legend stays beside a video or frames that are there, and
/// the folder goes when nothing is left.
#[test]
fn a_failed_or_kept_video_keeps_its_frames_and_drops_the_marker() {
    let cancelled = |left| RunEnd::Cancelled { left };
    let failed = RunEnd::Failed {
        message: "x".to_owned(),
        frames_done: 0,
    };
    let not_deleted = FramesLeft::NotDeleted {
        count: 1,
        error: "denied".to_owned(),
    };
    // The end, whether a frame is in the folder, and whether legend and folder stay.
    for (name, end, frame, stays) in [
        ("released_failed", failed, true, true),
        ("released_kept", cancelled(FramesLeft::Kept(1)), true, true),
        ("released_not_deleted", cancelled(not_deleted), true, true),
        (
            "released_deleted",
            cancelled(FramesLeft::Deleted(1)),
            false,
            false,
        ),
        ("released_none", cancelled(FramesLeft::None), false, false),
    ] {
        let dir = test_dir(name);
        let folder = VideoFolder::for_one_run(&dir.join("clip")).expect("a free folder");
        let root = folder.root().to_path_buf();
        if frame {
            std::fs::write(root.join("frame_1.png"), "x").unwrap();
        }
        std::fs::write(root.join("optical.txt"), "legend").unwrap();

        finish_run(&end, folder);

        assert_eq!(root.exists(), stays, "{name}");
        assert_eq!(root.join("frame_1.png").exists(), frame, "{name}");
        assert_eq!(root.join("optical.txt").exists(), stays, "{name}");
        assert!(!root.join(".pleochroma-job").exists(), "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn the_end_of_a_video_says_where_its_frames_are() {
    let cancelled = |left| RunEnd::Cancelled { left };
    let denied = |count| FramesLeft::NotDeleted {
        count,
        error: "denied".to_owned(),
    };
    let video = PathBuf::from("out/v.mp4");
    let exported = format!("Exported {}", video.display());
    let failed = |frames_done| RunEnd::Failed {
        message: "x.".to_owned(),
        frames_done,
    };
    let open_sentence = RunEnd::Failed {
        message: "x".to_owned(),
        frames_done: 2,
    };
    for (end, expected) in [
        (cancelled(FramesLeft::None), "Video export cancelled."),
        (
            cancelled(FramesLeft::Deleted(150)),
            "Video export cancelled. Its 150 frames were deleted.",
        ),
        (
            cancelled(FramesLeft::Deleted(1)),
            "Video export cancelled. Its 1 frame was deleted.",
        ),
        (
            cancelled(FramesLeft::Kept(150)),
            "Video export cancelled. Its 150 frames are in out.",
        ),
        (
            cancelled(FramesLeft::Kept(1)),
            "Video export cancelled. Its 1 frame is in out.",
        ),
        (
            cancelled(denied(150)),
            "Video export cancelled. Its 150 frames could not be deleted and are in out: denied",
        ),
        (
            cancelled(denied(1)),
            "Video export cancelled. Its 1 frame could not be deleted and is in out: denied",
        ),
        (
            RunEnd::Finished {
                outcome: EncodeOutcome::Mp4 {
                    path: video,
                    reduced_to: None,
                },
                kept: None,
            },
            exported.as_str(),
        ),
        (failed(2), "x. The frames rendered so far are in out."),
        (open_sentence, "x. The frames rendered so far are in out."),
        (failed(0), "x."),
    ] {
        assert_eq!(end_text(&end, Path::new("out")), expected, "{end:?}");
    }
}
