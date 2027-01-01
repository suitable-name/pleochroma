//! Which library row a Save, an autosave and an export may take data from.

use super::{
    super::{
        catalogue::{CatalogueSource, CatalogueWriteBack, DesignRow, design_row},
        design_meta::{RowLook, read_design_row, read_design_row_with, read_row},
        save_helpers::source_stamp_for,
        save_worker::{NativeWriteJob, PreparedNativeSave, SaveDestination},
    },
    SavePrepInput, WriteRequest, prepare_native_save,
    queue_tests::{capture, catalogue_design},
};
use crate::{
    gui::{editor::state::EditorState, library::own_writes},
    publish::FinalTarget,
};
use pleochroma_cut_core::native::design_from_str;
use pleochroma_vault::{db::sqlite::Database, local::parse_source_stamp};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// A library file that holds one saved design.
struct Library {
    folder: tempfile::TempDir,
    path: PathBuf,
    db: Arc<Mutex<Database>>,
    id: i64,
}

fn empty_library(path: &Path) -> Arc<Mutex<Database>> {
    Arc::new(Mutex::new(
        Database::new(path.to_str()).expect("the library opens"),
    ))
}

fn saved_library() -> Library {
    let folder = tempfile::tempdir().expect("library folder");
    let path = folder.path().join("vault.sqlite");
    let db = empty_library(&path);
    let id = first_save(folder.path(), &db);
    Library {
        folder,
        path,
        db,
        id,
    }
}

/// Saves one design into the empty library and returns its row id.
fn first_save(folder: &Path, db: &Arc<Mutex<Database>>) -> i64 {
    capture(&mut catalogue_design(), &folder.join("original.psdd"), db)
        .run()
        .expect("first disk receipt")
        .expect("first writer")
        .catalogue
        .expect("first write-back")
        .expect("inserted")
        .0
}

fn source_of(db: &Arc<Mutex<Database>>, id: i64) -> CatalogueSource {
    CatalogueSource::capture(&db.lock().expect("vault"), id)
        .expect("the row reads")
        .expect("the row is there")
}

/// An editor titled "Mine" that has loaded the row `id`.
fn editor_of_row(db: &Arc<Mutex<Database>>, id: i64) -> EditorState {
    let mut editor = catalogue_design();
    editor.file_extras.metadata.title = "Mine".to_owned();
    editor.source_entry_id = Some(id);
    let revision = editor.content_revision();
    editor
        .document_epoch()
        .seed_catalogue_source(source_of(db, id), Some(revision));
    editor
}

/// Another design under the row `id`: a new title and another attached file.
fn replace_row(path: &Path, db: &Arc<Mutex<Database>>, id: i64) {
    db.lock()
        .expect("vault")
        .rename_diagram_entry(id, "Another design")
        .expect("rename");
    rusqlite::Connection::open(path)
        .expect("second connection")
        .execute(
            "INSERT INTO attached_files (detail_id, name, url, content)
             SELECT id, 'other.pdf', '', x'25504446' FROM diagram_details WHERE entry_id = ?1",
            [id],
        )
        .expect("attach");
}

/// Saves a design into the empty library at `library`, loads its row into an editor titled
/// "Mine" and then gives the row to another design.
pub(in crate::gui::editor::native_io) fn replaced_row(
    library: &Path,
    db: &Arc<Mutex<Database>>,
) -> EditorState {
    let folder = library.parent().expect("a library in a folder");
    let id = first_save(folder, db);
    let editor = editor_of_row(db, id);
    replace_row(library, db, id);
    editor
}

/// What a Save of `editor` prepares.
fn prepare(editor: &EditorState, db: &Arc<Mutex<Database>>) -> PreparedNativeSave {
    prepare_native_save(SavePrepInput {
        design: editor.design.clone(),
        solved: None,
        placeholder_note: None,
        db: Arc::clone(db),
        row: design_row(editor),
        file_extras: editor.file_extras_for_write(),
        original_asc_text: None,
        printed_proportions: None,
        history_entries: Vec::new(),
        custom_materials: Arc::default(),
    })
    .expect("prepare the save")
}

