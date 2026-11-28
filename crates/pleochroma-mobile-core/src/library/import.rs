//! Importing picked files into the library.
//!
//! The same pipeline as the desktop importer, over bytes instead of paths: classify each
//! file, read it with the vault's bytes-in importer (`local::import_bytes`: `.psdd`, `.asc`,
//! `.gem`/`.gcs` converted to `.asc` with the original kept beside
//! it), measure the proportions and shape from the solved planes, and store the row in one
//! transaction. The parse and the measuring run outside the database lock and inside
//! `catch_unwind`: one bad file becomes one `failed` entry, never a dead worker.
//!
//! # Duplicates
//!
//! A file is a duplicate when its bytes were already seen in this call, or when the
//! library already holds an entry with the same `local://<file name>` url (names that differ
//! only in letter case or Unicode form are the same name) whose stored design file has exactly
//! these bytes. The same name with different bytes is decided by [`local::reconcile_import`]:
//! a newer version of the stored design replaces the entry (the desktop's rule; a hand-edited
//! field keeps its value, the cached previews are dropped) and counts as added, and a file that
//! is another design under a taken name is stored under the next free `name (2)` beside the
//! first, counts as added and is counted in [`ImportReport::renamed`] too.
//!
//! A name a synced design already has (the paired computer's own `local://` imports) is taken
//! in the same way: that design is written only by the sync, so the file is stored under the
//! next free `name (2)`, and importing it again is then a duplicate of that copy.

use std::{
    cell::Cell,
    collections::HashSet,
    panic::{AssertUnwindSafe, catch_unwind},
};

use pleochroma_editor::files::InputFileKind;
use pleochroma_formats::native::sha256_hex;
use pleochroma_vault::{
    db::sqlite::Database,
    local::{self, ImportFailure, ImportKind, ImportStage, ImportTarget, ImportedAsc},
};
use pleochroma_web_core::input::MAX_DESIGN_FILE_BYTES;
use tracing::warn;

use super::{
    ImportReport, LibraryHandle,
    handle::db_error,
    measure::{apply_measured_metadata, fill_designer_info},
    search::is_live_mirror,
};
use crate::platform::PickedFile;

/// One file to import.
struct Job {
    kind: InputFileKind,
    file: PickedFile,
}

/// What storing one parsed design came to.
enum Stored {
    /// A new entry, or a newer version of the entry of the same design.
    Added,
    /// The file was another design under a taken name: a new entry under the next free
    /// numbered name.
    AddedUnderNewName,
    Duplicate,
}

impl LibraryHandle {
    /// Imports the picked files (`.psdd`, `.asc`, `.gem`, `.gcs`).
    /// See the module docs for what a duplicate is. Blocks while parsing, measuring and storing.
    #[must_use]
    pub fn import(&self, files: Vec<PickedFile>) -> ImportReport {
        let mut report = ImportReport::default();
        let jobs = plan(files, &mut report.failed);
        let mut seen: HashSet<String> = HashSet::new();
        for mut job in jobs {
            let name = job.file.display_name.clone();
            if !seen.insert(sha256_hex(&job.file.bytes)) {
                report.duplicates += 1;
                continue;
            }
            // A synced design is written only by the sync: a file named like one is stored
            // under the next name that no synced design uses.
            match self.name_clear_of_synced(&name) {
                Ok(free) => job.file.display_name = free,
                Err(message) => {
                    report.failed.push((name, message));
                    continue;
                }
            }
            let parsed = match catch_unwind(AssertUnwindSafe(|| parse_job(&job))) {
                Ok(Ok(parsed)) => parsed,
                Ok(Err(message)) => {
                    report.failed.push((name, message));
                    continue;
                }
                Err(payload) => {
                    let message = format!(
                        "This file could not be processed ({}).",
                        panic_text(payload.as_ref())
                    );
                    report.failed.push((name, message));
                    continue;
                }
            };
            match self.store_imported(parsed) {
                Ok(Stored::Added) => report.added += 1,
                Ok(Stored::AddedUnderNewName) => {
                    report.added += 1;
                    report.renamed += 1;
                }
                Ok(Stored::Duplicate) => report.duplicates += 1,
                Err(message) => report.failed.push((name, message)),
            }
        }
        if report.added > 0 {
            self.bump();
        }
        report
    }

