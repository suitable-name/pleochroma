//! Exporting a design's attached files, from either the local database or a
//! remote worker.

use crate::gui::messages::MessageKind;
use crate::{
    MainWindow,
    bridge::library::{
        client::{self as library_client, LibraryClientError},
        source::LibrarySource,
    },
    gui::{
        background::{self, Lost},
        editor::native_io::{AttachmentDestination, approve_attachment_destination},
        library::{
            local::{ExportTurn, begin_export},
            remote::client_refusal,
            status::{self, StatusOwner},
        },
        show_toast, vault_desk,
        vault_write::{VaultIdentity, VaultWriter},
    },
    settings::WorkerSettings,
};
use pleochroma_net::library::{LibraryRequest, LibraryResponse};
use pleochroma_vault::db::sqlite::Database;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// What the worker read before the picker opens: the writer a local export reads under (`None`
/// for a remote library, which reads through its worker) and the open catalogue file, which an
/// export must never overwrite.
pub(super) type ExportVault = (Option<VaultWriter>, Option<PathBuf>);

/// Reads [`ExportVault`] under the database lock, so call it off the UI thread. `window` is the
/// window's own vault for a local library.
///
/// # Errors
///
/// The sentence that says why `file_name` is not exported: the vault cannot be bound, or it is
/// not the window's own vault.
pub(super) fn export_vault(
    db: &Arc<Mutex<Database>>,
    window: Option<&VaultIdentity>,
    file_name: &str,
) -> Result<ExportVault, String> {
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_export_vault_read();
    let guard = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let vault_path = guard.path().map(PathBuf::from);
    let Some(window) = window else {
        return Ok((None, vault_path));
    };
    let writer = crate::gui::library::row_write::bind(&guard);
    drop(guard);
    match writer {
        Ok(writer) if *writer.identity() == *window => Ok((Some(writer), vault_path)),
        Ok(_) => Err(format!(
            "'{file_name}' was not exported: the library file was replaced since this window \
             opened it. Restart the program to read the new one."
        )),
        Err(error) => Err(format!("'{file_name}' was not exported: {error}.")),
    }
}

/// The sentence for a design whose coordinator (`coordinator`, its name) sent no revision.
pub(super) fn no_revision_sentence(file_name: &str, coordinator: &str) -> String {
    let coordinator = if coordinator.trim().is_empty() {
        "the coordinator"
    } else {
        coordinator
    };
    format!(
        "'{file_name}' cannot be exported: {coordinator} could not read the revision of this \
         design. Check the library on that computer."
    )
}

/// Exports the listed file `file_id` (`FileItem.id`) of the committed design `entry_id`: checks
/// the library, then asks for the destination. Every early end says why. While another export
/// is open it only says so.
pub fn export_diagram_file_via_source(
    ui: &MainWindow,
    db_mutex: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    entry_id: i64,
    file_id: &str,
) {
    if let Some(turn) = begin_export(ui) {
        export_attachment(ui, db_mutex, source, entry_id, file_id, turn);
    }
}

/// [`export_diagram_file_via_source`] for a caller that holds the window's export already.
pub(in crate::gui::library) fn export_attachment(
    ui: &MainWindow,
    db_mutex: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    entry_id: i64,
    file_id: &str,
    turn: ExportTurn,
) {
    use super::target::CommittedDetail;
    let Some(target) =
        CommittedDetail::capture(ui).filter(|target| target.request.entry_id == entry_id)
    else {
        show_toast(ui, SELECTION_SENTENCE, MessageKind::Error);
        return;
    };
    let Some((attachment_id, name)) = CommittedDetail::file(ui, file_id) else {
        show_toast(ui, SELECTION_SENTENCE, MessageKind::Error);
        return;
    };
    let file_name = name.to_string();
    let original_source = source
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if target.revision.len() == 64 && target.revision.bytes().all(|byte| byte == b'0') {
        let coordinator = original_source
            .worker()
            .map_or("", |worker| worker.name.as_str());
        let sentence = no_revision_sentence(&file_name, coordinator);
        show_toast(ui, &sentence, MessageKind::Error);
        return;
    }
    let window = if original_source == LibrarySource::Local {
        match vault_desk::expected_identity() {
            Ok(window) => Some(window),
            Err(error) => {
                let sentence = format!("'{file_name}' was not exported: {error}.");
                show_toast(ui, &sentence, MessageKind::Error);
                return;
            }
        }
    } else {
        None
    };
    let db = Arc::clone(db_mutex);
    let checked_name = file_name.clone();
    let pick = PickedAttachment {
        target,
        attachment_id,
        file_name,
        source: Arc::clone(source),
        original_source,
        db: Arc::clone(db_mutex),
        turn,
    };
    background::run_in_background(
        "library-attachment-check",
        ui,
        move || export_vault(&db, window.as_deref(), &checked_name),
        move |ui, answer| land_check(ui, pick, answer),
    );
}

