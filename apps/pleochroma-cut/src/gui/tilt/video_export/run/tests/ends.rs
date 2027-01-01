//! What a whole run of the dialog leaves in its folder.

use super::*;
use pleochroma::renderer::optical_overlay::OpticalPresentation;

/// Runs `wanted` to its end without a cancel and gives the folder back.
fn run_to_end(
    wanted: &VideoExportRequest,
    folder: VideoFolder,
    support: fn() -> Mp4Support,
) -> RunEnd {
    let cancel = AtomicBool::new(false);
    let mut reporter = CancelAt {
        cancel: &cancel,
        at: 0,
    };
    let end = produce(wanted, &folder, &cancel, &mut reporter, support);
    finish_run(&end, folder);
    end
}

/// The names in `folder`, in order.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = files_under(folder)
        .iter()
        .filter_map(|path| path.file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn no_ffmpeg() -> Mp4Support {
    Mp4Support::NoProgram
}

#[test]
fn a_run_without_ffmpeg_keeps_its_frames_in_the_dialog() {
    let dir = test_dir("no_ffmpeg_dialog");
    let (folder, mut wanted) = claimed(&dir);
    wanted.keep_frames = false;
    let root = folder.root().to_path_buf();

    let end = run_to_end(&wanted, folder, no_ffmpeg);

    assert!(
        matches!(
            end,
            RunEnd::Finished {
                outcome: EncodeOutcome::Gif { .. },
                kept: Some(_),
            }
        ),
        "{end:?}"
    );
    assert_eq!(pictures_under(&root).len(), 3);
    assert!(root.join("README.txt").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_finished_video_of_the_dialog_leaves_only_the_video() {
    type Row = (&'static str, fn() -> Mp4Support, &'static [&'static str]);
    let without: &[&str] = &[
        "README.txt",
        "frame_1.png",
        "frame_2.png",
        "frame_3.png",
        "test.gif",
    ];
    let mut rows: Vec<Row> = vec![("only_video_gif", no_ffmpeg, without)];
    // The MP4 row needs an ffmpeg on this machine.
    if mp4_support() == Mp4Support::Ready {
        rows.push(("only_video_mp4", mp4_support, &["test.mp4"]));
    }
    for (name, support, expected) in rows {
        let dir = test_dir(name);
        let (folder, mut wanted) = claimed(&dir);
        wanted.keep_frames = false;
        let root = folder.root().to_path_buf();

        run_to_end(&wanted, folder, support);

        assert_eq!(names(&root), expected, "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_kept_sequence_has_no_hidden_files() {
    for (name, diagnostics) in [("kept_plain", false), ("kept_diagnostics", true)] {
        let dir = test_dir(name);
        let (folder, mut wanted) = claimed(&dir);
        wanted.keep_frames = true;
        if diagnostics {
            wanted.scene.optical_diagnostics = Some(OpticalPresentation::default());
        }
        let root = folder.root().to_path_buf();

        run_to_end(&wanted, folder, mp4_support);

        let found = names(&root);
        assert_eq!(pictures_under(&root).len(), 3, "{name}: {found:?}");
        assert!(
            found.iter().any(|file| file.starts_with("test.")),
            "{name}: {found:?}"
        );
        assert_eq!(
            root.join("optical.txt").is_file(),
            diagnostics,
            "{name}: {found:?}"
        );
        assert!(
            found.iter().all(|file| !file.starts_with('.')),
            "{name}: {found:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[test]
fn a_folder_that_cannot_be_released_fails_nothing() {
    let dir = test_dir("cannot_release");
    let (folder, _) = claimed(&dir);
    let root = folder.root().to_path_buf();
    std::fs::create_dir(root.join("optical.txt")).unwrap();

    finish_run(
        &RunEnd::Cancelled {
            left: FramesLeft::None,
        },
        folder,
    );

    assert!(root.is_dir());
    let _ = std::fs::remove_dir_all(&dir);
}
