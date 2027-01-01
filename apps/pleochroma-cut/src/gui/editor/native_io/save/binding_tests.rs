//! Which library entry a design opened from its file belongs to.

use super::{
    super::{
        catalogue::{
            CatalogueResult, CatalogueSource, CatalogueWriteBack, SavedFiles, own_entry_of,
            own_row, prepare_catalogue, same_capture, saved_catalogue_source,
        },
        save_helpers::design_file_text,
    },
    queue_tests::{capture, catalogue_design},
};
use crate::gui::{
    editor::state::{DesignFileExtras, EditorState},
    library::{own_writes, row_write},
};
use pleochroma_cut_core::native::{DesignExtras, design_from_str};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{ImportedAsc, LOCAL_SOURCE_ID, supplied_fields},
    model::entry::FullDiagramRecord,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
};

type Library = Arc<Mutex<Database>>;

/// A library in a file of `dir`: a write-back needs one.
fn library(dir: &Path) -> Library {
    let path = dir.join("vault.sqlite");
    Arc::new(Mutex::new(
        Database::new(path.to_str()).expect("temporary library"),
    ))
}

fn lock(db: &Library) -> MutexGuard<'_, Database> {
    db.lock().expect("vault")
}

/// A folder with its library and `ring.psdd`, saved once; `id` is the entry of that Save.
struct Saved {
    dir: tempfile::TempDir,
    db: Library,
    path: PathBuf,
    id: i64,
}

fn saved_ring() -> Saved {
    let dir = tempfile::tempdir().expect("folder");
    let db = library(dir.path());
    let path = dir.path().join("ring.psdd");
    let mut first = catalogue_design();
    let saved = capture(&mut first, &path, &db)
        .run()
        .expect("disk receipt")
        .expect("writer");
    let id = saved.catalogue.expect("write-back").expect("inserted").0;
    Saved { dir, db, path, id }
}

/// The state Open builds for `path`: the file's design, `[meta]` and attachments, no library
/// entry.
fn reopen(path: &Path) -> EditorState {
    let loaded = design_from_str(&fs::read_to_string(path).expect("read")).expect("parse");
    let mut editor = EditorState::fresh();
    editor.design = loaded.design;
    editor.file_extras = DesignFileExtras::new(loaded.metadata, loaded.attachments)
        .with_design_uuid_assigned_for_file(path);
    editor
}

/// What a Save of `state` to `path` would tell the library.
fn save_to_library(
    state: &mut EditorState,
    path: &Path,
    db: &Library,
) -> Option<CatalogueResult> {
    capture(state, path, db)
        .run()
        .expect("disk receipt")
        .expect("writer")
        .catalogue
}

fn edit_header(state: &mut EditorState, text: &str) {
    if state.design.meta.headers.is_empty() {
        state.design.meta.headers.push(text.to_owned());
    } else {
        state.design.meta.headers[0] = text.to_owned();
    }
    state.mark_metadata_edited();
}

fn entry(db: &Library, id: i64) -> FullDiagramRecord {
    lock(db).get_diagram_full(id).expect("read").expect("entry")
}

fn design_attachment_text(record: &FullDiagramRecord) -> String {
    let file = record
        .attached_files
        .iter()
        .find(|file| file.name == "ring.psdd")
        .expect("the design file");
    String::from_utf8(file.content.clone()).expect("text")
}

