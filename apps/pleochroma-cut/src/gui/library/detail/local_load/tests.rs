use super::{
    DetailFetch, fetch_detail, fetch_detail_with, push_shape_picker_and_origin, read_outcome,
    read_record, resolve_planes,
};
use crate::{
    LibraryModel, MainWindow, TiltModel,
    gui::{
        batch::test_records::design_file_text,
        library::detail::{loader::load_failed, target::DetailRequest},
    },
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::{
    db::sqlite::{Database, register_sql_functions},
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile},
};
use slint::{ComponentHandle, Model};

/// The sentence over the Design place follows the failed picture alone.
#[test]
fn the_placeholder_says_loading_or_unavailable() {
    const LOADING: &str = "Loading design preview...";
    const NONE: &str = "No preview is available for the current selection.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let library = ui.global::<LibraryModel>();
        for (entry, failed, expected) in [
            (5, false, LOADING),
            (5, true, NONE),
            (-1, false, LOADING),
        ] {
            library.set_requested_entry_id(entry);
            library.set_detail_geometry_failed(failed);
            assert_eq!(
                library.get_detail_placeholder(),
                expected,
                "entry {entry}, failed {failed}"
            );
        }
    });
}

/// The picker and the note of the pane leave the tilt dialog's material alone.
#[test]
fn selecting_a_design_does_not_rename_the_curves() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<TiltModel>().set_curves_material("Ruby".into());
        for (parent, note) in [
            (None, ""),
            (Some("Parent Cut".to_owned()), "Derived from: Parent Cut"),
        ] {
            let options = vec!["Round".into(), "Oval".into()];
            push_shape_picker_and_origin(&ui, options, 1, parent);
            let library = ui.global::<LibraryModel>();
            assert_eq!(library.get_shape_picker_options().row_count(), 2);
            assert_eq!(library.get_shape_picker_current_index(), 1);
            assert_eq!(library.get_detail_status(), note);
            assert_eq!(ui.global::<TiltModel>().get_curves_material(), "Ruby");
        }
    });
}

fn memory_library() -> Database {
    Database::new(Some(":memory:")).expect("an in-memory database opens")
}

fn design_bytes() -> Vec<u8> {
    design_file_text(MaterialSelection::none(), None, None).into_bytes()
}

fn detail_with(files: &[(&str, Vec<u8>)]) -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        attached_files: files
            .iter()
            .map(|(name, content)| AttachedFile {
                name: (*name).to_owned(),
                url: String::new(),
                content: content.clone(),
            })
            .collect(),
        ..FacetingDiagramDetail::default()
    }
}

