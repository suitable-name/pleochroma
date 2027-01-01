//! Tests of the stage of a recording.

use crate::{
    recording_publish::{RecordingStage, drop_abandoned_leftovers, is_leftover},
    test_root::TestRoot,
};
use std::{
    fs,
    path::Path,
    time::Duration,
};

const OLD_SET: [(&str, &str); 3] = [
    ("045-x.mp4", "old video"),
    ("045-x.srt", "old srt"),
    ("045-x.chapters.txt", "old chapters"),
];

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

fn write_old_set(folder: &Path) {
    for (name, content) in OLD_SET {
        fs::write(folder.join(name), content).unwrap();
    }
}

/// A stage with the video and the texts named by `texts` written, as the recorder writes them.
fn recorded(output: &Path, texts: &[(&str, &str)]) -> RecordingStage {
    let stage = RecordingStage::beside(output).unwrap();
    fs::write(stage.path(), "new video").unwrap();
    for (extension, content) in texts {
        fs::write(stage.path().with_extension(extension), content).unwrap();
    }
    stage
}

const NEW_TEXTS: [(&str, &str); 2] = [("srt", "new srt"), ("chapters.txt", "new chapters")];

fn assert_new_set(folder: &Path, stem: &str) {
    for (extension, content) in [
        ("mp4", "new video"),
        ("srt", "new srt"),
        ("chapters.txt", "new chapters"),
    ] {
        assert_eq!(text(&folder.join(format!("{stem}.{extension}"))), content);
    }
}

#[test]
fn a_recording_replaces_its_set_or_nothing() {
    let root = TestRoot::new();
    write_old_set(root.path());
    let output = root.path().join("045-x.mp4");

    let without_chapters = recorded(&output, &[("srt", "new srt")]);
    let error = without_chapters.publish().unwrap_err();
    assert!(
        error.starts_with("cannot read the chapters of the recording"),
        "{error}"
    );
    for (name, content) in OLD_SET {
        assert_eq!(text(&root.path().join(name)), content);
    }
    assert_eq!(root.names(), ["045-x.chapters.txt", "045-x.mp4", "045-x.srt"]);

    assert_eq!(recorded(&output, &NEW_TEXTS).publish(), Ok(()));
    assert_new_set(root.path(), "045-x");
    assert_eq!(root.names(), ["045-x.chapters.txt", "045-x.mp4", "045-x.srt"]);

    let folder = root.path().join("06-y");
    assert_eq!(
        recorded(&folder.join("045-x.mp4"), &NEW_TEXTS).publish(),
        Ok(())
    );
    assert_new_set(&folder, "045-x");
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 3);
}

#[test]
fn no_old_captions_stay_beside_a_new_video() {
    let root = TestRoot::new();
    fs::write(root.path().join("045-x.mp4"), "old video").unwrap();
    fs::create_dir(root.path().join("045-x.srt")).unwrap();
    fs::write(root.path().join("045-x.srt").join("inner"), "kept").unwrap();
    fs::write(root.path().join("045-x.chapters.txt"), "old chapters").unwrap();

    let error = recorded(&root.path().join("045-x.mp4"), &NEW_TEXTS)
        .publish()
        .unwrap_err();

    assert!(
        error.starts_with("the video is new, but 045-x.srt could not be written: "),
        "{error}"
    );
    assert_eq!(text(&root.path().join("045-x.mp4")), "new video");
    assert_eq!(text(&root.path().join("045-x.chapters.txt")), "new chapters");
    assert_eq!(text(&root.path().join("045-x.srt").join("inner")), "kept");
    assert_eq!(root.names(), ["045-x.chapters.txt", "045-x.mp4", "045-x.srt"]);
}