    /// `file_name`, or `<stem> (2).<ext>` and so on, whichever no synced design has for its
    /// `local://` url: the computer's own imports are `local://` designs here too, and an
    /// import must never replace one. A name only a design of the user's own has stays, so a
    /// re-import of the same file still finds its row (a duplicate when the bytes match).
    fn name_clear_of_synced(&self, file_name: &str) -> Result<String, String> {
        let database = self.lock();
        for number in 1..=999_u32 {
            let candidate = local::numbered_name(file_name, number);
            if !is_live_mirror(&database, &format!("local://{candidate}")) {
                return Ok(candidate);
            }
        }
        drop(database);
        Err("Too many designs in the library share this name.".to_owned())
    }

    /// Writes one parsed design: a new row, a replacement of the row of the same design
    /// stored under the same file name (a byte-identical file is a duplicate and writes
    /// nothing), or, for another design under a taken name, a new row under the next free
    /// numbered name.
    ///
    /// The row is found with `local_entry_id_for_file_name` and the file settled against it with
    /// [`local::reconcile_import`]. The fields the file supplies are taken before the merge
    /// ([`local::supplied_fields`]) and stored with the design in one transaction
    /// (`save_design_with_extras`), so a failure in the tags or marks fails the whole import
    /// instead of leaving a half-written row.
    fn store_imported(&self, parsed: ImportedAsc) -> Result<Stored, String> {
        let ImportedAsc {
            mut entry,
            mut detail,
            derived_from_entry_id,
            extras,
        } = parsed;
        let supplied = local::supplied_fields(&entry, &detail);
        let database = self.lock();
        let file_name = entry
            .url
            .strip_prefix("local://")
            .unwrap_or(&entry.url)
            .to_owned();
        let existing = existing_record(&database, &file_name)?;
        let (entry, detail, replaced, renamed) =
            match local::reconcile_import(&mut entry, &mut detail, existing.as_ref(), true) {
                ImportTarget::Identical => return Ok(Stored::Duplicate),
                ImportTarget::Absent => (entry, detail, false, false),
                ImportTarget::Replaced => {
                    // The row found may spell the name in another letter case or Unicode form:
                    // it is that row that is written.
                    if let Some(row) = &existing {
                        entry.url.clone_from(&row.url);
                    }
                    (entry, detail, true, false)
                }
                ImportTarget::OtherDesign => {
                    // Another design under a taken name stays beside the first. Nothing was
                    // changed in `entry` and `detail`; the file goes in under a free name, where
                    // no row exists to settle it against.
                    let free = free_name(&database, &file_name)?;
                    let moved = ImportedAsc {
                        entry,
                        detail,
                        derived_from_entry_id,
                        extras: local::ImportedExtras::default(),
                    }
                    .renamed(&free);
                    (moved.entry, moved.detail, false, true)
                }
            };
        let id = database
            .save_design_with_extras(&entry, &detail, &extras, supplied, local::LOCAL_SOURCE_ID)
            .map_err(db_error("The design could not be stored"))?;
        if replaced {
            invalidate_caches(&database, id);
        } else if let Some(source) = derived_from_entry_id {
            record_provenance(&database, id, source);
        }
        drop(database);
        if replaced {
            self.remove_thumbs(id);
        }
        Ok(if renamed {
            Stored::AddedUnderNewName
        } else {
            Stored::Added
        })
    }
}

/// The stored record of the design file `file_name`, if the library holds one.
fn existing_record(
    database: &Database,
    file_name: &str,
) -> Result<Option<pleochroma_vault::model::entry::FullDiagramRecord>, String> {
    let Some(id) = database
        .local_entry_id_for_file_name(file_name)
        .map_err(db_error("The library could not be checked for the file"))?
    else {
        return Ok(None);
    };
    database
        .get_diagram_full(id)
        .map_err(db_error("The stored design could not be read"))
}