fn store(db: &Database, title: &str, files: &[(&str, Vec<u8>)]) -> i64 {
    let id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_owned(),
                url: format!("local://{title}"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    db.save_diagram_detail(&detail_with(files), id)
        .expect("the detail saves");
    id
}

fn found(db: &Database, id: i64) -> DetailFetch {
    fetch_detail(db, id)
        .expect("the read works")
        .expect("the design is there")
}

#[test]
fn a_panic_of_the_plane_stage_becomes_its_text() {
    let record = crate::gui::batch::test_records::angle_table_record();
    crate::gui::background::panic_in_next_guard("resolving the planes of a library design");
    assert!(matches!(
        resolve_planes(Ok(record.clone())),
        Err(text) if text == "deliberate"
    ));
    assert!(resolve_planes(Ok(record)).is_ok());
    assert!(matches!(
        resolve_planes(Err("unreadable".to_owned())),
        Err(text) if text == "unreadable"
    ));
}

#[test]
fn a_detail_load_holds_only_the_design_file() {
    let db = memory_library();
    let id = store(
        &db,
        "Both",
        &[("a.psdd", design_bytes()), ("big.pdf", vec![b'%'; 4096])],
    );
    let only_pdf = store(&db, "Paper", &[("big.pdf", vec![b'%'; 16])]);

    let record = read_record(&db, id)
        .expect("the read works")
        .expect("the design is there");
    assert_eq!(record.attached_files.len(), 1);
    assert_eq!(record.attached_files[0].name, "a.psdd");
    assert_eq!(record.attached_files[0].content, design_bytes());
    assert!(read_record(&db, id + 1000).expect("the read works").is_none());
    let bare = read_record(&db, only_pdf)
        .expect("the read works")
        .expect("the design is there");
    assert_eq!(bare.attached_files, [] as [pleochroma_vault::model::file::AttachedFile; 0]);
}

#[test]
fn a_write_during_the_read_reaches_no_part_of_the_detail() {
    let directory = tempfile::tempdir().expect("a directory");
    let path = directory.path().join("vault.sqlite");
    let path = path.to_str().expect("a UTF-8 path");
    let other = Database::new(Some(path)).expect("the library opens");
    let id = store(&other, "Before", &[("a.psdd", design_bytes())]);
    let stamp = other.entry_updated_at(id).expect("the stamp");
    let reader = Database::open_read_only(path).expect("a reader");
    let new_bytes = b"other bytes".to_vec();

    let fetched = reader
        .in_read_snapshot(|db| {
            fetch_detail_with(db, id, || {
                other.rename_diagram_entry(id, "After").expect("renamed");
                other
                    .save_diagram_detail(&detail_with(&[("a.psdd", new_bytes.clone())]), id)
                    .expect("saved");
            })
        })
        .expect("the snapshot starts")
        .expect("the read works")
        .expect("the design is there");

    assert_eq!(fetched.meta.title, "Before");
    assert_eq!(fetched.revision, stamp);
    let record = fetched.record.expect("the record reads");
    assert_eq!(record.attached_files[0].content, design_bytes());

    let after = reader
        .in_read_snapshot(|db| fetch_detail_with(db, id, || {}))
        .expect("the snapshot starts")
        .expect("the read works")
        .expect("the design is there");
    assert_eq!(after.meta.title, "After");
    assert_eq!(after.revision, other.entry_updated_at(id).expect("the stamp"));
    assert_ne!(after.revision, stamp);
    let record = after.record.expect("the record reads");
    assert_eq!(record.attached_files[0].content, new_bytes);
}

#[test]
fn a_damaged_attachment_keeps_the_pane() {
    let directory = tempfile::tempdir().expect("a directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("the library opens");
    let id = store(&db, "Damaged", &[("a.psdd", design_bytes())]);
    let second = rusqlite::Connection::open(&path).expect("a second connection");
    register_sql_functions(&second).expect("the functions");
    let changed = second
        .execute("UPDATE attached_files SET content = 'text'", [])
        .expect("the row is damaged");
    assert_eq!(changed, 1);

    let fetched = found(&db, id);

    assert_eq!(fetched.meta.damaged.len(), 1);
    let why = fetched.record.expect_err("the record cannot be read");
    assert!(
        why.starts_with("the design could not be read: "),
        "{why}"
    );
}

#[test]
fn a_missing_design_is_named_as_missing() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let db = memory_library();
        let id = store(&db, "Here", &[("a.psdd", design_bytes())]);

        let gone = read_outcome(Ok(None)).err();
        assert_eq!(
            gone.as_deref(),
            Some("Design details were not found.")
        );
        let failed = read_outcome(Err(anyhow::anyhow!("disk I/O error"))).err();
        assert_eq!(
            failed.as_deref(),
            Some("Could not load the design details: disk I/O error")
        );
        assert!(read_outcome(Ok(Some(found(&db, id)))).is_ok());

        load_failed(
            &ui,
            DetailRequest::begin(&ui, 7),
            &gone.expect("a sentence"),
        );
        let model = ui.global::<LibraryModel>();
        assert_eq!(
            model.get_detail_status().as_str(),
            "Design details were not found."
        );
        assert_eq!(model.get_selected_entry_id(), -1);
    });
}

#[test]
fn a_detail_shows_whether_its_source_is_proved() {
    let db = memory_library();
    let source = store(&db, "Round", &[]);
    let plain = store(&db, "Plain", &[]);
    let unproved = store(&db, "Unproved", &[]);
    db.set_derived_from_entry_id(unproved, Some(source))
        .expect("linked");
    let proved = store(&db, "Proved", &[]);
    db.set_verified_derived_from_entry_id(proved, source)
        .expect("linked and proved");

    let titles: Vec<Option<String>> = [plain, unproved, proved]
        .into_iter()
        .map(|id| found(&db, id).derived_from_title)
        .collect();
    assert_eq!(
        titles,
        [
            None,
            Some("Round (link not verified)".to_owned()),
            Some("Round".to_owned()),
        ]
    );
    assert!(
        fetch_detail(&db, proved + 1000)
            .expect("a missing design is no error")
            .is_none()
    );
}
