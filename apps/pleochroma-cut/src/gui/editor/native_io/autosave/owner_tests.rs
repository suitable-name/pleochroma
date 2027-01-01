//! Who owns a recovery file: a start offers and deletes only those of ended instances, and a
//! snapshot that vanished is written again.

use super::{newest_abandoned, recovery_tests::recovery};
use crate::{
    gui::editor::{
        native_io::recovery::{RecoveryFile, Removal},
        state::EditorState,
    },
    live_marker::LiveMarker,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

/// Publishes the snapshot of the design's revision and ends the write.
fn publish(editor: &EditorState, folder: &Path) -> PathBuf {
    let write = recovery(editor, folder);
    write
        .publish(write.stage("text").expect("stage"))
        .expect("publish");
    write.path().to_path_buf()
}

fn offered(folder: &Path) -> Option<PathBuf> {
    newest_abandoned(folder).map(|file| file.path().to_path_buf())
}

fn marker_file(editor: &EditorState, folder: &Path) -> PathBuf {
    let id = editor.document_epoch().id();
    folder.join(format!(".pleochroma-live-{id}.lock"))
}

fn entries(folder: &Path) -> usize {
    fs::read_dir(folder).expect("list").count()
}

#[test]
fn a_snapshot_of_a_running_instance_is_not_offered() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    assert_eq!(offered(&dir.join("missing")), None);
    assert_eq!(offered(dir), None);

    let a = EditorState::fresh();
    let a_path = publish(&a, dir);
    assert_eq!(offered(dir), None, "the owner runs");

    let b = EditorState::fresh();
    let b_path = publish(&b, dir);
    drop(b);
    fs::File::options()
        .write(true)
        .open(&b_path)
        .and_then(|file| file.set_modified(SystemTime::now() - Duration::from_secs(60)))
        .expect("an older time");
    assert_eq!(offered(dir), Some(b_path));

    drop(a);
    assert_eq!(offered(dir), Some(a_path));

    let legacy_folder = tempfile::tempdir().expect("folder");
    let legacy = legacy_folder.path().join("untitled.autosave.psdd");
    fs::write(&legacy, "text").expect("a name without an id");
    assert_eq!(offered(legacy_folder.path()), Some(legacy));

    let other = tempfile::tempdir().expect("folder");
    fs::create_dir(other.path().join("x.autosave.psdd")).expect("a folder");
    assert_eq!(offered(other.path()), None);
}

#[test]
fn a_snapshot_in_use_again_is_not_deleted() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let editor = EditorState::fresh();
    let path = publish(&editor, dir);
    let id = editor.document_epoch().id().to_owned();
    drop(editor);

    let file = RecoveryFile::observe(path.clone()).expect("observe");
    let marker = LiveMarker::hold(dir, &id).expect("another instance takes it over");
    assert_eq!(file.remove_abandoned(), Removal::InUse);
    assert!(path.exists());
    drop(marker);
    assert_eq!(file.remove_abandoned(), Removal::Gone);
    assert!(!path.exists());

    let legacy = dir.join("untitled.autosave.psdd");
    for deleted_before in [false, true] {
        fs::write(&legacy, "text").expect("write");
        let file = RecoveryFile::observe(legacy.clone()).expect("observe");
        if deleted_before {
            fs::remove_file(&legacy).expect("delete");
        }
        assert_eq!(file.remove_abandoned(), Removal::Gone);
        assert!(!legacy.exists());
    }
}

#[test]
fn a_vanished_snapshot_is_written_again() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let editor = EditorState::fresh();
    let epoch = Arc::clone(editor.document_epoch());
    let path = publish(&editor, dir);
    let take = || {
        epoch.snapshot(
            dir,
            editor.design_uuid(),
            Some("same.stem.asc"),
            editor.content_revision(),
            None,
        )
    };
    assert!(take().is_none(), "this revision is on disk");
    assert!(!epoch.forget_vanished());
    fs::remove_file(&path).expect("delete");
    assert!(epoch.forget_vanished());
    assert!(!epoch.forget_vanished());
    let again = take().expect("the revision is written again");
    again
        .publish(again.stage("text").expect("stage"))
        .expect("publish");
    assert!(path.is_file());
    drop(again);

    let other = dir.join("replacement");
    fs::write(&other, "another file").expect("write");
    fs::rename(&other, &path).expect("replace");
    assert!(!epoch.forget_vanished());

    assert!(!EditorState::fresh().document_epoch().forget_vanished());
}

#[test]
fn the_marker_lives_as_long_as_the_snapshot() {
    // The marker is there before the file and goes after it.
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let mut editor = EditorState::fresh();
    let first = editor.content_revision();
    publish(&editor, dir);
    let id = editor.document_epoch().id().to_owned();
    assert!(marker_file(&editor, dir).exists());
    assert!(LiveMarker::is_held(dir, &id));
    editor.mark_metadata_edited();
    publish(&editor, dir);
    assert!(LiveMarker::is_held(dir, &id));
    editor.document_epoch().cover(first);
    assert!(LiveMarker::is_held(dir, &id));
    editor.document_epoch().cover(editor.content_revision());
    assert_eq!(entries(dir), 0);

    // A write that is covered while it is on its way.
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let mut editor = EditorState::fresh();
    publish(&editor, dir);
    editor.mark_metadata_edited();
    let late = recovery(&editor, dir);
    let stage = late.stage("late").expect("stage");
    editor.document_epoch().cover(editor.content_revision());
    assert!(marker_file(&editor, dir).exists());
    late.publish(stage).expect("a covered write is harmless");
    assert!(!late.path().exists());
    drop(late);
    assert_eq!(entries(dir), 0);

    // A write that cannot be published.
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let editor = EditorState::fresh();
    let write = recovery(&editor, dir);
    let stage = write.stage("text").expect("stage");
    fs::write(write.path(), "other file").expect("occupy");
    assert!(write.publish(stage).is_err());
    drop(write);
    assert!(!marker_file(&editor, dir).exists());
    assert_eq!(entries(dir), 1);
}

#[test]
fn a_folder_that_refuses_the_marker_still_gets_the_snapshot() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let editor = EditorState::fresh();
    fs::create_dir(marker_file(&editor, dir)).expect("a folder under the marker's name");
    let path = publish(&editor, dir);
    assert!(path.is_file());
}
