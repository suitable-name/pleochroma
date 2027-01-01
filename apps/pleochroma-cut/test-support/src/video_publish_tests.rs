//! Tests of how the vertical pass publishes its files (`video_publish`).

use super::video_publish::{finish_video, keep_beside, write_text};
use crate::{app_source, test_root::TestRoot};
use pleochroma_net::atomic_write::{
    PublishError, StagedFile, is_stage_name, refuse_hard_links_in,
};
use pleochroma_rules::SourceText;
use std::{fs, io};

/// A derived text file is replaced whole; a refused write leaves no other file.
#[test]
fn a_derived_file_is_replaced_whole_and_leaves_nothing_else() {
    let folder = TestRoot::new();
    let dir = folder.path();
    write_text(dir, "a.cmd", "first").unwrap();
    write_text(dir, "a.cmd", "second").unwrap();
    assert_eq!(fs::read_to_string(dir.join("a.cmd")).unwrap(), "second");
    assert_eq!(folder.names(), ["a.cmd"]);

    // A file cannot replace a folder that holds something.
    fs::create_dir(dir.join("b.cmd")).unwrap();
    fs::write(dir.join("b.cmd").join("keep"), "kept").unwrap();
    let error = write_text(dir, "b.cmd", "x").unwrap_err();
    assert!(error.starts_with("cannot write b.cmd: "), "{error}");
    assert_eq!(folder.names(), ["a.cmd", "b.cmd"]);
}

/// The crate renames nothing itself, so every file goes through the shared writer, which syncs
/// first. Only the journal of the capture files is flushed by hand.
#[test]
fn no_file_of_this_crate_is_renamed_without_a_sync() {
    let files = app_source::sources("test-support/src", "rs");
    let holding = |call: &'static str| {
        files
            .iter()
            .filter(|file| file.code().contains(call))
            .map(SourceText::path)
            .collect::<Vec<_>>()
    };
    assert_eq!(holding("fs::rename("), [] as [&str; 0]);
    assert_eq!(holding("file.flush()"), ["test-support/src/capture_files.rs"]);
}

/// A video that cannot replace the old one stays under a name the message states, also where
/// the drive has no hard links.
#[test]
fn a_finished_video_survives_a_refused_rename() {
    let folder = TestRoot::new();
    let dir = folder.path();
    // A file cannot be renamed onto a folder.
    fs::create_dir(dir.join("a.mp4")).unwrap();
    fs::write(dir.join("a.mp4").join("keep"), "kept").unwrap();
    let links = refuse_hard_links_in(dir);
    let film = |video: &str| {
        finish_video(dir, "a", |part| {
            fs::write(dir.join(part), video).map_err(|error| error.to_string())
        })
        .unwrap_err()
    };
    let message_ends = |kept: &str| {
        format!(
            "The finished video is {kept}; close the program that uses the old one and rename it"
        )
    };

    let error = film("new video");
    assert!(error.starts_with("cannot replace a.mp4: "), "{error}");
    assert!(error.ends_with(&message_ends("a.new.mp4")), "{error}");
    assert_eq!(fs::read_to_string(dir.join("a.new.mp4")).unwrap(), "new video");
    assert_eq!(folder.names(), ["a.mp4", "a.new.mp4"]);
    assert!(dir.join("a.mp4").join("keep").is_file());

    let error = film("newer video");
    assert!(error.ends_with(&message_ends("a.new-2.mp4")), "{error}");
    assert_eq!(
        fs::read_to_string(dir.join("a.new-2.mp4")).unwrap(),
        "newer video"
    );
    assert_eq!(fs::read_to_string(dir.join("a.new.mp4")).unwrap(), "new video");
    assert!(links.refused() > 0);
}

/// When no second name can be given either, the finished file is not deleted.
#[test]
fn a_finished_video_that_fits_no_name_stays_where_it_is() {
    let folder = TestRoot::new();
    let dir = folder.path();
    let mut stage = StagedFile::beside(&dir.join("a.mp4")).unwrap();
    stage.write_all(b"new video").unwrap();

    let kept = keep_beside(stage, dir, "a", |stage, _| {
        Err(PublishError::for_test(
            io::Error::from(io::ErrorKind::PermissionDenied),
            stage,
        ))
    });
    assert!(is_stage_name(&kept), "{kept}");
    assert_eq!(fs::read_to_string(dir.join(&kept)).unwrap(), "new video");
    assert_eq!(folder.names(), [kept]);
}

/// A file that cannot be made is told before minutes of encoding.
#[test]
fn a_folder_that_takes_no_file_stops_before_the_encoder() {
    let folder = TestRoot::new();
    let missing = folder.path().join("missing");
    let error = finish_video(&missing, "a", |_| panic!("the encoder must not start")).unwrap_err();
    assert!(
        error.starts_with("cannot reserve a file for a.mp4: "),
        "{error}"
    );
    assert_eq!(folder.names(), [] as [String; 0]);
}

/// A failed encoder leaves the previous video as it was and no partial file; a successful one
/// replaces the video by the finished one.
#[test]
fn an_encoder_failure_keeps_the_previous_video() {
    let folder = TestRoot::new();
    let dir = folder.path();
    fs::write(dir.join("a.mp4"), "old video").unwrap();

    let failed = finish_video(dir, "a", |part| {
        // The file is there, empty, before the encoder runs; it began its output, then failed.
        assert_eq!(fs::read(dir.join(part)).unwrap(), b"");
        fs::write(dir.join(part), "half a video").unwrap();
        Err("ffmpeg failed".to_owned())
    });
    assert_eq!(failed, Err("ffmpeg failed".to_owned()));
    assert_eq!(fs::read_to_string(dir.join("a.mp4")).unwrap(), "old video");
    assert_eq!(folder.names(), ["a.mp4"]);

    let output = finish_video(dir, "a", |part| {
        fs::write(dir.join(part), "new video").map_err(|error| error.to_string())
    })
    .unwrap();
    assert_eq!(output, dir.join("a.mp4"));
    assert_eq!(fs::read_to_string(&output).unwrap(), "new video");
    assert_eq!(folder.names(), ["a.mp4"]);
}