/// The first of `file_name`, `name (2)`, `name (3)` and so on that no entry of the library has.
fn free_name(database: &Database, file_name: &str) -> Result<String, String> {
    let lookup_failed = Cell::new(false);
    let free = local::free_local_name(file_name, |candidate| {
        database
            .local_entry_id_for_file_name(candidate)
            .map_or_else(
                |_| {
                    lookup_failed.set(true);
                    true
                },
                |id| id.is_some(),
            )
    });
    if lookup_failed.get() {
        return Err("The library could not be checked for a free file name.".to_owned());
    }
    free.ok_or_else(|| "Too many designs in the library share this name.".to_owned())
}

/// Sorts the picked files into import jobs; files that cannot be imported at all are
/// pushed onto `failed` with the reason.
fn plan(files: Vec<PickedFile>, failed: &mut Vec<(String, String)>) -> Vec<Job> {
    const MIB: f64 = 1024.0 * 1024.0;
    let mut designs: Vec<(InputFileKind, PickedFile)> = Vec::new();
    for file in files {
        let name = file.display_name.clone();
        if file.bytes.len() as u64 > MAX_DESIGN_FILE_BYTES {
            failed.push((
                name,
                format!(
                    "This file is {:.1} MiB; design files are limited to {} MiB.",
                    file.bytes.len() as f64 / MIB,
                    MAX_DESIGN_FILE_BYTES / (1024 * 1024)
                ),
            ));
            continue;
        }
        match InputFileKind::classify(&name, &file.bytes) {
            Some(InputFileKind::Hdr) => {
                failed.push((name, "This is an environment map, not a design.".to_owned()));
            }
            Some(kind) => designs.push((kind, file)),
            None => failed.push((
                name,
                "This is not a file type Pleochroma imports (.psdd, .asc, .gem, .gcs).".to_owned(),
            )),
        }
    }
    designs
        .into_iter()
        .map(|(kind, file)| Job { kind, file })
        .collect()
}

/// Parses and measures one job with the vault's bytes-in importer.
///
/// The measuring and the designer line run once the attachments are as they will be stored
/// (a converted `.gem`/`.gcs` is measured from its generated `.asc`).
fn parse_job(job: &Job) -> Result<ImportedAsc, String> {
    let kind = match job.kind {
        InputFileKind::Design => ImportKind::Design,
        InputFileKind::Gem => ImportKind::Gem,
        InputFileKind::Gcs => ImportKind::Gcs,
        _ => ImportKind::Asc,
    };
    local::import_bytes(
        job.file.display_name.as_str(),
        kind,
        job.file.bytes.as_slice(),
        None,
        |_| {},
        |detail| {
            apply_measured_metadata(detail);
            fill_designer_info(detail);
        },
    )
    .map(|imported| imported.parsed)
    .map_err(failure_text)
}

/// How a failed read reads to the person who picked the file.
fn failure_text(failure: ImportFailure) -> String {
    let ImportFailure { stage, message } = failure;
    match stage {
        ImportStage::Design => format!("This design file cannot be read: {message}"),
        ImportStage::Asc => format!("This .asc file cannot be read: {message}"),
        ImportStage::Convert => format!("This file cannot be converted: {message}"),
        ImportStage::ConvertedSchedule => {
            format!("The converted schedule cannot be read: {message}")
        }
    }
}

/// Deletes the cached previews, tilt curves, solid extents and solid hull of `id` in one
/// transaction: they describe the geometry a replacement just overwrote. Logged, not
/// propagated: the import itself succeeded.
pub(super) fn invalidate_caches(database: &Database, id: i64) {
    if let Err(error) = database.invalidate_design_caches(id) {
        warn!("Library: could not drop the stale caches of entry #{id}: {error}");
    }
}

/// Records `id` as derived from `source`, the entry a footnote inside the imported file
/// names, once that entry is confirmed to still exist.
fn record_provenance(database: &Database, id: i64, source: i64) {
    match database.get_diagram_full(source) {
        Ok(Some(_)) => {
            if let Err(error) = database.set_derived_from_entry_id(id, Some(source)) {
                warn!(
                    "Library import: could not record entry #{id} as derived from #{source}: {error}"
                );
            }
        }
        // The source is gone: leave the provenance unset.
        Ok(None) => {}
        Err(error) => {
            warn!("Library import: could not check source entry #{source}: {error}");
        }
    }
}

/// The text of a caught panic payload.
pub(super) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown error".to_owned())
}
