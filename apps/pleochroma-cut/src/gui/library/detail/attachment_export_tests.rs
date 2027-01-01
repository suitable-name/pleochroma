//! Exporting an attached file: a stored design file leaves complete, every refusal says why and
//! an approved export is always told.

use super::{
    attachments::{
        AttachmentExport, ExportFailure, PickedAttachment, export_diagram_file_via_source,
        export_vault, land_check, land_export, no_revision_sentence, read_and_write, run_export,
    },
    clear_current_detail_display,
    target::{CommittedDetail, DetailRequest, local_revision},
};
use crate::{
    DiagramDetailData, FileItem, LibraryModel, MainWindow, MessageModel,
    bridge::library::source::LibrarySource,
    gui::{
        background::Lost,
        editor::native_io::AttachmentDestination,
        library::{
            local::begin_export,
            row_write::{self, RowRevision},
        },
        vault_desk, window_local,
        window_thread::{mark, take_blocking},
    },
    harness_support::refuse_next_thread,
    settings::WorkerSettings,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, PreformSpec, ScheduleMeta,
    native::{AttachmentBlob, AttachmentRole, DesignExtras, design_to_string},
};
use pleochroma_formats::native::design::parse_verified;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::{db::sqlite::Database, local::import_native_design};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Imports a design file named `file` that carries `pdf` as `big.pdf` and saves it into `db`.
fn save_design_with_pdf(db: &Database, file: &str, pdf: &[u8]) -> i64 {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let attachments = [AttachmentBlob::new(
        "big.pdf",
        AttachmentRole::Pdf,
        pdf.to_vec(),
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

/// Exports the file `name` of a library holding the import of `big.psdd` with `pdf` through the
/// steps of an attachment export: the read bound to the committed row
/// (`attachment_of_committed_row`), then the write through the approved destination. Returns the
/// bytes of the written file.
fn export_from_library(pdf: &[u8], name: &str) -> Vec<u8> {
    let directory = tempfile::tempdir().expect("private vault");
    let db = Database::new(directory.path().join("vault.db").to_str()).expect("vault");
    let id = save_design_with_pdf(&db, "big.psdd", pdf);
    let attachment = db
        .get_diagram_full_meta(id)
        .expect("reads")
        .expect("exists")
        .attached_files
        .iter()
        .find(|file| file.name == name)
        .expect("the file is listed")
        .id;
    let writer = row_write::bind(&db).expect("binds");
    let row = writer
        .read(&db, |conn| RowRevision::read(conn, id))
        .expect("reads")
        .expect("exists");
    let target = CommittedDetail::for_test(id, &local_revision(row.updated_at), &row.url);
    let bytes = writer
        .read(&db, |conn| {
            super::attachments::attachment_of_committed_row(conn, &target, attachment, name)
        })
        .expect("the committed row's file");
    let destination = directory.path().join("out").join(name);
    AttachmentDestination::approved(&destination, None)
        .expect("approved")
        .write(&bytes)
        .expect("written, with its folder");
    std::fs::read(&destination).expect("the file was written")
}

/// The export of a stored `.psdd` writes the complete design file, with the PDF the row holds,
/// not the stored document without it.
#[test]
fn exporting_a_stored_design_file_writes_the_complete_file() {
    let pdf = vec![b'%'; 4096];
    let text = String::from_utf8(export_from_library(&pdf, "big.psdd")).expect("UTF-8 design");
    let (_, blobs) = parse_verified(&text).expect("the exported file reads");
    let names: Vec<&str> = blobs.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["big.pdf"]);
    assert_eq!(blobs[0].data, pdf);
}

/// Any other file leaves as stored, byte for byte.
#[test]
fn exporting_another_file_writes_it_as_stored() {
    let pdf = vec![b'%'; 4096];
    assert_eq!(export_from_library(&pdf, "big.pdf"), pdf);
}

/// The attachment read after the picker is bound to the committed row.
/// Another entry's attachment id, a renamed file, a moved revision and another URL (the same
/// numeric id in another vault state) are each refused; only the committed row's own file is read.
#[test]
fn an_attachment_is_read_only_for_the_committed_row_revision_and_owner() {
    let directory = tempfile::tempdir().expect("private vault");
    let db = Database::new(directory.path().join("vault.db").to_str()).expect("vault");
    let (first_pdf, second_pdf) = (vec![b'%'; 64], vec![b'#'; 64]);
    let first = save_design_with_pdf(&db, "first.psdd", &first_pdf);
    let second = save_design_with_pdf(&db, "second.psdd", &second_pdf);
    let attachment = |entry: i64| {
        let meta = db
            .get_diagram_full_meta(entry)
            .expect("reads")
            .expect("exists");
        meta.attached_files
            .iter()
            .find(|file| file.name == "big.pdf")
            .expect("has the pdf")
            .id
    };
    let writer = row_write::bind(&db).expect("binds");
    let row = writer
        .read(&db, |conn| RowRevision::read(conn, first))
        .expect("reads")
        .expect("exists");
    let revision = local_revision(row.updated_at);
    let committed = CommittedDetail::for_test(first, &revision, &row.url);
    let read = |target: &CommittedDetail, id: i64, name: &str| {
        writer.read(&db, |conn| {
            super::attachments::attachment_of_committed_row(conn, target, id, name)
        })
    };

    assert_eq!(
        read(&committed, attachment(first), "big.pdf").expect("its own file"),
        first_pdf
    );
    assert!(
        read(&committed, attachment(second), "big.pdf").is_err(),
        "another entry's attachment"
    );
    assert_eq!(
        read(&committed, attachment(first), "other.pdf")
            .expect_err("a renamed file")
            .to_string(),
        "The design no longer has this file"
    );
    let code = pleochroma_cut_test_support::app_source::source(
        "src/gui/library/detail/attachments.rs",
    )
    .code_and_strings();
    // With the space: `SELECTION_SENTENCE` is a name of the file.
    assert!(!code.contains("SELECT "), "the vault reads the file");
    assert!(!code.contains("\"exports\""), "one owner of the folder");
    let moved = CommittedDetail::for_test(first, "another-revision", &row.url);
    assert!(
        read(&moved, attachment(first), "big.pdf").is_err(),
        "a moved revision"
    );
    let elsewhere = CommittedDetail::for_test(first, &revision, "local://elsewhere.psdd");
    assert!(
        read(&elsewhere, attachment(first), "big.pdf").is_err(),
        "another URL"
    );
}

const SELECTION: &str = "The library selection changed. Choose the attachment again.";

fn listed(id: &str, name: &str) -> FileItem {
    FileItem {
        id: id.into(),
        name: name.into(),
        ..FileItem::default()
    }
}

/// Commits design 7 with the one file "a.pdf" (id 11) in `ui`.
fn show_one_file(ui: &MainWindow) {
    CommittedDetail::show_for_test(ui, 7, "local://a.gem", vec![listed("11", "a.pdf")]);
}

fn library_at(path: &Path) -> Arc<Mutex<Database>> {
    let db = Database::new(path.to_str()).expect("vault");
    Arc::new(Mutex::new(db))
}

/// An approved export of "a.pdf" to `path`.
fn approved_export(target: CommittedDetail, path: &Path) -> AttachmentExport {
    AttachmentExport {
        target,
        attachment_id: 11,
        file_name: "a.pdf".to_owned(),
        destination: AttachmentDestination::approved(path, None).expect("approved"),
    }
}

/// The message `act` raised and its kind; an `act` that says nothing fails.
fn told(ui: &MainWindow, act: impl FnOnce()) -> (String, String) {
    ui.set_toast_visible(false);
    act();
    assert!(ui.get_toast_visible(), "no message was raised");
    (
        ui.get_toast_message().to_string(),
        ui.global::<MessageModel>().get_kind().to_string(),
    )
}

fn error(sentence: &str) -> (String, String) {
    (sentence.to_owned(), "error".to_owned())
}

/// Two files of one name are told apart by their ids; what is not listed or not committed is
/// not found.
#[test]
fn a_listed_file_is_found_by_its_id() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let files = || {
            vec![
                listed("11", "diagram.gem"),
                listed("12", "diagram.gem"),
                listed("x", "bad"),
            ]
        };
        CommittedDetail::show_for_test(&ui, 7, "local://a.gem", files());
        let of = |id: &str| CommittedDetail::file(&ui, id);

        assert_eq!(of("11"), Some((11, "diagram.gem".into())));
        assert_eq!(of("12"), Some((12, "diagram.gem".into())));
        for id in ["13", "x", ""] {
            assert_eq!(of(id), None, "{id:?}");
        }

        clear_current_detail_display(&ui);
        ui.global::<LibraryModel>()
            .set_current_files(ModelRc::new(VecModel::from(files())));
        assert_eq!(of("11"), None, "nothing is committed");
    });
}

