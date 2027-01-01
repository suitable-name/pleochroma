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

use pleochroma_editor::{files::InputFileKind, words::upper_first};
use pleochroma_formats::native::sha256_hex;
use pleochroma_vault::{
    db::sqlite::{Database, ImportEffect, ImportWrite, ProvenanceOutcome},
    local::{self, ImportKind, ImportTarget, ImportedAsc, ImportedBytes},
};
use pleochroma_web_core::input::MAX_DESIGN_FILE_BYTES;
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
        // The entries this call has written or found unchanged: only a design file with the
        // entry's own id replaces one of them.
        let mut settled: Vec<i64> = Vec::new();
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
            let ImportedBytes { parsed, warnings } =
                match catch_unwind(AssertUnwindSafe(|| parse_job(&job))) {
                    Ok(Ok(imported)) => imported,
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
            let stored = self.store_imported(parsed, &settled);
            if let Ok((_, _, id)) = &stored {
                settled.push(*id);
            }
            if matches!(stored, Ok((Stored::Added | Stored::AddedUnderNewName, _, _))) {
                report
                    .warnings
                    .extend(warnings.into_iter().map(|warning| (name.clone(), warning)));
            }
            match stored {
                Ok((Stored::Added, note, _)) => {
                    report.added += 1;
                    report
                        .warnings
                        .extend(note.map(|note| (name.clone(), note)));
                }
                Ok((Stored::AddedUnderNewName, note, _)) => {
                    report.added += 1;
                    report.renamed += 1;
                    report
                        .warnings
                        .extend(note.map(|note| (name.clone(), note)));
                }
                Ok((Stored::Duplicate, _, _)) => report.duplicates += 1,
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
    /// The rows are found with `local_family_for_file_name` (the name and its numbered siblings,
    /// in all four design kinds) and the file settled against them with
    /// [`local::reconcile_import_among`]; a numbered row that is the design is replaced under
    /// its own name. The fields the file supplies are taken before the merge
    /// ([`local::supplied_fields`]) and stored with the design by `Database::store_import`, in
    /// one transaction with the deletion of the caches of a replaced design and the link of a
    /// new one, so a failure anywhere fails the whole import and leaves the old design whole.
    ///
    /// A provenance stamp the file carries is checked against this library in that transaction;
    /// the sentence about a refused or unverified link ([`provenance_sentence`]) comes back
    /// with the result, and so is the id of the entry written or found. The entries in
    /// `settled` take only a design file with their own `[meta].id`.
    fn store_imported(
        &self,
        parsed: ImportedAsc,
        settled: &[i64],
    ) -> Result<(Stored, Option<String>, i64), String> {
        let ImportedAsc {
            mut entry,
            mut detail,
            source_stamp,
            extras,
            ..
        } = parsed;
        let supplied = local::supplied_fields(&entry, &detail);
        let database = self.lock();
        let file_name = entry
            .url
            .strip_prefix("local://")
            .unwrap_or(&entry.url)
            .to_owned();
        let family = family_records(&database, &file_name)?;
        let rules = local::SettleRules {
            skip_identical: true,
            by_id_only: settled,
        };
        let (target, existing) =
            local::reconcile_import_among(&mut entry, &mut detail, &family, &rules);
        let (entry, detail, replaced, renamed) = match target {
            ImportTarget::Identical => {
                return existing
                    .map(|row| (Stored::Duplicate, None, row.entry_id))
                    .ok_or_else(|| "The stored design could not be read.".to_owned());
            }
            ImportTarget::Absent => (entry, detail, false, false),
            ImportTarget::Replaced => {
                // The row found may spell the name in another letter case or Unicode form,
                // or be a numbered row of the family (`round (2).asc`): it is that row that
                // is written, under its own name.
                let mut moved = ImportedAsc {
                    entry,
                    detail,
                    derived_from_entry_id: None,
                    source_stamp: None,
                    extras: local::ImportedExtras::default(),
                };
                if let Some(row_name) = existing.and_then(|row| row.url.strip_prefix("local://")) {
                    moved = moved.renamed(row_name);
                }
                (moved.entry, moved.detail, true, false)
            }
            ImportTarget::OtherDesign => {
                // Another design under a taken name stays beside the first. Nothing was
                // changed in `entry` and `detail`; the file goes in under a free name, where
                // no row exists to settle it against.
                let free = free_name(&database, &file_name)?;
                // A name that only an entry of another kind shares is still free.
                let renamed = free != file_name;
                let moved = ImportedAsc {
                    entry,
                    detail,
                    derived_from_entry_id: None,
                    source_stamp: None,
                    extras: local::ImportedExtras::default(),
                }
                .renamed(&free);
                (moved.entry, moved.detail, false, renamed)
            }
        };
        let effect = if replaced {
            ImportEffect::NewDesign
        } else {
            ImportEffect::New {
                stamp: source_stamp.as_ref(),
            }
        };
        // Without a guard the write is never refused.
        let stored_row = database
            .store_import(
                None,
                &ImportWrite {
                    entry: &entry,
                    detail: &detail,
                    extras: &extras,
                    file_fields: supplied,
                    source_id: local::LOCAL_SOURCE_ID,
                    effect,
                },
            )
            .map_err(db_error("The design could not be stored"))?
            .ok_or_else(|| "The design could not be stored.".to_owned())?;
        let title = if matches!(stored_row.provenance, Some(ProvenanceOutcome::LinkedUnverified)) {
            match database.get_derived_from_title(stored_row.id) {
                Ok(source) => source.map(|(_, title)| title),
                Err(error) => {
                    tracing::warn!(id = stored_row.id, %error, "Could not read the imported design's source title");
                    None
                }
            }
        } else {
            None
        };
        drop(database);
        let note = stored_row
            .provenance
            .and_then(|outcome| provenance_sentence(outcome, title.as_deref()));
        if replaced {
            self.remove_thumbs(stored_row.id);
        }
        let stored = if renamed {
            Stored::AddedUnderNewName
        } else {
            Stored::Added
        };
        Ok((stored, note, stored_row.id))
    }
}

/// The stored records of the name family of `file_name` (`round.asc`, `round (2).asc`, ... in
/// all four design kinds), in family order.
fn family_records(
    database: &Database,
    file_name: &str,
) -> Result<Vec<pleochroma_vault::model::entry::FullDiagramRecord>, String> {
    let ids = database
        .local_family_for_file_name(file_name)
        .map_err(db_error("The library could not be checked for the file"))?;
    let mut records = Vec::with_capacity(ids.len());
    for id in ids {
        records.extend(
            database
                .get_diagram_with_design_files(id)
                .map_err(db_error("The stored design could not be read"))?,
        );
    }
    Ok(records)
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
                failed.push((name, "This is an HDR map, not a design.".to_owned()));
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
/// (a converted `.gem`/`.gcs` is measured from its generated `.asc`). The reader's warnings
/// about the file (a skipped line, an index that is not a number) travel with the design.
fn parse_job(job: &Job) -> Result<ImportedBytes, String> {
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
    // The phone shows the sentence on a line of its own.
    .map_err(|failure| upper_first(&failure.sentence()))
}

/// The sentence about the link to the design the provenance stamp names.
fn provenance_sentence(outcome: ProvenanceOutcome, title: Option<&str>) -> Option<String> {
    match outcome {
        ProvenanceOutcome::Linked | ProvenanceOutcome::SourceGone => None,
        ProvenanceOutcome::Refused => Some(
            "Not linked to a source, because the design it names belongs to another library or is another design now."
                .to_owned(),
        ),
        ProvenanceOutcome::LinkedUnverified => Some(title.map_or_else(
            || "Linked without proof, because the file names its source only by number.".to_owned(),
            |title| {
                format!(
                    "Linked to \"{title}\" without proof, because the file names its source only by number."
                )
            },
        )),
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

#[cfg(test)]
mod tests {
    use pleochroma_vault::db::sqlite::ProvenanceOutcome;

    use super::provenance_sentence;

    /// Every outcome of a provenance stamp has its words, or none.
    #[test]
    fn the_link_of_a_stamp_has_its_own_sentences() {
        use ProvenanceOutcome::{Linked, LinkedUnverified, Refused, SourceGone};

        let refused = "Not linked to a source, because the design it names belongs to another library or is another design now.";
        let cases = [
            (Linked, Some("Round"), None),
            (Linked, None, None),
            (SourceGone, Some("Round"), None),
            (SourceGone, None, None),
            (Refused, Some("Round"), Some(refused)),
            (Refused, None, Some(refused)),
            (
                LinkedUnverified,
                Some("Round"),
                Some("Linked to \"Round\" without proof, because the file names its source only by number."),
            ),
            (
                LinkedUnverified,
                None,
                Some("Linked without proof, because the file names its source only by number."),
            ),
        ];
        for (outcome, title, expected) in cases {
            let sentence = provenance_sentence(outcome, title);
            assert_eq!(sentence.as_deref(), expected, "{outcome:?}, {title:?}");
            if let Some(sentence) = sentence {
                assert!(!sentence.contains('#') && !sentence.contains("entry"));
            }
        }
    }
}
