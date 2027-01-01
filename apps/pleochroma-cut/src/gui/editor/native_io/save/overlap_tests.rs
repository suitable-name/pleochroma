//! Saves of one file that overlap, a file another program changed, and the handlers' lifetime.

use super::{
    super::{
        remember_editor_state,
        save_worker::{NativeWriteJob, SaveDestination, SaveFailure},
    },
    is_open_document, known_save_target,
    queue_tests::{capture, catalogue_design},
    setup_save_native_callback,
};
use crate::{
    MainWindow,
    bridge::{library::source::LibrarySource, render_thread::RenderContext},
    gui::{editor::state::EditorState, window_local::release_all},
    publish::{FinalTarget, backup_sibling},
};
use pleochroma_cut_core::native::design_from_str;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::db::sqlite::Database;
use std::{
    cell::RefCell,
    fs,
    path::Path,
    rc::Rc,
    sync::{Arc, Mutex},
};

#[cfg(unix)]
use crate::publish::version_behind;

/// A design that replaces another one has no file to save over, also under the same name.
#[test]
fn a_replaced_document_has_no_file_to_save_over() {
    let mut editor = catalogue_design();
    editor.asc_filename = Some("foo.asc".to_owned());
    editor.set_native_location(Some("d/foo.psdd".into()), None);
    assert_eq!(known_save_target(&editor), Some("d/foo.psdd".into()));

    let mut next = catalogue_design();
    next.asc_filename = Some("foo.asc".to_owned());
    editor.replace_wholesale(next);
    assert_eq!(known_save_target(&editor), None);
}

/// The check a Save As makes again when the answer about its destination lands.
#[test]
fn a_replaced_document_is_not_the_one_the_dialog_was_opened_for() {
    let state = Rc::new(RefCell::new(catalogue_design()));
    remember_editor_state(&state);
    let epoch = Arc::clone(state.borrow().document_epoch());
    assert!(is_open_document(&state, &epoch));
    state.borrow_mut().replace_wholesale(EditorState::fresh());
    assert!(!is_open_document(&state, &epoch));

    let other = Rc::new(RefCell::new(catalogue_design()));
    let other_epoch = Arc::clone(other.borrow().document_epoch());
    assert!(!is_open_document(&other, &other_epoch), "never remembered");
    release_all();
}

fn memory_vault() -> Arc<Mutex<Database>> {
    Arc::new(Mutex::new(Database::new(Some(":memory:")).expect("vault")))
}

/// Gives the design the title `title`, captures a save of it and aims it at `destination`.
fn titled(
    editor: &mut EditorState,
    title: &str,
    path: &Path,
    db: &Arc<Mutex<Database>>,
    destination: SaveDestination,
) -> NativeWriteJob {
    editor.file_extras.metadata.title = title.to_owned();
    editor.mark_metadata_edited();
    let mut job = capture(editor, path, db);
    job.destination = destination;
    job
}

fn title_in(path: &Path) -> String {
    let text = fs::read_to_string(path).expect("read the design");
    design_from_str(&text)
        .expect("a design file")
        .metadata
        .title
}

#[test]
fn two_overlapping_saves_of_one_file_both_land() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    let db = memory_vault();
    let mut editor = catalogue_design();
    let own = || SaveDestination::Own(path.clone());
    let first = titled(&mut editor, "First", &path, &db, own());
    assert!(first.run().expect("first save").is_some());
    let second = titled(&mut editor, "Second", &path, &db, own());
    let third = titled(&mut editor, "Third", &path, &db, own());
    assert!(second.run().expect("second save").is_some());
    assert!(third.run().expect("third save").is_some());
    assert_eq!(title_in(&path), "Third");
    assert_eq!(title_in(&backup_sibling(&path)), "Second");
}

#[test]
fn an_approved_save_as_accepts_the_documents_own_later_write() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    let db = memory_vault();
    let mut editor = catalogue_design();
    for title in ["One", "Two"] {
        let job = titled(
            &mut editor,
            title,
            &path,
            &db,
            SaveDestination::Own(path.clone()),
        );
        assert!(job.run().expect("save").is_some());
    }
    let approved = FinalTarget::observe(path.clone(), true).expect("approve");
    let own = titled(
        &mut editor,
        "Own",
        &path,
        &db,
        SaveDestination::Own(path.clone()),
    );
    assert!(own.run().expect("quick save").is_some());
    let job = titled(
        &mut editor,
        "Approved",
        &path,
        &db,
        SaveDestination::Approved(approved),
    );
    assert!(job.run().expect("Save As").is_some());
    assert_eq!(title_in(&path), "Approved");
    assert_eq!(title_in(&backup_sibling(&path)), "Own");
}

