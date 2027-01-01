//! Publishes a library export: the destination is approved on the UI thread, then the file is
//! built and written on a worker.
//!
//! The destination goes through the editor's checked publisher ([`AttachmentDestination`]): the
//! cutter confirms an overwrite, the catalogue file and its sidecars are refused, and the bytes
//! are staged in an exclusively created sibling and renamed over the target only when complete.
//! A conversion that fails, a full disk or a destination that changed leaves an existing file as
//! it was, and success is reported only after the file was published.
//!
//! The export is bound to the catalogue state its record was read from ([`ExportBinding`]): the
//! window's own vault and the exact catalogue row. The window thread compares only vault
//! identities; the row is read on a worker before the overwrite is approved and again
//! immediately before the bytes are written, so a row edited by another connection or a vault
//! file replaced in between publishes nothing.
//!
//! The selection is checked until the write starts. After that the result is always reported.

use crate::gui::messages::MessageKind;
use super::{
    super::{
        row_write::{self, RowRevision},
        status::{self, StatusOwner},
    },
    export::{LibraryExport, NOT_EXPORTED, still_selected},
    export_turn::ExportTurn,
};
use crate::{
    MainWindow,
    gui::{
        background::{self, Lost},
        editor::native_io::{AttachmentDestination, approve_attachment_destination},
        show_toast, vault_desk,
        vault_write::{VaultChanged, VaultWriter},
    },
};
use pleochroma_vault::{db::sqlite::Database, model::entry::FullDiagramRecord};
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use tracing::warn;

/// The refusal when the catalogue row or the vault moved after the export read the record.
const CHANGED_SENTENCE: &str =
    "The design or the library changed during the export, so nothing was written. Export it again.";

/// What a build produced: the file's bytes and the sentence that reports it, given the name of
/// the destination it was published to.
pub(super) struct BuiltExport {
    pub(super) bytes: Vec<u8>,
    pub(super) success: Box<dyn FnOnce(&str) -> String + Send>,
}

/// Why the export's row could not be confirmed.
#[derive(Debug)]
pub(super) enum ExportRefusal {
    /// The row or the library is no longer the one that was read.
    Changed,
    /// The library could not be asked.
    Failed(String),
}

impl fmt::Display for ExportRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed => formatter.write_str(CHANGED_SENTENCE),
            Self::Failed(error) => write!(
                formatter,
                "The library could not be read, so nothing was written: {error}"
            ),
        }
    }
}

/// What binds an export to the catalogue it was read from: the writer bound to the library
/// and the exact catalogue row at the read. A different library or a changed row refuses the
/// publication before any byte reaches the destination.
pub(super) struct ExportBinding {
    writer: VaultWriter,
    row: RowRevision,
    /// The open catalogue file, which an export must never overwrite.
    vault_path: Option<PathBuf>,
}

impl ExportBinding {
    /// Reads design `id` and its row in one snapshot and binds the library `db` belongs to;
    /// `None` when there is no such design. Runs on the read worker.
    ///
    /// # Errors
    ///
    /// The error of the bind, of the snapshot or of a read.
    pub(super) fn read(
        db: &Database,
        id: i64,
    ) -> anyhow::Result<Option<(FullDiagramRecord, Self)>> {
        let writer = row_write::bind(db)?;
        let vault_path = db.path().map(PathBuf::from);
        let (row, record) = db.in_read_snapshot_with(|db, conn| -> anyhow::Result<_> {
            Ok((RowRevision::read(conn, id)?, db.get_diagram_full(id)?))
        })??;
        Ok(row.zip(record).map(|(row, record)| {
            let binding = Self {
                writer,
                row,
                vault_path,
            };
            (record, binding)
        }))
    }

    /// The catalogue row the export was read from, for the caller's check against the record.
    pub(super) const fn row(&self) -> &RowRevision {
        &self.row
    }

    /// Refuses when the window's vault is not this export's vault, or when it has none, and
    /// says why. Compares identities only, so the window thread never waits for the database.
    fn check_window(&self) -> Result<(), String> {
        let window = vault_desk::expected_identity().map_err(|error| error.to_string())?;
        if window != self.writer.identity() {
            return Err(CHANGED_SENTENCE.to_string());
        }
        Ok(())
    }

    /// The worker's check: `db` is still this export's library and the row the export read is
    /// still the row in the catalogue.
    fn check_database(&self, db: &Arc<Mutex<Database>>) -> Result<(), ExportRefusal> {
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_export_vault_read();
        let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
        let row = self
            .writer
            .read(&guard, |conn| RowRevision::read(conn, self.row.id));
        drop(guard);
        match row {
            Ok(row) if row.as_ref() == Some(&self.row) => Ok(()),
            Ok(_) => Err(ExportRefusal::Changed),
            Err(error) if error.is::<VaultChanged>() => Err(ExportRefusal::Changed),
            Err(error) => {
                warn!("the library could not be read before an export: {error:#}");
                Err(ExportRefusal::Failed(format!("{error:#}")))
            }
        }
    }
}

