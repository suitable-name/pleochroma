//! A recovery snapshot ends with its unsaved work: a clean design, a replaced document, the end
//! of the program, and a recovered file that was saved.

use super::{newest_abandoned, recovery_tests::recovery};
use crate::{
    gui::{
        editor::{
            native_io::{
                end_recovery_for_close, remember_editor_state,
                recovery::adopt_leftover,
                recovery_cleanup::{self, Duties, Duty},
            },
            state::EditorState,
        },
        window_local::release_all,
    },
    harness_support::refuse_next_thread,
    live_marker::LiveMarker,
};
use std::{
    cell::RefCell,
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

/// Publishes the snapshot of the design's revision and ends the write.
fn publish(editor: &EditorState, folder: &Path) -> PathBuf {
    let write = recovery(editor, folder);
    write
        .publish(write.stage("text").expect("stage"))
        .expect("publish");
    write.path().to_path_buf()
}

/// The snapshot of an instance that has ended, and its epoch id.
fn leftover(folder: &Path) -> (PathBuf, String) {
    let editor = EditorState::fresh();
    let path = publish(&editor, folder);
    let id = editor.document_epoch().id().to_owned();
    (path, id)
}

fn entries(folder: &Path) -> usize {
    fs::read_dir(folder).expect("list").count()
}

/// The entries of `folder` without the markers of running owners.
fn files(folder: &Path) -> usize {
    fs::read_dir(folder)
        .expect("list")
        .flatten()
        .filter(|entry| entry.path().extension().is_none_or(|end| end != "lock"))
        .count()
}

#[test]
fn a_snapshot_goes_when_the_design_is_back_at_its_saved_state() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let mut editor = EditorState::fresh();
    publish(&editor, dir);
    editor.mark_metadata_edited();
    let duties = Duties::default();
    duties.push(Duty::Covered(
        Arc::clone(editor.document_epoch()),
        editor.content_revision(),
    ));
    recovery_cleanup::run_due(&duties);
    assert_eq!(entries(dir), 0);
    assert!(!duties.waits());

    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let mut editor = EditorState::fresh();
    let first = editor.content_revision();
    publish(&editor, dir);
    editor.mark_metadata_edited();
    let newer = publish(&editor, dir);
    duties.push(Duty::Covered(Arc::clone(editor.document_epoch()), first));
    recovery_cleanup::run_due(&duties);
    assert!(newer.exists(), "newer unsaved work keeps its file");
}

#[test]
fn a_replaced_document_takes_its_snapshot_along() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let mut editor = EditorState::fresh();
    let first = publish(&editor, dir);
    editor.mark_metadata_edited();
    let late = recovery(&editor, dir);
    let stage = late.stage("late").expect("stage");

    let fault = refuse_next_thread("recovery-cleanup");
    editor.replace_wholesale(EditorState::fresh());
    assert!(fault.reached());
    assert!(first.exists(), "the refused removal waits");
    recovery_cleanup::run_waiting(None);
    assert!(!first.exists());

    late.publish(stage).expect("a late write is harmless");
    assert!(!late.path().exists());
    drop(late);
    assert_eq!(entries(dir), 0);
    release_all();
}

#[test]
fn a_recovered_file_goes_with_the_first_save_and_only_from_the_recovery_folder() {
    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let (path, _) = leftover(dir);
    let editor = EditorState::fresh();
    let adopted = adopt_leftover(&path, dir).expect("a leftover of an ended instance");
    editor
        .document_epoch()
        .adopt(adopted, editor.content_revision());
    assert!(newest_abandoned(dir).is_none(), "not offered while adopted");
    editor.document_epoch().cover(editor.content_revision());
    assert_eq!(entries(dir), 0);

    let (path, id) = leftover(dir);
    let elsewhere = tempfile::tempdir().expect("folder");
    let copy = elsewhere.path().join(path.file_name().expect("a name"));
    fs::copy(&path, &copy).expect("copy");
    assert!(adopt_leftover(&copy, dir).is_none(), "outside the folder");
    let owner = LiveMarker::hold(dir, &id).expect("the owner runs");
    assert!(adopt_leftover(&path, dir).is_none());
    drop(owner);
    let legacy = dir.join("untitled.autosave.psdd");
    fs::write(&legacy, "text").expect("a name without an id");
    assert!(adopt_leftover(&legacy, dir).is_some());
    assert!(adopt_leftover(&dir.join("gone.autosave.psdd"), dir).is_none());

    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let (path, _) = leftover(dir);
    let mut editor = EditorState::fresh();
    let adopted = adopt_leftover(&path, dir).expect("adopt");
    editor
        .document_epoch()
        .adopt(adopted, editor.content_revision());
    editor.mark_metadata_edited();
    let newer = publish(&editor, dir);
    assert!(newer.exists() && !path.exists());
    assert_eq!(files(dir), 1);

    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let (path, _) = leftover(dir);
    drop(adopt_leftover(&path, dir).expect("adopt"));
    assert_eq!(
        newest_abandoned(dir).map(|file| file.path().to_path_buf()),
        Some(path)
    );
}

#[test]
fn the_end_of_the_program_takes_the_open_designs_snapshot() {
    // Without a live editor there is nothing to do.
    end_recovery_for_close();

    let folder = tempfile::tempdir().expect("folder");
    let dir = folder.path();
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    remember_editor_state(&state);
    publish(&state.borrow(), dir);
    end_recovery_for_close();
    assert_eq!(entries(dir), 0);

    let other = EditorState::fresh();
    publish(&other, dir);
    let fault = refuse_next_thread("recovery-cleanup");
    recovery_cleanup::document_ended(other.document_epoch());
    assert!(fault.reached());
    end_recovery_for_close();
    assert_eq!(entries(dir), 0);
    release_all();
}