#[test]
fn the_library_check_names_the_cause_of_its_refusal() {
    let directory = tempfile::tempdir().expect("two libraries");
    let a = library_at(&directory.path().join("a.db"));
    let b = library_at(&directory.path().join("b.db"));
    let memory = Arc::new(Mutex::new(
        Database::new(Some(":memory:")).expect("an in-memory library"),
    ));
    let identity = |db: &Arc<Mutex<Database>>| {
        row_write::bind(&db.lock().expect("lock"))
            .expect("binds")
            .identity()
    };
    let (identity_a, identity_b) = (identity(&a), identity(&b));
    let path_a = a.lock().expect("lock").path().map(PathBuf::from);

    let Ok((Some(_), path)) = export_vault(&a, Some(identity_a.as_ref()), "a.pdf") else {
        panic!("the window's own library binds");
    };
    assert_eq!(path, path_a);
    assert_eq!(
        export_vault(&a, Some(identity_b.as_ref()), "a.pdf")
            .err()
            .as_deref(),
        Some(
            "'a.pdf' was not exported: the library file was replaced since this window opened \
             it. Restart the program to read the new one."
        )
    );

    let why = row_write::bind(&memory.lock().expect("lock"))
        .err()
        .expect("an in-memory library cannot be bound")
        .to_string();
    let refusal = export_vault(&memory, Some(identity_a.as_ref()), "a.pdf")
        .err()
        .expect("refused");
    assert_eq!(refusal, format!("'a.pdf' was not exported: {why}."));

    let Ok((None, path)) = export_vault(&a, None, "a.pdf") else {
        panic!("a remote export binds nothing");
    };
    assert_eq!(path, path_a);
}