/// Lands the library check: the picker opens, or the cutter reads why it does not.
pub(super) fn land_check(
    ui: &MainWindow,
    pick: PickedAttachment,
    answer: Result<Result<ExportVault, String>, Lost>,
) {
    match background::settled(answer, "The export could not start") {
        Err(sentence) => show_toast(ui, &sentence, MessageKind::Error),
        Ok(_) if !pick.target.is_current(ui) => {
            show_toast(ui, SELECTION_SENTENCE, MessageKind::Error);
        }
        Ok(vault) => pick_destination(ui, pick, vault),
    }
}

/// What the cutter is told when the selection moved on while the export waited.
const SELECTION_SENTENCE: &str =
    "The library selection changed. Choose the attachment again.";

/// One attachment export on its way to the picker.
pub(super) struct PickedAttachment {
    pub(super) target: super::target::CommittedDetail,
    pub(super) attachment_id: i64,
    pub(super) file_name: String,
    pub(super) source: Arc<Mutex<LibrarySource>>,
    pub(super) original_source: LibrarySource,
    pub(super) db: Arc<Mutex<Database>>,
    /// The window's one export; it ends when the pick is dropped.
    pub(super) turn: ExportTurn,
}

/// Opens the picker, asks about the destination and starts the read.
fn pick_destination(ui: &MainWindow, pick: PickedAttachment, (writer, vault_path): ExportVault) {
    let PickedAttachment {
        target,
        attachment_id,
        file_name,
        source,
        original_source,
        db,
        turn,
    } = pick;
    let extension = std::path::Path::new(&file_name)
        .extension()
        .and_then(|ext| ext.to_str());
    let request = crate::gui::pickers::PickerRequest {
        kind: crate::gui::pickers::PickerKind::SaveNewFile,
        title: None,
        filters: extension
            .map_or_default(|ext| vec![crate::gui::pickers::PickerFilter::single(ext.to_owned())]),
        default_file_name: Some(crate::gui::library::local::export_file_name(&file_name)),
        start_at: Some(crate::gui::exports_folder::exports_folder()),
    };
    crate::gui::pickers::pick(ui, request, move |ui, dest_path| {
        let Some(dest_path) = dest_path else { return };
        let current = source
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *current != original_source || !target.is_current(ui) {
            show_toast(ui, SELECTION_SENTENCE, MessageKind::Error);
            return;
        }
        drop(current);
        approve_attachment_destination(ui, &dest_path, vault_path, move |ui, destination| {
            if !target.is_current(ui) {
                show_toast(ui, SELECTION_SENTENCE, MessageKind::Error);
                return;
            }
            let export = AttachmentExport {
                target,
                attachment_id,
                file_name,
                destination,
            };
            if let Some(writer) = writer {
                run_export(ui, export, turn, read_local_attachment(db, writer));
            } else if let LibrarySource::Remote(worker) = original_source {
                read_remote_attachment(ui, worker, export, turn);
            }
        });
    });
}

/// One approved export: what to read and where to write it.
pub(super) struct AttachmentExport {
    pub(super) target: super::target::CommittedDetail,
    pub(super) attachment_id: i64,
    pub(super) file_name: String,
    pub(super) destination: AttachmentDestination,
}

/// The read of a local export, for [`run_export`].
fn read_local_attachment(
    db: Arc<Mutex<Database>>,
    writer: VaultWriter,
) -> impl FnOnce(&AttachmentExport) -> anyhow::Result<Vec<u8>> + Send + 'static {
    move |export: &AttachmentExport| {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        writer.read(&db, |conn| {
            attachment_of_committed_row(
                conn,
                &export.target,
                export.attachment_id,
                &export.file_name,
            )
        })
    }
}

