use super::{BuiltExport, CHANGED_SENTENCE, ExportBinding, publish_bound, report_write};
use crate::{
    LibraryModel, MainWindow, MessageModel,
    gui::{background::Lost, library::detail::target::CommittedDetail, vault_desk},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{AttachmentBlob, AttachmentRole, DesignExtras, design_to_string},
};
use pleochroma_cut_test_support::{app_source::source, markdown::flat};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::{
    db::sqlite::Database,
    local::{LOCAL_SOURCE_ID, import_native_design},
    model::entry::FacetingDiagramEntry,
};
use slint::ComponentHandle;
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, Mutex},
};

fn built(bytes: &[u8]) -> BuiltExport {
    BuiltExport {
        bytes: bytes.to_vec(),
        success: Box::new(|name| format!("Exported to {name}.")),
    }
}

/// Saves the import of a design file that carries a small PDF attachment into `db`.
fn save_design(db: &Database, file: &str) -> i64 {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let attachments = [AttachmentBlob::new(
        "sheet.pdf",
        AttachmentRole::Pdf,
        vec![b'%'; 64],
    )];
    let text = design_to_string(
        &design,
        None,
        &DesignExtras {
            attachments: &attachments,
            ..DesignExtras::default()
        },
    )
    .expect("serializes");
    let imported = import_native_design(file, text.as_bytes()).expect("imports");
    db.save_design(&imported.entry, &imported.detail, "local-import")
        .expect("saves")
}

/// One private vault file holding an imported design, and the binding captured for its row.
pub(in crate::gui::library::local) fn bound_vault(
    directory: &tempfile::TempDir,
) -> (Arc<Mutex<Database>>, ExportBinding) {
    let path = directory.path().join("vault.db");
    let path = path.to_str().expect("UTF-8 vault path");
    let db = Database::new(Some(path)).expect("the vault opens");
    let id = save_design(&db, "design.psdd");
    let binding = bind(&db, id);
    (Arc::new(Mutex::new(db)), binding)
}

/// The binding of design `id`, read as an export reads it.
fn bind(db: &Database, id: i64) -> ExportBinding {
    ExportBinding::read(db, id)
        .expect("reads")
        .expect("the design is there")
        .1
}

/// The check of the window says why there is no identity, and tells another library apart.
#[test]
fn an_action_on_a_library_that_cannot_be_edited_says_why() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let other = tempfile::tempdir().expect("another vault");
    let (other_db, _) = bound_vault(&other);
    let memory = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory library"),
    ));

    vault_desk::install(&memory);
    let why = binding.check_window().expect_err("a temporary library");
    assert!(why.contains("temporary"), "{why}");

    vault_desk::install(&db);
    assert_eq!(binding.check_window(), Ok(()));

    vault_desk::install(&other_db);
    assert_eq!(binding.check_window(), Err(CHANGED_SENTENCE.to_owned()));
    crate::gui::window_local::release_all();
}

#[test]
fn an_export_belongs_to_the_library_of_its_window() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let other = tempfile::tempdir().expect("another vault");
    let (other_db, _) = bound_vault(&other);

    vault_desk::install(&db);
    assert_eq!(binding.check_window(), Ok(()));
    vault_desk::install(&other_db);
    assert_eq!(binding.check_window(), Err(CHANGED_SENTENCE.to_owned()));
    crate::gui::window_local::release_all();
    assert!(
        binding.check_window().is_err(),
        "a window without a library"
    );
    crate::gui::window_local::release_all();
}

#[test]
fn a_library_that_cannot_be_read_is_not_reported_as_changed() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    rusqlite::Connection::open(directory.path().join("vault.db"))
        .expect("a second connection")
        .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE diagram_frosting;")
        .expect("the table goes");
    let writes = Cell::new(0);
    let error = publish_bound(
        "out.asc",
        &binding,
        &db,
        || Ok(built(b"new")),
        |_| {
            writes.set(writes.get() + 1);
            Ok(())
        },
    )
    .expect_err("the row cannot be read");
    assert!(
        error.starts_with("The library could not be read, so nothing was written: "),
        "{error}"
    );
    assert!(error.contains("diagram_frosting"), "{error}");
    assert_eq!(writes.get(), 0);
}

#[test]
fn another_library_refuses_the_export_and_keeps_the_destination() {
    let directory = tempfile::tempdir().expect("private vault");
    let (_db, binding) = bound_vault(&directory);
    let other = tempfile::tempdir().expect("another vault");
    let (other_db, _) = bound_vault(&other);
    let destination = directory.path().join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("the old file stands");
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &other_db,
        || Ok(built(b"new bytes")),
        |bytes| {
            writes.set(writes.get() + 1);
            std::fs::write(&destination, bytes).map_err(|error| error.to_string())
        },
    );
    assert_eq!(result, Err(CHANGED_SENTENCE.to_owned()));
    assert_eq!(writes.get(), 0);
    assert_eq!(
        std::fs::read(&destination).expect("the old file is still there"),
        b"old bytes"
    );
}