fn stamped_row(prepared: &PreparedNativeSave) -> Option<i64> {
    let schedule =
        pleochroma_formats::asc::parse_asc(&prepared.asc.asc_text).expect("the schedule parses");
    parse_source_stamp(&schedule.footnotes).map(|stamp| stamp.entry_id)
}

#[test]
fn a_save_ignores_a_row_that_was_replaced() {
    let library = saved_library();
    let editor = editor_of_row(&library.db, library.id);
    replace_row(&library.path, &library.db, library.id);

    let prepared = prepare(&editor, &library.db);

    let written = design_from_str(&prepared.design_text).expect("reopens");
    assert_eq!(written.metadata.title, "Mine");
    assert!(written.attachments.iter().all(|file| file.name != "other.pdf"));
    assert_eq!(
        prepared.row_note,
        Some(
            "The design in the library was changed elsewhere, so the file keeps its own title, \
             marks and attached files."
        )
    );
    assert_eq!(stamped_row(&prepared), None);
}

#[test]
fn a_save_takes_the_edits_this_window_made_in_the_library() {
    let library = saved_library();
    let editor = editor_of_row(&library.db, library.id);
    {
        let db = library.db.lock().expect("vault");
        own_writes::keeping_design(&db, &[library.id], || {
            db.add_tag_to_entry(library.id, "Bench")
        })
        .expect("tag");
    }

    let prepared = prepare(&editor, &library.db);

    let written = design_from_str(&prepared.design_text).expect("reopens");
    assert!(written.metadata.tags.iter().any(|tag| tag == "Bench"));
    assert_eq!(prepared.row_note, None);
    assert_eq!(stamped_row(&prepared), Some(library.id));
}

#[test]
fn a_deleted_row_is_no_foreign_row() {
    let library = saved_library();
    let mut editor = editor_of_row(&library.db, library.id);
    library
        .db
        .lock()
        .expect("vault")
        .delete_diagram_entry(library.id)
        .expect("delete");

    let prepared = prepare(&editor, &library.db);

    assert_eq!(prepared.row_note, None);
    assert_eq!(stamped_row(&prepared), None);
    let written = design_from_str(&prepared.design_text).expect("reopens");
    assert_eq!(written.metadata.title, "Mine");

    let path = library.folder.path().join("second.psdd");
    let job = NativeWriteJob {
        request: WriteRequest::new(editor.document_epoch().id(), true),
        revision: editor.content_revision(),
        save_point: editor.session.save_point(),
        epoch: Arc::clone(editor.document_epoch()),
        destination: SaveDestination::Approved(
            FinalTarget::observe(path, true).expect("observe the absent design"),
        ),
        asc_filename: "second.asc".to_owned(),
        db: Arc::clone(&library.db),
        source_entry_id: Some(library.id),
        prepared,
    };
    let outcome = job.run().expect("disk receipt").expect("writer");
    assert!(matches!(
        outcome.catalogue,
        Some(Ok((_, CatalogueWriteBack::SourceRowGoneNewRowCreated)))
    ));
}

/// The row `look` holds, when it holds one.
fn held(look: &Result<RowLook, String>) -> Option<i64> {
    match look {
        Ok(RowLook::Held { id, .. }) => Some(*id),
        _ => None,
    }
}

fn judged(db: &Arc<Mutex<Database>>, row: &DesignRow) -> Result<RowLook, String> {
    read_design_row(&db.lock().expect("vault"), row)
}

fn rename_tags_table(path: &Path) {
    let fault = rusqlite::Connection::open(path).expect("fault connection");
    pleochroma_vault::db::sqlite::register_sql_functions(&fault).expect("the functions");
    fault
        .execute_batch("ALTER TABLE tags RENAME TO inaccessible_tags")
        .expect("force a lookup error");
}

