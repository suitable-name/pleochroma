//! What a Save does to the design's library entry.

use super::{
    super::{catalogue::CatalogueWriteBack, save_finish::apply_native_receipt},
    queue_tests::{capture, catalogue_design},
};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

#[test]
fn overlapping_first_saves_share_one_catalogue_row_and_late_save_as_leaves_its_url_alone() {
    let folder = tempfile::tempdir().expect("temporary directory");
    let directory = folder.path();
    let db_path = directory.join("vault.sqlite");
    let db = Arc::new(Mutex::new(
        Database::new(Some(db_path.to_str().expect("UTF-8 path"))).expect("temporary database"),
    ));

    let mut editor = catalogue_design();
    let first = capture(&mut editor, &directory.join("first.psdd"), &db);
    let late_path = directory.join("late.psdd");
    let late = capture(&mut editor, &late_path, &db);
    let newest_path = directory.join("newest.psdd");
    let newest = capture(&mut editor, &newest_path, &db);
    let first = first
        .run()
        .expect("first disk receipt")
        .expect("first writer");
    let (own, created) = first
        .catalogue
        .expect("first write-back")
        .expect("inserted");
    assert!(matches!(created, CatalogueWriteBack::NewRow));

    let newest = newest
        .run()
        .expect("newest disk receipt")
        .expect("newest writer");
    let (updated, change) = newest
        .catalogue
        .expect("newest write-back")
        .expect("updated");
    assert!(matches!(change, CatalogueWriteBack::UpdatedExisting));
    assert_eq!(updated, own);
    assert!(newest_path.is_file());

    let late = late.run().expect("late disk receipt").expect("late writer");
    assert!(
        late.catalogue.is_none(),
        "late Save As must not roll the catalog URL back"
    );
    assert!(
        late_path.is_file(),
        "its independent disk destination remains valid"
    );

    // A different epoch with the same base name cannot adopt the first design's id.
    let mut other = catalogue_design();
    let collision_path = directory.join("another-directory").join("newest.psdd");
    let collision = capture(&mut other, &collision_path, &db)
        .run()
        .expect("collision disk receipt")
        .expect("collision writer");
    assert!(matches!(
        collision.catalogue,
        Some(Ok((_, CatalogueWriteBack::UrlCollision { .. })))
    ));
    assert!(collision_path.is_file());
    let other = capture(&mut other, &directory.join("other.psdd"), &db)
        .run()
        .expect("other disk receipt")
        .expect("other writer");
    let (other_id, created) = other
        .catalogue
        .expect("other write-back")
        .expect("other inserted");
    assert_ne!(other_id, own);
    assert!(matches!(created, CatalogueWriteBack::NewRow));

    {
        let conn = db.lock().expect("read database");
        assert_eq!(
            conn.local_entry_id_for_file_name("newest.asc")
                .expect("check current row"),
            Some(own)
        );
        assert_eq!(
            conn.local_entry_id_for_file_name("late.asc")
                .expect("check old URL"),
            None
        );
    }
}

/// A catalogue write-back that fails after staging leaves the row, its extras and the caches
/// exactly as they were, and the retry then updates them once, so the row and the files never
/// disagree.
#[test]
fn catalogue_failure_after_staging_leaves_the_row_and_caches_whole_then_retry_updates_once() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
    let mut editor = catalogue_design();
    let original = directory.path().join("original.psdd");
    let destination = directory.path().join("moved.psdd");
    let mut first = capture(&mut editor, &original, &db).run().unwrap().unwrap();
    let id = first.catalogue.as_ref().unwrap().as_ref().unwrap().0;
    assert!(apply_native_receipt(&mut editor, &mut first));
    let before = {
        let guard = db.lock().unwrap();
        let revision = guard.entry_updated_at(id).unwrap();
        assert!(
            guard
                .save_preview_images(id, Some(&[1, 2, 3]), None, 1, "initial", revision)
                .unwrap()
        );
        guard.add_tag_to_entry(id, "Keep").unwrap();
        guard.get_diagram_full(id).unwrap().unwrap()
    };
    let other = rusqlite::Connection::open(&path).unwrap();
    other
        .execute_batch(
            "CREATE TRIGGER reject_cache_delete BEFORE DELETE ON diagram_previews
         BEGIN SELECT RAISE(ABORT, 'forced failure'); END;",
        )
        .unwrap();
    let binding = crate::gui::editor::native_io::CatalogueSource::capture(&db.lock().unwrap(), id)
        .unwrap()
        .unwrap();
    editor
        .document_epoch()
        .seed_catalogue_source(binding, Some(editor.content_revision()));
    let failed = capture(&mut editor, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    let failure = failed.catalogue.unwrap().unwrap_err();
    assert!(
        failure.contains("diagram_previews"),
        "the injected cache failure was reached: {failure}"
    );
    assert!(destination.is_file(), "the disk save succeeded");
    {
        let guard = db.lock().unwrap();
        let after = guard.get_diagram_full(id).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(after).unwrap(),
            serde_json::to_value(before).unwrap()
        );
        assert_eq!(guard.tags_for_entry(id).unwrap()[0].name, "Keep");
        assert!(guard.get_preview_images(id).unwrap().front.is_some());
        assert_eq!(guard.get_total_count().unwrap(), 1);
    }
    other
        .execute_batch("DROP TRIGGER reject_cache_delete")
        .unwrap();
    let success = capture(&mut editor, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    assert_eq!(success.catalogue.unwrap().unwrap().0, id);
    let repeat = capture(&mut editor, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    assert_eq!(repeat.catalogue.unwrap().unwrap().0, id);
    let guard = db.lock().unwrap();
    let saved = guard.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(saved.url, "local://moved.asc");
    assert_eq!(guard.get_total_count().unwrap(), 1);
    assert_eq!(guard.tags_for_entry(id).unwrap()[0].name, "Keep");
    assert!(guard.get_preview_images(id).unwrap().front.is_none());
    drop(guard);
}

/// An ordinary Save of a recovered design writes its own file and leaves the catalogue row, with
/// the attached design bytes and the URL, exactly as it was. Fails if the
/// `recovery_notice.is_none()` guard in `NativeWriteJob::run` is removed: the write-back would
/// then rename the row to the new file.
#[test]
fn saving_a_recovered_design_leaves_the_catalogue_row_untouched() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).expect("vault")));
    let mut editor = catalogue_design();
    let mut first = capture(&mut editor, &directory.path().join("original.psdd"), &db)
        .run()
        .expect("first disk receipt")
        .expect("first writer");
    let id = first
        .catalogue
        .as_ref()
        .expect("write-back")
        .as_ref()
        .expect("inserted")
        .0;
    assert!(apply_native_receipt(&mut editor, &mut first));
    let row_of = |db: &Arc<Mutex<Database>>| {
        let guard = db.lock().expect("read vault");
        let row = guard
            .get_diagram_full(id)
            .expect("row reads")
            .expect("row exists");
        (
            serde_json::to_value(row).expect("row as json"),
            guard.get_total_count().expect("count"),
        )
    };
    let before = row_of(&db);

    // The header a recovered schedule carries, in the spelling the files have.
    editor.design.meta.headers.insert(
        0,
        concat!("RECOVERED CATA", "LOGUE SCHEDULE -- test").to_owned(),
    );
    editor.mark_metadata_edited();
    let recovered = directory.path().join("recovered.psdd");
    let outcome = capture(&mut editor, &recovered, &db)
        .run()
        .expect("recovered disk receipt")
        .expect("recovered writer");
    assert!(recovered.is_file(), "the disk save succeeded");
    assert!(
        outcome.recovery_notice.is_some(),
        "the save knows the design is recovered"
    );
    assert!(
        outcome.catalogue.is_none(),
        "no catalog write-back for a recovered design"
    );
    assert_eq!(
        row_of(&db),
        before,
        "the row and its attached bytes are untouched"
    );
    assert_eq!(
        db.lock()
            .expect("read vault")
            .local_entry_id_for_file_name("recovered.asc")
            .expect("lookup"),
        None
    );
}