/// Builds the export, checks the binding against the open catalogue and writes the bytes: the
/// worker's whole publication step. The binding is checked before the build and again
/// immediately before the write, so a row edited or a vault replaced while converting publishes
/// nothing, and a build or write error is returned as it is.
///
/// # Errors
///
/// The sentence of an [`ExportRefusal`], the build's message, or the write's.
pub(super) fn publish_bound(
    destination_name: &str,
    binding: &ExportBinding,
    db: &Arc<Mutex<Database>>,
    build: impl FnOnce() -> Result<BuiltExport, String>,
    write: impl FnOnce(&[u8]) -> Result<(), String>,
) -> Result<String, String> {
    let confirm = || {
        binding
            .check_database(db)
            .map_err(|refusal| refusal.to_string())
    };
    confirm()?;
    let export = build()?;
    confirm()?;
    write(&export.bytes)?;
    Ok((export.success)(destination_name))
}

/// Checks the row on a worker, asks about the destination on the UI thread (overwrite, the
/// catalogue's own files), then builds and publishes off it. A changed catalogue or a replaced
/// vault writes nothing. The selection is checked until the write starts. After that the result
/// is always reported.
pub(super) fn publish_export(
    ui: &MainWindow,
    dest_path: &Path,
    db: &Arc<Mutex<Database>>,
    export: LibraryExport,
    build: impl FnOnce() -> Result<BuiltExport, String> + Send + 'static,
) {
    if let Err(sentence) = export.binding.check_window() {
        show_toast(ui, &sentence, MessageKind::Error);
        return;
    }
    let LibraryExport {
        target,
        binding,
        turn,
    } = export;
    let db = Arc::clone(db);
    let checked_db = Arc::clone(&db);
    let dest_path = dest_path.to_path_buf();
    background::run_in_background(
        "library-export-check",
        ui,
        move || {
            let checked = binding
                .check_database(&checked_db)
                .map_err(|refusal| refusal.to_string());
            (binding, checked)
        },
        move |ui: &MainWindow, answer| match answer {
            Err(lost) => show_toast(ui, &lost.sentence(NOT_EXPORTED), MessageKind::Error),
            Ok((_, Err(sentence))) => show_toast(ui, &sentence, MessageKind::Error),
            Ok((binding, Ok(()))) => {
                let export = LibraryExport {
                    target,
                    binding,
                    turn,
                };
                ask_destination(ui, &dest_path, db, export, build);
            }
        },
    );
}

/// The window half of [`publish_export`] once the row was checked.
fn ask_destination(
    ui: &MainWindow,
    dest_path: &Path,
    db: Arc<Mutex<Database>>,
    export: LibraryExport,
    build: impl FnOnce() -> Result<BuiltExport, String> + Send + 'static,
) {
    if !still_selected(ui, &export.target) {
        return;
    }
    let vault_path = export.binding.vault_path.clone();
    approve_attachment_destination(ui, dest_path, vault_path, move |ui, destination| {
        if !still_selected(ui, &export.target) {
            return;
        }
        // The overwrite question may have stayed open while the window changed its vault; the
        // row is checked again on the worker before anything is written.
        if let Err(sentence) = export.binding.check_window() {
            show_toast(ui, &sentence, MessageKind::Error);
            return;
        }
        let LibraryExport { binding, turn, .. } = export;
        run_export(ui, db, binding, turn, destination, build);
    });
}

/// The worker half of [`publish_export`].
fn run_export(
    ui: &MainWindow,
    db: Arc<Mutex<Database>>,
    binding: ExportBinding,
    turn: ExportTurn,
    destination: AttachmentDestination,
    build: impl FnOnce() -> Result<BuiltExport, String> + Send + 'static,
) {
    background::run_in_background(
        "library-export",
        ui,
        move || {
            publish_bound(&destination.name(), &binding, &db, build, |bytes| {
                destination.write(bytes)
            })
        },
        move |ui: &MainWindow, answer| {
            report_write(ui, answer);
            drop(turn);
        },
    );
}

/// Tells how the write ended: in a message and in the Transfer line.
fn report_write(ui: &MainWindow, answer: Result<Result<String, String>, Lost>) {
    let (message, kind) = match background::settled(answer, NOT_EXPORTED) {
        Ok(message) => (message, MessageKind::Success),
        Err(message) => (message, MessageKind::Error),
    };
    status::set(ui, StatusOwner::Transfer, &message);
    show_toast(ui, &message, kind);
}

#[cfg(test)]
pub(super) mod tests;