#[test]
fn a_video_that_cannot_be_replaced_is_kept_with_its_texts() {
    let root = TestRoot::new();
    fs::create_dir(root.path().join("045-x.mp4")).unwrap();
    fs::write(root.path().join("045-x.mp4").join("inner"), "held").unwrap();
    fs::write(root.path().join("045-x.srt"), "old srt").unwrap();
    fs::write(root.path().join("045-x.chapters.txt"), "old chapters").unwrap();

    let error = recorded(&root.path().join("045-x.mp4"), &NEW_TEXTS)
        .publish()
        .unwrap_err();

    assert!(error.contains("cannot replace 045-x.mp4"), "{error}");
    assert!(error.contains("045-x.new.mp4"), "{error}");
    assert_new_set(root.path(), "045-x.new");
    assert_eq!(text(&root.path().join("045-x.srt")), "old srt");
    assert_eq!(text(&root.path().join("045-x.chapters.txt")), "old chapters");
    assert_eq!(
        root.names(),
        [
            "045-x.chapters.txt",
            "045-x.mp4",
            "045-x.new.chapters.txt",
            "045-x.new.mp4",
            "045-x.new.srt",
            "045-x.srt",
        ]
    );
}

#[test]
fn a_video_kept_under_its_stage_name_keeps_its_texts() {
    let root = TestRoot::new();
    // `<stem>.mp4` is a name the system takes, `<stem>.new.mp4` is one character too long.
    let output = root.path().join(format!("{}.mp4", "a".repeat(248)));
    fs::create_dir(&output).unwrap();
    fs::write(output.join("inner"), "held").unwrap();

    let error = recorded(&output, &NEW_TEXTS).publish().unwrap_err();

    assert!(error.contains(".pleochroma-stage-"), "{error}");
    let kept = root
        .names()
        .into_iter()
        .find(|name| Path::new(name).extension().is_some_and(|ending| ending == "part"))
        .map(|name| root.path().join(name))
        .unwrap();
    assert_eq!(text(&kept), "new video");
    assert_eq!(text(&kept.with_extension("srt")), "new srt");
    assert_eq!(text(&kept.with_extension("chapters.txt")), "new chapters");
}

#[test]
fn an_abandoned_recording_leaves_nothing() {
    let root = TestRoot::new();
    let output = root.path().join("045-x.mp4");

    drop(recorded(&output, &NEW_TEXTS));
    assert_eq!(root.names(), [] as [String; 0]);

    let never_written = RecordingStage::beside(&output).unwrap();
    fs::remove_file(never_written.path()).unwrap();
    drop(never_written);
    assert_eq!(root.names(), [] as [String; 0]);

    let file = root.path().join("plain");
    fs::write(&file, "a file").unwrap();
    let error = RecordingStage::beside(&file.join("045-x.mp4"))
        .err()
        .unwrap();
    assert!(
        error.starts_with("cannot reserve a file for 045-x.mp4: "),
        "{error}"
    );
}

#[test]
fn only_old_leftovers_of_a_killed_recorder_are_removed() {
    let stage = ".pleochroma-stage-12-34-5";
    for (name, expected) in [
        (format!("{stage}.part.part"), true),
        (format!("{stage}.srt"), true),
        (format!("{stage}.chapters.txt"), true),
        (format!("{stage}.part"), false),
        ("045-x.mp4.part".to_owned(), false),
        (".pleochroma-stage-notes.srt".to_owned(), false),
        ("045-x.srt".to_owned(), false),
    ] {
        assert_eq!(is_leftover(&name), expected, "{name}");
    }

    let root = TestRoot::new();
    let half = root.path().join(format!("{stage}.part.part"));
    fs::write(&half, "half a video").unwrap();
    fs::write(root.path().join("045-x.mp4.part"), "another").unwrap();
    fs::create_dir(root.path().join(format!("{stage}.srt"))).unwrap();
    let all = root.names();
    let modified = fs::metadata(&half).unwrap().modified().unwrap();
    let hours = |count: u64| modified + Duration::from_secs(count * 60 * 60);

    drop_abandoned_leftovers(root.path(), hours(23));
    assert_eq!(root.names(), all);

    drop_abandoned_leftovers(root.path(), hours(25));
    assert!(!half.exists());
    assert_eq!(root.names().len(), all.len() - 1);
}