/// After this window marks the row for the planner, a Save of the unchanged design is accepted,
/// and the revision a result was started from before both still holds. Fails when the Save
/// compares the loaded row only, or does not record that it rewrote the same design.
#[test]
fn an_own_write_and_a_save_of_the_unchanged_design_keep_the_started_revision() {
    use crate::gui::library::own_writes;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).unwrap()));
    let destination = directory.path().join("original.psdd");
    let mut original = catalogue_design();
    let first = capture(&mut original, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    let id = first.catalogue.unwrap().unwrap().0;
    let mut editor = catalogue_design();
    // The design opened from that row keeps the row's design id; a fresh id would make the
    // Save another design under the same file name.
    editor.file_extras.metadata.id = original.design_uuid().to_string();
    let revision = editor.content_revision();
    let binding = crate::gui::editor::native_io::CatalogueSource::capture(&db.lock().unwrap(), id)
        .unwrap()
        .unwrap();
    editor.source_entry_id = Some(id);
    editor
        .document_epoch()
        .seed_catalogue_source(binding, Some(revision));
    let started = crate::gui::editor::native_io::saved_catalogue_source(&editor).unwrap();
    {
        let db = db.lock().unwrap();
        own_writes::keeping_design(&db, &[id], || db.set_planner_excluded(id, true)).unwrap();
    }
    let save = capture(&mut editor, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    assert!(save.catalogue.unwrap().is_ok());
    assert!(started.current_row(&db.lock().unwrap()).unwrap().is_some());
}

#[test]
fn local_load_seeds_the_clean_scene_and_a_concurrent_row_edit_refuses_catalogue_save() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vault.sqlite");
    let db = Arc::new(Mutex::new(Database::new(path.to_str()).unwrap()));
    let mut original = catalogue_design();
    let first = capture(&mut original, &directory.path().join("original.psdd"), &db)
        .run()
        .unwrap()
        .unwrap();
    let id = first.catalogue.unwrap().unwrap().0;
    let mut editor = catalogue_design();
    let revision = editor.content_revision();
    let binding = crate::gui::editor::native_io::CatalogueSource::capture(&db.lock().unwrap(), id)
        .unwrap()
        .unwrap();
    editor.source_entry_id = Some(id);
    editor
        .document_epoch()
        .seed_catalogue_source(binding, Some(revision));
    assert_eq!(
        editor
            .document_epoch()
            .measurable_catalogue_entry(revision)
            .unwrap()
            .row
            .id,
        id
    );
    db.lock()
        .unwrap()
        .rename_diagram_entry(id, "Edited elsewhere")
        .unwrap();
    let destination = directory.path().join("stale.psdd");
    let save = capture(&mut editor, &destination, &db)
        .run()
        .unwrap()
        .unwrap();
    assert!(destination.is_file());
    let error = save.catalogue.unwrap().unwrap_err();
    assert_eq!(
        error,
        "The design in the library was changed elsewhere. Load it again before saving to the \
         library"
    );
    let guard = db.lock().unwrap();
    let row = guard.get_diagram_full(id).unwrap().unwrap();
    assert_eq!(row.title, "Edited elsewhere");
    assert_eq!(guard.get_total_count().unwrap(), 1);
}