#[test]
fn a_binding_is_read_with_its_design() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.db");
    let db = Database::new(path.to_str()).expect("the vault opens");
    let id = save_design(&db, "design.psdd");
    let (record, binding) = ExportBinding::read(&db, id)
        .expect("reads")
        .expect("the design is there");
    assert_eq!(record.title, binding.row().title);
    assert_eq!(record.url, binding.row().url);
    assert!(matches!(ExportBinding::read(&db, id + 1000), Ok(None)));

    let bare = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Bare".to_owned(),
                url: "local://bare.asc".to_owned(),
                design_id: String::new(),
            },
            LOCAL_SOURCE_ID,
        )
        .expect("an entry");
    let (record, _) = ExportBinding::read(&db, bare)
        .expect("reads")
        .expect("an entry without details is a record");
    assert!(record.angle_settings.is_empty());

    let memory = Database::new(Some(":memory:")).expect("an in-memory library");
    assert!(ExportBinding::read(&memory, 1).is_err());
}

#[test]
fn a_binding_opens_one_connection() {
    let code = source("src/gui/library/local/export_write.rs").code();
    assert_eq!(code.matches("bind(").count(), 1);
    assert!(!code.contains("map_err(|_|"));
}

#[test]
fn the_result_of_a_write_is_always_told() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        CommittedDetail::show_for_test(&ui, 8, "https://example.com/8", Vec::new());
        let model = ui.global::<LibraryModel>();
        let lost = "The design could not be exported: the work stopped because of an internal \
                    error.";
        for (answer, message, kind) in [
            (
                Ok(Ok("Exported to a.asc.".to_owned())),
                "Exported to a.asc.",
                "success",
            ),
            (
                Ok(Err("No space left on a.asc".to_owned())),
                "No space left on a.asc",
                "error",
            ),
            (Err(Lost::Panicked), lost, "error"),
        ] {
            ui.set_toast_visible(false);
            report_write(&ui, answer);
            assert!(ui.get_toast_visible(), "{message}");
            assert_eq!(ui.get_toast_message(), message);
            assert_eq!(ui.global::<MessageModel>().get_kind(), kind);
            assert_eq!(model.get_transfer_status(), message);
        }
    });
}

#[test]
fn the_write_does_not_ask_for_the_selection() {
    let file = source("src/gui/library/local/export_write.rs");
    let code = file.code();
    for start in ["fn run_export", "fn report_write"] {
        let from = code.find(start).expect(start);
        let body = &code[from..];
        let end = ["\nfn ", "\n#[cfg(test)]"]
            .iter()
            .filter_map(|next| body.find(next))
            .min()
            .unwrap_or(body.len());
        let body = &body[..end];
        assert!(!body.contains("is_current"), "{start}");
        assert!(!body.contains("still_selected"), "{start}");
    }
    let docs: Vec<String> = file
        .comments()
        .into_iter()
        .filter(|comment| comment.doc)
        .map(|comment| comment.text)
        .collect();
    assert!(flat(&docs.join(" ")).contains(
        "The selection is checked until the write starts. After that the result is always \
         reported."
    ));
}

#[test]
fn a_panicking_build_writes_nothing() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let destination = directory.path().join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("the old file stands");
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &db,
        || super::super::export::converted(|| -> Result<BuiltExport, String> { panic!("x") }),
        |bytes| {
            writes.set(writes.get() + 1);
            std::fs::write(&destination, bytes).map_err(|error| error.to_string())
        },
    );
    assert_eq!(
        result,
        Err("This design's file could not be converted (internal error: x).".to_owned())
    );
    assert_eq!(writes.get(), 0);
    assert_eq!(
        std::fs::read(&destination).expect("the old file is still there"),
        b"old bytes"
    );
}

/// A conversion that fails never reaches the writer, so a file that
/// already stands at the destination is not truncated (it is not written straight from the
/// UI continuation).
#[test]
fn a_failed_conversion_never_touches_the_destination() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &db,
        || Err("The cutting instructions could not be written as .asc: broken".to_owned()),
        |_| {
            writes.set(writes.get() + 1);
            Ok(())
        },
    );
    assert_eq!(
        result,
        Err("The cutting instructions could not be written as .asc: broken".to_owned())
    );
    assert_eq!(writes.get(), 0);
}

/// A write that fails (disk full, a competing creation) reports its
/// error and no success sentence.
#[test]
fn a_failed_write_reports_its_error_and_no_success() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let result = publish_bound(
        "out.gcs",
        &binding,
        &db,
        || Ok(built(b"bytes")),
        |_| Err("A newer write owns out.gcs. Nothing was saved.".to_owned()),
    );
    assert_eq!(
        result,
        Err("A newer write owns out.gcs. Nothing was saved.".to_owned())
    );
}