/// The bytes of attachment `attachment_id` named `file_name`, read only when the stored row is
/// still the committed `target` (same URL and revision) and the attachment belongs to it.
pub(super) fn attachment_of_committed_row(
    conn: &rusqlite::Connection,
    target: &super::target::CommittedDetail,
    attachment_id: i64,
    file_name: &str,
) -> anyhow::Result<Vec<u8>> {
    use crate::gui::library::row_write::RowRevision;
    let id = target.request.entry_id;
    let row = RowRevision::read(conn, id)?
        .ok_or_else(|| anyhow::anyhow!("The design no longer exists"))?;
    anyhow::ensure!(
        target.revision == super::target::local_revision(row.updated_at).as_str()
            && target.url == row.url.as_str(),
        "The design changed while exporting the attachment"
    );
    Database::attachment_for_export(conn, id, attachment_id, file_name)?
        .ok_or_else(|| anyhow::anyhow!("The design no longer has this file"))
}

fn read_remote_attachment(
    ui: &MainWindow,
    worker: WorkerSettings,
    export: AttachmentExport,
    turn: ExportTurn,
) {
    run_export(ui, export, turn, move |export| {
        let request = LibraryRequest::FetchDesign {
            entry_id: export.target.request.entry_id,
        };
        let verify = || -> anyhow::Result<()> {
            let result = library_client::request(&worker, &request)?;
            // One sound file of a design with damaged rows can still be exported.
            anyhow::ensure!(
                matches!(result, LibraryResponse::Design(record)
                    | LibraryResponse::IncompleteDesign { record, .. }
                    if record.entry_id == export.target.request.entry_id
                        && record.url == export.target.url.as_str()
                        && super::target::remote_revision(&record.version) == export.target.revision.as_str()
                        && record.attachments.iter().any(|file| file.id == export.attachment_id && file.name == export.file_name)),
                "The remote design changed while exporting the attachment"
            );
            Ok(())
        };
        verify()?;
        let result = library_client::request(
            &worker,
            &LibraryRequest::FetchAttachment {
                attachment_id: export.attachment_id,
            },
        )?;
        let LibraryResponse::Attachment { name, content } = result else {
            anyhow::bail!("The remote attachment is unavailable");
        };
        anyhow::ensure!(
            name == export.file_name,
            "The remote attachment has changed"
        );
        // FetchAttachment has no revision in its response. Verify that the
        // corresponding design and exact advertised file still exist.
        verify()?;
        Ok(content)
    });
}

/// Reads the approved export's bytes and writes them. Ends with one message, whatever is
/// selected by then.
pub(super) fn run_export(
    ui: &MainWindow,
    export: AttachmentExport,
    turn: ExportTurn,
    read: impl FnOnce(&AttachmentExport) -> anyhow::Result<Vec<u8>> + Send + 'static,
) {
    let target = export.target.clone();
    background::run_in_background(
        "library-attachment-export",
        ui,
        move || read_and_write(&export, read),
        move |ui, answer| {
            land_export(ui, &target, answer);
            drop(turn);
        },
    );
}

/// The failure of an attachment export. The typed read error travels back to the window.
#[derive(Debug)]
pub(super) enum ExportFailure {
    Read {
        file_name: String,
        error: anyhow::Error,
    },
    Write(String),
}

impl ExportFailure {
    /// The toast uses the same sentence as browsing for a remote request failure.
    pub(super) fn sentence(self) -> String {
        match self {
            Self::Read { file_name, error } => error
                .downcast_ref::<LibraryClientError>()
                .map_or_else(|| format!("'{file_name}' was not exported: {error}"), client_refusal),
            Self::Write(sentence) => sentence,
        }
    }
}

/// The worker's half of [`run_export`].
///
/// # Errors
///
/// The read or write failure, before it is turned into a toast.
pub(super) fn read_and_write(
    export: &AttachmentExport,
    read: impl FnOnce(&AttachmentExport) -> anyhow::Result<Vec<u8>>,
) -> Result<String, ExportFailure> {
    let name = &export.file_name;
    let bytes = read(export).map_err(|error| ExportFailure::Read {
        file_name: name.clone(),
        error,
    })?;
    export.destination.write(&bytes).map_err(ExportFailure::Write)?;
    Ok(format!("Saved '{name}' to {}", export.destination.name()))
}

/// Tells the outcome of an export. The status line is written only while the exported design is
/// still shown, because that line belongs to it.
pub(super) fn land_export(
    ui: &MainWindow,
    target: &super::target::CommittedDetail,
    answer: Result<Result<String, ExportFailure>, Lost>,
) {
    let answer = answer.map(|result| result.map_err(ExportFailure::sentence));
    let (message, kind) = match background::settled(answer, "The file could not be exported") {
        Ok(message) => (message, MessageKind::Success),
        Err(message) => (message, MessageKind::Error),
    };
    if target.is_current(ui) {
        status::set(ui, StatusOwner::Detail, &message);
    }
    show_toast(ui, &message, kind);
}