#[test]
fn the_row_is_judged_like_the_write_back_judges_it() {
    let library = saved_library();
    let db = &library.db;
    let id = library.id;
    assert!(matches!(judged(db, &DesignRow::None), Ok(RowLook::NoRow)));
    assert!(matches!(
        judged(db, &DesignRow::Unconfirmed),
        Ok(RowLook::Foreign)
    ));
    let bound = DesignRow::Bound(source_of(db, id));
    assert_eq!(held(&judged(db, &bound)), Some(id), "untouched");
    {
        let db = db.lock().expect("vault");
        own_writes::keeping_design(&db, &[id], || db.add_tag_to_entry(id, "Bench")).expect("tag");
    }
    assert_eq!(held(&judged(db, &bound)), Some(id), "after an own write");

    db.lock()
        .expect("vault")
        .rename_diagram_entry(id, "Another design")
        .expect("rename");
    assert!(matches!(judged(db, &bound), Ok(RowLook::Foreign)));
    db.lock()
        .expect("vault")
        .delete_diagram_entry(id)
        .expect("delete");
    assert!(matches!(judged(db, &bound), Ok(RowLook::NoRow)));

    // A source of another library says nothing, whether or not this one has a row of that id.
    let elsewhere = saved_library();
    let foreign = DesignRow::Bound(source_of(&elsewhere.db, elsewhere.id));
    let with_the_id = saved_library();
    assert_eq!(with_the_id.id, elsewhere.id);
    assert!(matches!(
        judged(&with_the_id.db, &foreign),
        Ok(RowLook::Foreign)
    ));
    let without = empty_library(&elsewhere.folder.path().join("empty.sqlite"));
    assert!(matches!(judged(&without, &foreign), Ok(RowLook::Foreign)));

    rename_tags_table(&elsewhere.path);
    let error = judged(&elsewhere.db, &foreign).err().expect("unreadable");
    assert!(
        error.starts_with("could not read the library row (revision): "),
        "{error}"
    );
}

#[test]
fn a_row_written_while_it_is_read_is_foreign() {
    let library = saved_library();
    let row = DesignRow::Bound(source_of(&library.db, library.id));
    let other = Database::new(library.path.to_str()).expect("a second handle");
    let db = library.db.lock().expect("vault");

    let written = read_design_row_with(&db, &row, |db, id| {
        let state = read_row(db, id)?;
        other
            .rename_diagram_entry(id, "Written meanwhile")
            .expect("rename");
        Ok(state)
    });
    assert!(matches!(written, Ok(RowLook::Foreign)));

    let row = DesignRow::Bound(
        CatalogueSource::capture(&db, library.id)
            .expect("the row reads")
            .expect("the row is there"),
    );
    let gone = read_design_row_with(&db, &row, |_, _| Ok(None));
    drop(db);
    assert!(matches!(gone, Ok(RowLook::NoRow)));
}

#[test]
fn the_editor_names_its_row_only_with_a_revision() {
    let library = saved_library();
    let mut editor = EditorState::fresh();
    assert!(matches!(design_row(&editor), DesignRow::None));
    editor.source_entry_id = Some(library.id);
    assert!(matches!(design_row(&editor), DesignRow::Unconfirmed));
    editor
        .document_epoch()
        .seed_catalogue_source(source_of(&library.db, library.id), None);
    assert!(matches!(
        design_row(&editor),
        DesignRow::Bound(source) if source.row.id == library.id
    ));
    editor.source_entry_id = Some(library.id + 1);
    assert!(matches!(design_row(&editor), DesignRow::Unconfirmed));
}

#[test]
fn an_export_stamps_only_the_row_that_holds_the_design() {
    let library = saved_library();
    let db = &library.db;
    let stamped = |row: &DesignRow| source_stamp_for(db, row).map(|stamp| stamp.entry_id);
    assert_eq!(stamped(&DesignRow::None), None);
    assert_eq!(stamped(&DesignRow::Unconfirmed), None);
    let bound = DesignRow::Bound(source_of(db, library.id));
    assert_eq!(stamped(&bound), Some(library.id));
    db.lock()
        .expect("vault")
        .rename_diagram_entry(library.id, "Another design")
        .expect("rename");
    assert_eq!(stamped(&bound), None);
    let current = DesignRow::Bound(source_of(db, library.id));
    rename_tags_table(&library.path);
    assert_eq!(stamped(&current), None);
}