#[test]
fn a_foreign_change_is_reported_and_replaced_only_after_consent() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("ring.psdd");
    let db = memory_vault();
    let mut editor = catalogue_design();
    let own = || SaveDestination::Own(path.clone());
    let first = titled(&mut editor, "Mine", &path, &db, own());
    assert!(first.run().expect("save").is_some());
    fs::write(&path, "foreign").expect("another program");

    let job = titled(&mut editor, "Edited", &path, &db, own());
    let Err(SaveFailure::ChangedOnDisk { job, found }) = job.run() else {
        panic!("the foreign change is reported");
    };
    assert_eq!(fs::read_to_string(&path).expect("file"), "foreign");
    assert_eq!(fs::read_dir(folder.path()).expect("listing").count(), 1);

    let mut job = *job;
    job.destination = SaveDestination::Approved(FinalTarget::seen(path.clone(), Some(found)));
    assert!(job.run().expect("after consent").is_some());
    assert_eq!(title_in(&path), "Edited");
    assert_eq!(
        fs::read_to_string(backup_sibling(&path)).expect("backup"),
        "foreign"
    );
    let next = titled(&mut editor, "Next", &path, &db, own());
    assert!(next.run().expect("no question").is_some());
    assert_eq!(title_in(&path), "Next");
}

#[cfg(unix)]
#[test]
fn a_design_behind_a_link_is_saved_and_the_link_stays() {
    let folder = tempfile::tempdir().expect("folder");
    let store_folder = folder.path().join("store");
    let designs = folder.path().join("designs");
    fs::create_dir(&store_folder).expect("store");
    fs::create_dir(&designs).expect("designs");
    let store = store_folder.join("ring.psdd");
    let link = designs.join("ring.psdd");
    let db = memory_vault();
    let mut editor = catalogue_design();
    let stored = titled(
        &mut editor,
        "Stored",
        &store,
        &db,
        SaveDestination::Own(store.clone()),
    );
    assert!(stored.run().expect("the stored design").is_some());
    std::os::unix::fs::symlink(&store, &link).expect("link");
    let version = version_behind(&link).expect("read").expect("a file");
    editor.document_epoch().remember_file(&link, version);

    let is_link = || {
        fs::symlink_metadata(&link)
            .expect("link")
            .file_type()
            .is_symlink()
    };
    for (title, before) in [("First", "Stored"), ("Second", "First")] {
        let own = SaveDestination::Own(link.clone());
        let job = titled(&mut editor, title, &link, &db, own);
        assert!(job.run().expect("save through the link").is_some());
        assert!(is_link());
        assert_eq!(title_in(&store), title);
        assert_eq!(title_in(&backup_sibling(&store)), before);
        assert_eq!(fs::read_dir(&designs).expect("listing").count(), 1);
    }

    fs::write(&store, "x").expect("another program");
    let own = SaveDestination::Own(link.clone());
    let job = titled(&mut editor, "Third", &link, &db, own);
    assert!(matches!(job.run(), Err(SaveFailure::ChangedOnDisk { .. })));
    assert_eq!(fs::read_to_string(&store).expect("file"), "x");

    let approved = FinalTarget::observe(link.clone(), true).expect("approve");
    assert_eq!(approved.confirmed_backup(), Some(backup_sibling(&store)));
    let job = titled(
        &mut editor,
        "Approved",
        &link,
        &db,
        SaveDestination::Approved(approved),
    );
    assert!(job.run().expect("Save As").is_some());
    assert!(is_link());
    assert_eq!(title_in(&store), "Approved");
}

#[test]
fn the_save_handlers_end_with_their_window() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("window");
        let db = memory_vault();
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        let source = Arc::new(Mutex::new(LibrarySource::default()));
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        setup_save_native_callback(&ui, &state, &db, &source, &render_ctx);
        drop(ui);
        release_all();
        assert_eq!(Arc::strong_count(&db), 1);
        assert_eq!(Rc::strong_count(&state), 1);
    });
}