#[test]
fn an_export_that_cannot_start_says_why() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let directory = tempfile::tempdir().expect("private vault");
        let db = library_at(&directory.path().join("vault.db"));
        let local = Arc::new(Mutex::new(LibrarySource::Local));
        let fault = refuse_next_thread("library-attachment-check");
        let export = |source: &Arc<Mutex<LibrarySource>>, entry: i64, id: &str| {
            told(&ui, || {
                export_diagram_file_via_source(&ui, &db, source, entry, id);
            })
        };

        assert_eq!(export(&local, 7, "11"), error(SELECTION), "nothing committed");
        show_one_file(&ui);
        assert_eq!(export(&local, 7, "99"), error(SELECTION), "no such file");
        assert_eq!(export(&local, 8, "11"), error(SELECTION), "another design");

        let request = DetailRequest::begin(&ui, 7);
        let model = ui.global::<LibraryModel>();
        model.set_current_detail(DiagramDetailData {
            id: 7,
            ..DiagramDetailData::default()
        });
        model.set_current_files(ModelRc::new(VecModel::from(vec![listed("11", "a.pdf")])));
        request.install(&ui, &"0".repeat(64));
        let remote = Arc::new(Mutex::new(LibrarySource::Remote(WorkerSettings {
            name: "Office".into(),
            ..WorkerSettings::default()
        })));
        assert_eq!(
            export(&remote, 7, "11"),
            error(
                "'a.pdf' cannot be exported: Office could not read the revision of this \
                 design. Check the library on that computer."
            )
        );

        show_one_file(&ui);
        assert_eq!(
            export(&local, 7, "11"),
            error("'a.pdf' was not exported: No library is open.")
        );
        assert!(!fault.reached(), "an early end starts no thread");

        vault_desk::install(&db);
        export_diagram_file_via_source(&ui, &db, &local, 7, "11");
        assert!(fault.reached());
    });
}