fn digest_of(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The catalogue rows a Save of `state` as `ring.psdd` builds.
fn parsed_ring(state: &mut EditorState, db: &Library) -> ImportedAsc {
    let job = capture(state, Path::new("ring.psdd"), db);
    prepare_catalogue(&SavedFiles {
        asc_filename: "ring.asc",
        asc_text: &job.prepared.asc.asc_text,
        design_filename: "ring.psdd",
        design_text: &job.prepared.design_text,
    })
    .expect("catalog rows")
}

fn store(db: &Library, parsed: &ImportedAsc) -> i64 {
    lock(db)
        .save_design_with_extras(
            &parsed.entry,
            &parsed.detail,
            &parsed.extras,
            supplied_fields(&parsed.entry, &parsed.detail),
            LOCAL_SOURCE_ID,
        )
        .expect("stored")
}

fn set_design_bytes(parsed: &mut ImportedAsc, bytes: Vec<u8>) {
    let file = parsed
        .detail
        .attached_files
        .iter_mut()
        .find(|file| file.name == "ring.psdd")
        .expect("the design file");
    file.content = bytes;
}

#[test]
fn a_reopened_design_file_updates_its_own_entry() {
    let ring = saved_ring();
    let mut second = reopen(&ring.path);
    for text in ["Edited once", "Edited twice"] {
        edit_header(&mut second, text);
        let outcome = save_to_library(&mut second, &ring.path, &ring.db);
        assert!(
            matches!(
                outcome,
                Some(Ok((id, CatalogueWriteBack::UpdatedExisting))) if id == ring.id
            ),
            "{outcome:?}"
        );
    }
    assert_eq!(lock(&ring.db).get_total_count().expect("count"), 1);
    let record = entry(&ring.db, ring.id);
    let stored = design_from_str(&design_attachment_text(&record)).expect("parse");
    assert_eq!(stored.design.meta.headers[0], "Edited twice");
    assert_eq!(record.url, "local://ring.asc");
}

#[test]
fn another_design_under_the_same_name_is_still_refused() {
    let ring = saved_ring();
    let refused = |state: &mut EditorState, path: &Path| {
        let before = serde_json::to_value(entry(&ring.db, ring.id)).expect("json");
        let outcome = save_to_library(state, path, &ring.db);
        let owner = entry(&ring.db, ring.id).title;
        assert!(
            matches!(
                outcome,
                Some(Ok((id, CatalogueWriteBack::UrlCollision { ref title })))
                    if id == ring.id && *title == owner
            ),
            "{outcome:?}"
        );
        let after = serde_json::to_value(entry(&ring.db, ring.id)).expect("json");
        assert_eq!(after, before);
        assert_eq!(lock(&ring.db).get_total_count().expect("count"), 1);
    };
    refused(
        &mut catalogue_design(),
        &ring.dir.path().join("elsewhere").join("ring.psdd"),
    );
    rusqlite::Connection::open(ring.dir.path().join("vault.sqlite"))
        .expect("second connection")
        .execute("DELETE FROM attached_files WHERE name LIKE '%.psdd'", [])
        .expect("the design file is removed");
    refused(&mut reopen(&ring.path), &ring.path);
}

/// The entry `own_entry_of` adopts for `parsed` in a new library that holds `entries`, with the
/// ids the entries got.
fn adopted(
    mut parsed: ImportedAsc,
    mut entries: Vec<ImportedAsc>,
) -> (Option<i64>, Vec<i64>, String) {
    let dir = tempfile::tempdir().expect("folder");
    let db = library(dir.path());
    let ids = entries
        .iter_mut()
        .map(|stored| {
            stored.entry.title = "Kept".to_owned();
            store(&db, stored)
        })
        .collect();
    let guard = lock(&db);
    let writer = row_write::bind(&guard).expect("writer");
    let found = own_entry_of(&guard, &writer, &mut parsed).expect("looked");
    drop(guard);
    (found.map(|row| row.id), ids, parsed.entry.title)
}

#[test]
fn only_an_equal_id_makes_an_entry_the_designs_own() {
    let dir = tempfile::tempdir().expect("folder");
    let scratch = library(dir.path());
    let mut design = catalogue_design();
    let id = design.design_uuid().to_string();
    let parsed = |state: &mut EditorState| parsed_ring(state, &scratch);

    let mut nameless = parsed(&mut design);
    let text = design_file_text(&design.design, None, &DesignExtras::default(), false)
        .expect("design text");
    set_design_bytes(&mut nameless, text.into_bytes());
    assert_eq!(adopted(nameless, vec![parsed(&mut design)]).0, None);

    let mut foreign = parsed(&mut design);
    foreign.entry.url = "https://example.org/x".to_owned();
    assert_eq!(adopted(foreign, vec![parsed(&mut design)]).0, None);
    assert_eq!(adopted(parsed(&mut design), Vec::new()).0, None);

    let mut asc_only = parsed(&mut design);
    asc_only
        .detail
        .attached_files
        .retain(|file| file.name == "ring.asc");
    assert_eq!(adopted(parsed(&mut design), vec![asc_only]).0, None);

    let mut unreadable = parsed(&mut design);
    set_design_bytes(&mut unreadable, b"not a design".to_vec());
    assert_eq!(adopted(parsed(&mut design), vec![unreadable]).0, None);

    let another = parsed(&mut catalogue_design());
    assert_eq!(adopted(parsed(&mut design), vec![another]).0, None);

    let mut capitals = parsed(&mut design);
    let text = capitals
        .detail
        .attached_files
        .iter()
        .find(|file| file.name == "ring.psdd")
        .map(|file| String::from_utf8(file.content.clone()).expect("text"))
        .expect("the design file");
    set_design_bytes(
        &mut capitals,
        text.replace(&id, &id.to_uppercase()).into_bytes(),
    );
    let (found, ids, title) = adopted(parsed(&mut design), vec![capitals]);
    assert_eq!((found, title.as_str()), (Some(ids[0]), "Kept"));

    let mut numbered = parsed(&mut design);
    numbered.entry.url = "local://ring (2).asc".to_owned();
    let another = parsed(&mut catalogue_design());
    let (found, ids, title) = adopted(parsed(&mut design), vec![another, numbered]);
    assert_eq!((found, title.as_str()), (Some(ids[1]), "Kept"));

    let mut imported = parsed(&mut design);
    imported.entry.url = "local://ring.psdd".to_owned();
    let (found, ids, title) = adopted(parsed(&mut design), vec![imported]);
    assert_eq!((found, title.as_str()), (Some(ids[0]), "Kept"));

    let guard = lock(&scratch);
    let writer = row_write::bind(&guard).expect("writer");
    let own = own_row(&guard, &writer, 4711, &id).expect("looked");
    drop(guard);
    assert!(own.is_none());
}

#[test]
fn a_design_imported_from_its_design_file_keeps_its_one_entry() {
    let dir = tempfile::tempdir().expect("folder");
    let path = dir.path().join("ring.psdd");
    let throw_away = tempfile::tempdir().expect("folder");
    let scratch = library(throw_away.path());
    let mut first = catalogue_design();
    save_to_library(&mut first, &path, &scratch);
    let bytes = fs::read(&path).expect("read");
    // The row an import of that file leaves.
    let mut imported = parsed_ring(&mut first, &scratch);
    imported.entry.url = "local://ring.psdd".to_owned();
    imported
        .detail
        .attached_files
        .retain(|file| file.name == "ring.psdd");
    set_design_bytes(&mut imported, bytes.clone());

    let one = tempfile::tempdir().expect("folder");
    let db = library(one.path());
    let id = store(&db, &imported);
    let held = CatalogueSource::holding(&lock(&db), "ring.asc", &digest_of(&bytes))
        .expect("looked")
        .expect("held");
    assert_eq!(held.row.id, id);
    let other_design = parsed_ring(&mut catalogue_design(), &scratch);
    let two = tempfile::tempdir().expect("folder");
    let taken = library(two.path());
    let beside = store(&taken, &imported);
    let other = store(&taken, &other_design);
    let json = |id| serde_json::to_value(entry(&taken, id)).expect("json");
    let before = [json(beside), json(other)];
    let mut editor = reopen(&path);
    edit_header(&mut editor, "Edited once");
    let refused = save_to_library(&mut editor, &path, &taken);
    assert!(
        matches!(
            refused,
            Some(Ok((_, CatalogueWriteBack::UrlCollision { .. })))
        ),
        "{refused:?}"
    );
    assert_eq!(lock(&taken).get_total_count().expect("count"), 2);
    assert_eq!([json(beside), json(other)], before);

    fs::write(&path, &bytes).expect("the file as it was imported");
    let mut editor = reopen(&path);
    edit_header(&mut editor, "Edited once");
    let outcome = save_to_library(&mut editor, &path, &db);
    assert!(
        matches!(
            outcome,
            Some(Ok((found, CatalogueWriteBack::UpdatedExisting))) if found == id
        ),
        "{outcome:?}"
    );
    assert_eq!(lock(&db).get_total_count().expect("count"), 1);
    let record = entry(&db, id);
    assert_eq!(record.url, "local://ring.asc");
    let stored = design_from_str(&design_attachment_text(&record)).expect("parse");
    assert_eq!(stored.design.meta.headers[0], "Edited once");
}

#[test]
fn an_opened_file_is_bound_only_to_the_entry_that_holds_its_bytes() {
    let ring = saved_ring();
    let mut bytes = fs::read(&ring.path).expect("read");
    let digest = digest_of(&bytes);
    let held = |db: &Library, digest: &[u8; 32]| {
        CatalogueSource::holding(&lock(db), "ring.asc", digest)
            .expect("looked")
            .map(|source| source.row.id)
    };
    assert_eq!(held(&ring.db, &digest), Some(ring.id));
    bytes.push(b'\n');
    assert_eq!(held(&ring.db, &digest_of(&bytes)), None);
    bytes.pop();

    let one = CatalogueSource::capture(&lock(&ring.db), ring.id)
        .expect("looked")
        .expect("row");
    lock(&ring.db)
        .rename_diagram_entry(ring.id, "Renamed")
        .expect("rename");
    let other = CatalogueSource::capture(&lock(&ring.db), ring.id).expect("looked");
    assert_eq!(
        same_capture(&one, Some(one.clone())),
        Some(one.clone())
    );
    assert_eq!(same_capture(&one, other), None);
    assert_eq!(same_capture(&one, None), None);

    rusqlite::Connection::open(ring.dir.path().join("vault.sqlite"))
        .expect("second connection")
        .execute("DELETE FROM attached_files WHERE name LIKE '%.psdd'", [])
        .expect("the design file is removed");
    assert_eq!(held(&ring.db, &digest), None);
    let empty = tempfile::tempdir().expect("folder");
    assert_eq!(held(&library(empty.path()), &digest), None);

    let two = tempfile::tempdir().expect("folder");
    let db = library(two.path());
    store(&db, &parsed_ring(&mut catalogue_design(), &ring.db));
    let mut numbered = parsed_ring(&mut reopen(&ring.path), &ring.db);
    numbered.entry.url = "local://ring (2).asc".to_owned();
    set_design_bytes(&mut numbered, bytes);
    let second = store(&db, &numbered);
    assert_eq!(held(&db, &digest), Some(second));
}

#[test]
fn a_bound_document_takes_the_title_of_its_entry() {
    let ring = saved_ring();
    let digest = digest_of(&fs::read(&ring.path).expect("read"));
    let mut state = reopen(&ring.path);
    let revision = state.content_revision();
    let source = CatalogueSource::holding(&lock(&ring.db), "ring.asc", &digest)
        .expect("looked")
        .expect("held");

    assert!(state.bind_opened_entry(source.clone(), Some(revision)));
    assert_eq!(state.source_entry_id, Some(ring.id));
    assert!(saved_catalogue_source(&state).is_some());

    let mut numbered = reopen(&ring.path);
    numbered.source_entry_id = Some(3);
    let other_revision = numbered.content_revision();
    assert!(!numbered.bind_opened_entry(source.clone(), Some(other_revision)));
    assert_eq!(numbered.source_entry_id, Some(3));
    assert!(
        numbered
            .document_epoch()
            .catalogue_entry_in_step(other_revision, false)
            .is_none()
    );

    let mut placeholder = reopen(&ring.path);
    placeholder.used_placeholder = true;
    assert!(placeholder.bind_opened_entry(source, None));
    assert_eq!(placeholder.source_entry_id, Some(ring.id));
    assert!(
        placeholder
            .document_epoch()
            .measurable_catalogue_entry(placeholder.content_revision())
            .is_none()
    );

    {
        let db = lock(&ring.db);
        own_writes::keeping_design(&db, &[ring.id], || {
            db.rename_diagram_entry(ring.id, "Renamed")
        })
        .expect("rename");
    }
    let bound_id = state.source_entry_id;
    let mut job = capture(&mut state, &ring.path, &ring.db);
    job.source_entry_id = bound_id;
    let outcome = job.run().expect("disk receipt").expect("writer").catalogue;
    assert!(
        matches!(outcome, Some(Ok((_, CatalogueWriteBack::UpdatedExisting)))),
        "{outcome:?}"
    );
    let written = fs::read_to_string(&ring.path).expect("read");
    let loaded = design_from_str(&written).expect("parse");
    assert_eq!(loaded.metadata.title, "Renamed");
}

#[test]
fn a_binding_never_overtakes_a_save_that_has_begun() {
    let ring = saved_ring();
    let source = CatalogueSource::capture(&lock(&ring.db), ring.id)
        .expect("looked")
        .expect("row");

    let free = reopen(&ring.path);
    let seed = |state: &EditorState| {
        state
            .document_epoch()
            .seed_catalogue_source_if_unbound(source.clone(), None)
    };
    assert!(seed(&free));
    assert!(!seed(&free));

    let mut other = catalogue_design();
    let elsewhere = ring.dir.path().join("elsewhere").join("ring.psdd");
    let collision = save_to_library(&mut other, &elsewhere, &ring.db);
    assert!(
        matches!(
            collision,
            Some(Ok((_, CatalogueWriteBack::UrlCollision { .. })))
        ),
        "{collision:?}"
    );
    assert!(!seed(&other));
    let new_row = save_to_library(&mut other, &ring.dir.path().join("other.psdd"), &ring.db);
    assert!(
        matches!(
            new_row,
            Some(Ok((n, CatalogueWriteBack::NewRow))) if n != ring.id
        ),
        "{new_row:?}"
    );
}
