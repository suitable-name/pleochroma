use super::queue_tests::{capture, catalogue_design};
use super::{
    super::{
        save_finish::apply_native_receipt,
        save_worker::{SaveDestination, cover_if_durable},
    },
    known_save_target,
};
use crate::{gui::editor::state::EditorState, publish::{FinalTarget, stage_bytes}};
use pleochroma_cut_core::native::design_from_str;
use pleochroma_net::atomic_write::refuse_hard_links_in;
use pleochroma_vault::db::sqlite::Database;
use std::{fs, sync::{Arc, Mutex}};

#[test]
fn a_first_save_to_a_drive_without_hard_links_marks_the_design_saved() {
    let directory = tempfile::tempdir().expect("folder");
    let links = refuse_hard_links_in(directory.path());
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let mut editor = catalogue_design();
    editor.mark_metadata_edited();
    let path = directory.path().join("new.psdd");
    let mut job = capture(&mut editor, &path, &db);
    job.destination = SaveDestination::Approved(
        FinalTarget::observe(path.clone(), true).expect("observe"),
    );
    let mut receipt = job.run().expect("the save").expect("a receipt");
    assert!(apply_native_receipt(&mut editor, &mut receipt));
    assert!(!editor.is_dirty());
    assert_eq!(known_save_target(&editor), Some(path.clone()));
    design_from_str(&fs::read_to_string(&path).expect("read design")).expect("opens");
    assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 1);
    assert_eq!(links.refused(), 1);
}

#[test]
fn a_design_is_saved_exported_and_snapshotted_where_hard_links_are_refused() {
    let directory = tempfile::tempdir().expect("save directory");
    let target = directory.path().join("a.psdd");
    let links = refuse_hard_links_in(directory.path());
    let db = Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")));
    let mut editor = EditorState::fresh();
    let mut job = capture(&mut editor, &target, &db);
    let design_text = job.prepared.design_text.clone();
    job.destination = SaveDestination::Approved(
        FinalTarget::observe(target.clone(), true).expect("observe the absent design"),
    );
    assert!(job.run().expect("save the design").is_some());
    assert_eq!(fs::read_to_string(&target).expect("read design"), design_text);
    assert!(links.refused() > 0);
    assert_eq!(fs::read_dir(directory.path()).expect("list outputs").count(), 1);
}

#[test]
fn a_snapshot_ends_with_the_save_that_reached_the_disk() {
    for durable in [true, false] {
        let directory = tempfile::tempdir().expect("save directory");
        let editor = catalogue_design();
        let epoch = editor.document_epoch();
        let revision = editor.content_revision();
        let recovery = epoch
            .snapshot(directory.path(), editor.design_uuid(), None, revision, None)
            .expect("queue autosave");
        recovery
            .publish(recovery.stage("recovery contents").expect("stage recovery"))
            .expect("publish recovery");
        let target = directory.path().join("saved.psdd");
        let stage = stage_bytes(&target, b"design contents").expect("stage design");
        let stage = if durable { stage } else { stage.unsynced() };
        let published = stage.replace(&target).expect("publish design");

        assert_eq!(published.is_durable(), durable);
        cover_if_durable(epoch, &published, revision);
        assert_eq!(recovery.path().exists(), !durable);
    }
}