/// A library that cannot be edited is named with its reason, before anything is read.
#[test]
fn an_action_on_a_library_that_cannot_be_edited_says_why() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let memory = Arc::new(Mutex::new(
            Database::new(Some(":memory:")).expect("an in-memory library"),
        ));
        vault_desk::install(&memory);
        CommittedDetail::show_for_test(&ui, 7, "local://a.gem", vec![listed("11", "cut.pdf")]);
        let local = Arc::new(Mutex::new(LibrarySource::Local));
        mark();
        let _ = take_blocking();

        let (message, kind) = told(&ui, || {
            export_diagram_file_via_source(&ui, &memory, &local, 7, "11");
        });

        assert!(
            message.starts_with("'cut.pdf' was not exported: The library is a temporary one"),
            "{message}"
        );
        assert_eq!(kind, "error");
        assert_eq!(take_blocking(), [] as [&str; 0]);
        window_local::release_all();
    });
}

#[test]
fn a_coordinator_without_a_name_is_called_the_coordinator() {
    let sentence = |who: &str| {
        format!(
            "'a.pdf' cannot be exported: {who} could not read the revision of this design. \
             Check the library on that computer."
        )
    };
    assert_eq!(no_revision_sentence("a.pdf", "Office"), sentence("Office"));
    for blank in ["", "  "] {
        assert_eq!(
            no_revision_sentence("a.pdf", blank),
            sentence("the coordinator")
        );
    }
}

#[test]
fn an_approved_export_reads_and_writes_in_one_job() {
    let directory = tempfile::tempdir().expect("a folder");
    let target = || CommittedDetail::for_test(1, "1", "local://a.asc");
    let path = directory.path().join("a.pdf");
    std::fs::write(&path, b"old").expect("written");
    let export = approved_export(target(), &path);

    assert_eq!(
        read_and_write(&export, |_| Ok(b"new".to_vec())).expect("the file was saved"),
        format!("Saved 'a.pdf' to {}", export.destination.name())
    );
    assert_eq!(std::fs::read(&path).expect("read"), b"new");

    assert_eq!(
        read_and_write(&export, |_| Err(anyhow::anyhow!(
            "The design no longer has this file"
        )))
        .expect_err("the attachment is gone")
        .sentence(),
        "'a.pdf' was not exported: The design no longer has this file"
    );
    assert_eq!(std::fs::read(&path).expect("read"), b"new");

    let folder = directory.path().join("folder");
    std::fs::create_dir(&folder).expect("created");
    let export = approved_export(target(), &folder.join("a.pdf"));
    std::fs::remove_dir(&folder).expect("removed");
    std::fs::write(&folder, b"a file").expect("written");
    let sentence = read_and_write(&export, |_| Ok(b"new".to_vec()))
        .expect_err("not written")
        .sentence();
    assert!(
        sentence.contains(&folder.display().to_string()),
        "{sentence}"
    );
}