/// The writer gets exactly the built bytes, once, and success names
/// the destination only after it returned.
#[test]
fn success_is_reported_after_the_complete_bytes_were_written() {
    let directory = tempfile::tempdir().expect("private vault");
    let (db, binding) = bound_vault(&directory);
    let seen = RefCell::new(Vec::new());
    let result = publish_bound(
        "C:/out/design.asc",
        &binding,
        &db,
        || Ok(built(b"complete file")),
        |bytes| {
            seen.borrow_mut().push(bytes.to_vec());
            Ok(())
        },
    );
    assert_eq!(result, Ok("Exported to C:/out/design.asc.".to_owned()));
    assert_eq!(*seen.borrow(), vec![b"complete file".to_vec()]);
}

/// A catalogue row another connection edits after the export read it
/// (here a rename, which bumps its revision) fails the binding check before any conversion or
/// write: the gate returns the refusal, the writer never runs, and the file already at the
/// destination keeps its old bytes. Checking only the committed UI selection would not do:
/// it stays unchanged while another writer edits the row.
#[test]
fn a_row_edited_after_the_read_refuses_the_export_and_keeps_the_destination() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.db");
    let path = path.to_str().expect("UTF-8 vault path");
    let db = Database::new(Some(path)).expect("the vault opens");
    let id = save_design(&db, "design.psdd");
    let binding = bind(&db, id);
    db.rename_diagram_entry(id, "Renamed by another writer")
        .expect("the row changes");
    let db = Arc::new(Mutex::new(db));
    let destination = directory.path().join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("the old file stands");
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &db,
        || Ok(built(b"new bytes")),
        |bytes| {
            writes.set(writes.get() + 1);
            std::fs::write(&destination, bytes).map_err(|error| error.to_string())
        },
    );
    assert_eq!(result, Err(CHANGED_SENTENCE.to_owned()));
    assert_eq!(writes.get(), 0);
    assert_eq!(
        std::fs::read(&destination).expect("the old file is still there"),
        b"old bytes"
    );
}

/// A row edited while the worker converts the export is caught by the
/// binding check immediately before the write: nothing is written and the destination keeps
/// its old bytes.
#[test]
fn a_row_edited_while_converting_refuses_the_write_and_keeps_the_destination() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.db");
    let path = path.to_str().expect("UTF-8 vault path");
    let db = Database::new(Some(path)).expect("the vault opens");
    let id = save_design(&db, "design.psdd");
    let binding = bind(&db, id);
    let db = Arc::new(Mutex::new(db));
    let destination = directory.path().join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("the old file stands");
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &db,
        || {
            db.lock()
                .expect("vault")
                .rename_diagram_entry(id, "Edited during the conversion")
                .expect("the row changes");
            Ok(built(b"new bytes"))
        },
        |bytes| {
            writes.set(writes.get() + 1);
            std::fs::write(&destination, bytes).map_err(|error| error.to_string())
        },
    );
    assert_eq!(result, Err(CHANGED_SENTENCE.to_owned()));
    assert_eq!(writes.get(), 0);
    assert_eq!(
        std::fs::read(&destination).expect("the old file is still there"),
        b"old bytes"
    );
}

/// A vault file replaced at the same path after the read (a different
/// catalogue identity) no longer matches the bound vault: the export is refused, writes
/// nothing, and leaves the existing destination file as it was.
#[cfg(unix)]
#[test]
fn a_replaced_vault_file_refuses_the_export_and_keeps_the_destination() {
    let directory = tempfile::tempdir().expect("private vault");
    let path = directory.path().join("vault.db");
    let path = path.to_str().expect("UTF-8 vault path");
    let old = Database::new(Some(path)).expect("the first vault opens");
    let id = save_design(&old, "design.psdd");
    let old_catalogue = old.catalogue_id().expect("reads the identity");
    let binding = bind(&old, id);
    drop(old);
    std::fs::remove_file(path).expect("the vault file can be replaced");
    // The binding still holds the old file open: its log must not be met by the new one.
    for side in ["-wal", "-shm"] {
        let from = format!("{path}{side}");
        if std::path::Path::new(&from).exists() {
            std::fs::rename(&from, format!("{from}.old")).expect("the side file is moved away");
        }
    }
    let replacement = Database::new(Some(path)).expect("a new vault opens at the same path");
    let new_catalogue = replacement.catalogue_id().expect("reads the identity");
    assert_ne!(old_catalogue, new_catalogue, "a different vault");
    let db = Arc::new(Mutex::new(replacement));
    let destination = directory.path().join("out.asc");
    std::fs::write(&destination, b"old bytes").expect("the old file stands");
    let writes = Cell::new(0);
    let result = publish_bound(
        "out.asc",
        &binding,
        &db,
        || Ok(built(b"new bytes")),
        |bytes| {
            writes.set(writes.get() + 1);
            std::fs::write(&destination, bytes).map_err(|error| error.to_string())
        },
    );
    assert_eq!(result, Err(CHANGED_SENTENCE.to_owned()));
    assert_eq!(writes.get(), 0);
    assert_eq!(
        std::fs::read(&destination).expect("the old file is still there"),
        b"old bytes"
    );
}