#[test]
fn a_remote_attachment_error_keeps_its_type_until_the_toast() {
    use crate::bridge::library::client::LibraryClientError;
    use pleochroma_net::{framing::FramingError, messages::NetError};

    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        show_one_file(&ui);
        let target = CommittedDetail::capture(&ui).expect("committed");
        let directory = tempfile::tempdir().expect("a folder");
        let path = directory.path().join("a.pdf");
        let export = approved_export(target.clone(), &path);
        let dropped = LibraryClientError::from(NetError::Framing(FramingError::TruncatedFrame));
        let lost = format!("Could not reach the remote library: {dropped}");
        for (request_error, sentence) in [
            (dropped, lost.as_str()),
            (LibraryClientError::WorkerError("No file to send.".into()), "No file to send."),
        ] {
            let answer = read_and_write(&export, |_| {
                Err(anyhow::Error::new(request_error).context("while fetching the attachment"))
            });
            assert_eq!(
                told(&ui, || land_export(&ui, &target, Ok(answer))),
                error(sentence)
            );
            assert_eq!(ui.global::<LibraryModel>().get_detail_status(), sentence);
            assert!(!path.exists());
        }
    });
}

#[test]
fn the_result_is_told_whatever_is_selected() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        show_one_file(&ui);
        let target = CommittedDetail::capture(&ui).expect("committed");
        let model = ui.global::<LibraryModel>();
        let saved = "Saved 'a.pdf' to x";
        let refused = "'a.pdf' was not exported: no";
        let land = |answer: Result<Result<String, ExportFailure>, Lost>| {
            told(&ui, || land_export(&ui, &target, answer))
        };
        let success = (saved.to_owned(), "success".to_owned());

        assert_eq!(land(Ok(Ok(saved.to_owned()))), success);
        assert_eq!(model.get_detail_status(), saved);
        assert_eq!(land(Ok(Err(ExportFailure::Write(refused.to_owned())))), error(refused));
        assert_eq!(model.get_detail_status(), refused);
        assert_eq!(
            land(Err(Lost::Panicked)),
            error("The file could not be exported: the work stopped because of an internal error.")
        );

        DetailRequest::begin(&ui, 8);
        assert_eq!(land(Ok(Ok(saved.to_owned()))), success);
        assert_eq!(land(Ok(Err(ExportFailure::Write(refused.to_owned())))), error(refused));
        assert_eq!(model.get_detail_status(), "");
    });
}

#[test]
fn a_refused_export_or_check_thread_is_told() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let directory = tempfile::tempdir().expect("private vault");
        let db = library_at(&directory.path().join("vault.db"));
        show_one_file(&ui);
        let committed = || CommittedDetail::capture(&ui).expect("committed");
        let lost = || Lost::NotStarted("refused by the UI harness".into());

        let pick = || PickedAttachment {
            target: committed(),
            attachment_id: 11,
            file_name: "a.pdf".to_owned(),
            source: Arc::new(Mutex::new(LibrarySource::Local)),
            original_source: LibrarySource::Local,
            db: Arc::clone(&db),
            turn: begin_export(&ui).expect("no other export is open"),
        };
        assert_eq!(
            told(&ui, || land_check(&ui, pick(), Err(lost()))),
            error(
                "The export could not start: the worker thread could not be created (refused \
                 by the UI harness)."
            )
        );
        let refusal = "'a.pdf' was not exported: x.";
        assert_eq!(
            told(&ui, || land_check(&ui, pick(), Ok(Err(refusal.to_owned())))),
            error(refusal)
        );
        let waiting = pick();
        DetailRequest::begin(&ui, 8);
        assert_eq!(
            told(&ui, || land_check(&ui, waiting, Ok(Ok((None, None))))),
            error(SELECTION)
        );

        // Last: without an event loop the refused start never lands, so its turn stays taken.
        show_one_file(&ui);
        let path = directory.path().join("out.pdf");
        let export = approved_export(committed(), &path);
        let fault = refuse_next_thread("library-attachment-export");
        let turn = begin_export(&ui).expect("every pick gave its turn back");
        run_export(&ui, export, turn, |_| Ok(Vec::new()));
        assert!(fault.reached());
        assert!(!path.exists());
        let target = committed();
        assert_eq!(
            told(&ui, || land_export(&ui, &target, Err(lost()))),
            error(
                "The file could not be exported: the worker thread could not be created \
                 (refused by the UI harness)."
            )
        );
    });
}
