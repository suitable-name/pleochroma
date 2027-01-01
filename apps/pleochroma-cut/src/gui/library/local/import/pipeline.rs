//! The parse-measure-save pipeline for import candidates.
//!
//! A candidate is an `.asc` (with its optional `.psdd`), a `.gem`/`.gcs` converted to `.asc`,
//! or a stand-alone `.psdd`. Each becomes a saved catalogue row. [`import_plan`] runs a batch.

#[cfg(test)]
use super::plan::{PlanRefusal, plan_import};
use super::{
    approval::{Approval, read_approved},
    listing::Listings,
    plan::{ImportPlan, PlannedFile},
    report::PickReport,
};
use crate::gui::library::own_writes;
use pleochroma_vault::{
    db::sqlite::{
        Database, FamilyGuard, FamilyRow, ImportEffect, ImportWrite, ProvenanceOutcome,
        StoredImport,
    },
    local,
    model::{angle::AngleSetting, detail::FacetingDiagramDetail, entry::FullDiagramRecord},
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use parse::{parse_candidate, warning_line};

mod parse;

#[cfg(test)]
thread_local! {
    /// The file name whose reading panics on this thread.
    pub(super) static PANIC_ON: std::cell::RefCell<Option<String>> =
        const { std::cell::RefCell::new(None) };
}

/// What one run did.
pub(super) struct RunOutcome {
    /// What the pick has done so far, this run included.
    pub(super) report: PickReport,
    /// The files left unwritten because the rows of their names changed after the question,
    /// planned again against the rows as they are now. The cutter is asked before they run.
    pub(super) conflicts: Option<Conflicts>,
}

/// What has to be asked about again.
pub(super) struct Conflicts {
    pub(super) plan: ImportPlan,
    /// One line per file of `plan`: its name and what changed.
    pub(super) changes: Vec<String>,
}

/// What [`save_imported_design`] decided about one candidate.
enum SaveResult {
    Saved(SavedDesign),
    /// The library holds the design already; nothing was written.
    Unchanged {
        id: i64,
    },
    /// The rows of the name are not the approved ones; nothing was written.
    Conflict {
        /// The rows as they are now.
        current: Vec<FamilyRow>,
        /// What differs from the approval, for the cutter.
        change: String,
    },
}

/// What [`save_imported_design`] did with one candidate.
struct SavedDesign {
    /// The `diagram_entries.id` the design was stored under.
    id: i64,
    /// Whether the file is the design a row already held, which it replaced.
    replaced: bool,
    /// The file name the design was stored under when another design held its own name; `None`
    /// when it kept its name.
    stored_as: Option<String>,
    /// A sentence for the import summary when the file's provenance stamp was refused or could
    /// not be verified (see [`provenance_sentence`]).
    provenance_note: Option<String>,
    /// The row as this import left it.
    row: FamilyRow,
}

/// Saves one parsed candidate into `db` and reports what became of it.
///
/// The rows of the file name are found with `Database::local_family_revisions` (the name,
/// its numbered siblings `round (2).asc` and these names in all four design kinds; a name that
/// differs only in letter case or in the Unicode form of an accented letter is the same name)
/// and the file is settled against them by `local::reconcile_import_among`. The rows in
/// `claimed` are those other files of this pick stand for: only a design file with such a
/// row's own `[meta].id` replaces it. A file that brings nothing its row does not hold writes
/// nothing ([`SaveResult::Unchanged`]), except when the angle table read from the same files
/// differs from the stored one: the row is then written again and keeps its caches. A newer
/// version of a design replaces its row, which may be a numbered one (the file is stored under
/// that row's name): its hand-edited fields keep their values, its cached previews, curves,
/// extents and hull are deleted, and it takes no `derived_from_entry_id` (it already is that
/// row). Another design under the same name is stored as a new row under the name
/// `local::free_local_name` finds, and `stored_as` says so. A fresh row takes
/// `derived_from_entry_id` only when that source row still exists.
///
/// The entry, the detail, the fields the file supplied, the row state its design file carries
/// (frosting, axis, finish, inclusions, tags and the two marks), the cache deletion, the
/// provenance link and the read of the row are one `Database::store_import` transaction, so a
/// failure leaves the old row and its side rows as they were.
///
/// # Errors
///
/// Returns the underlying `Database` error if a lookup or the write fails, an error when the
/// catalogue is not the one the question was asked about, and one when every numbered name for
/// a different design under a taken name is taken too.
fn save_imported_design(
    db: &Arc<Mutex<Database>>,
    parsed: local::ImportedAsc,
    file_name: &str,
    approval: &Approval<'_>,
    claimed: &PickReport,
) -> anyhow::Result<SaveResult> {
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut parsed = parsed;
    if db.catalogue_id()?.as_deref() != approval.vault {
        anyhow::bail!("the library changed after the files were checked; import them again");
    }
    // The row is read BEFORE the write, while its old detail still exists.
    // The whole numbered family of the name: `round.asc`, `round (2).asc`, ...
    let current = db.local_family_revisions(file_name)?;
    // Only the rows the cutter was asked about (or this import wrote itself) are written over.
    if !approval.covers(&current) {
        let change = approval.change_to(&current);
        return Ok(SaveResult::Conflict { current, change });
    }
    let mut family = Vec::new();
    for row in &current {
        family.extend(db.get_diagram_with_design_files(row.id)?);
    }
    // What the file itself states, before it is settled against the stored row.
    let supplied = local::supplied_fields(&parsed.entry, &parsed.detail);
    // The claimed rows of this family only, so that settling never walks every row of the pick.
    let claimed_here: Vec<i64> = current
        .iter()
        .map(|row| row.id)
        .filter(|&id| claimed.claims(id))
        .collect();
    let rules = local::SettleRules {
        skip_identical: true,
        by_id_only: &claimed_here,
    };
    let (target, existing) =
        local::reconcile_import_among(&mut parsed.entry, &mut parsed.detail, &family, &rules);
    let replaced = matches!(
        target,
        local::ImportTarget::Identical | local::ImportTarget::Replaced
    );
    // The row is keyed by its stored url, which may differ from this file's in letter case or
    // Unicode form, or be a numbered name of the family: the file is stored under the name of
    // the row it takes.
    if replaced && let Some(row_name) = existing.and_then(|row| row.url.strip_prefix("local://")) {
        parsed = parsed.renamed(row_name);
    }
    let mut stored_as = None;
    match target {
        local::ImportTarget::Absent | local::ImportTarget::Replaced => {}
        local::ImportTarget::Identical => {
            let Some(row) = existing else {
                anyhow::bail!("the design '{file_name}' in the library could not be read");
            };
            if !settle_identical(&mut parsed, row, &family, rules) {
                return Ok(SaveResult::Unchanged { id: row.entry_id });
            }
        }
        local::ImportTarget::OtherDesign => {
            let free = free_name_for(&db, file_name)?;
            parsed = parsed.renamed(&free);
            // A name that only a row of another kind shares is still free.
            stored_as = (free != file_name).then_some(free);
        }
    }
    let effect = match target {
        local::ImportTarget::Identical => ImportEffect::SameDesign,
        local::ImportTarget::Replaced => ImportEffect::NewDesign,
        local::ImportTarget::Absent | local::ImportTarget::OtherDesign => ImportEffect::New {
            stamp: parsed.source_stamp.as_ref(),
        },
    };
    let write = ImportWrite {
        entry: &parsed.entry,
        detail: &parsed.detail,
        extras: &parsed.extras,
        file_fields: supplied,
        source_id: local::LOCAL_SOURCE_ID,
        effect,
    };
    // The write checks the rows once more inside its own transaction. Only a row that keeps
    // its design is recorded as this window's own write of it.
    let written = match (effect, existing) {
        (ImportEffect::SameDesign, Some(row)) => {
            own_writes::keeping_design(&db, &[row.entry_id], || {
                write_over(&db, file_name, approval, &current, &write)
            })?
        }
        _ => write_over(&db, file_name, approval, &current, &write)?,
    };
    let source_title = unproved_source_title(&db, &written);
    drop(db);
    let stored = match written {
        Ok(stored) => stored,
        Err(conflict) => return Ok(conflict),
    };
    let provenance_note = stored
        .provenance
        .and_then(|outcome| provenance_sentence(outcome, file_name, source_title.as_deref()));
    Ok(SaveResult::Saved(SavedDesign {
        id: stored.id,
        replaced,
        stored_as,
        provenance_note,
        row: stored.row,
    }))
}

/// The title of the design that an unproved link of `written` names, for its sentence; `None`
/// for every other outcome and when the title cannot be read.
fn unproved_source_title(
    db: &Database,
    written: &Result<StoredImport, SaveResult>,
) -> Option<String> {
    let Ok(stored) = written else {
        return None;
    };
    if !matches!(stored.provenance, Some(ProvenanceOutcome::LinkedUnverified)) {
        return None;
    }
    db.get_derived_from_title(stored.id)
        .inspect_err(|e| tracing::warn!("Import: the source of a link cannot be read: {e}"))
        .ok()
        .flatten()
        .map(|(_, title)| title)
}

/// Whether a file identical to `row` still has something to write: the angle table read from
/// the same files differs from the stored one. The file is then settled against its row, which
/// an identical file was spared.
fn settle_identical(
    parsed: &mut local::ImportedAsc,
    row: &FullDiagramRecord,
    family: &[FullDiagramRecord],
    rules: local::SettleRules<'_>,
) -> bool {
    if !holds_identical_design_files(&parsed.detail, row)
        || same_angle_table(&parsed.detail.angle_settings_table, &row.angle_settings)
    {
        return false;
    }
    let unskipped = local::SettleRules {
        skip_identical: false,
        ..rules
    };
    local::reconcile_import_among(&mut parsed.entry, &mut parsed.detail, family, &unskipped);
    true
}

/// The first of `file_name` and its numbered names that no row has.
///
/// # Errors
///
/// Returns an error when every numbered name is taken; a name whose lookup fails counts as
/// taken.
fn free_name_for(db: &Database, file_name: &str) -> anyhow::Result<String> {
    local::free_local_name(file_name, |name| {
        !db.local_entry_id_for_file_name(name)
            .is_ok_and(|found| found.is_none())
    })
    .ok_or_else(|| anyhow::anyhow!("every numbered file name for '{file_name}' is already taken"))
}

/// Writes `write` while the rows of `file_name`'s family are still `seen`.
///
/// The inner `Err` is [`SaveResult::Conflict`] with the rows as they are now; nothing was
/// written then.
///
/// # Errors
///
/// Returns the underlying `Database` error if the write or the second read fails.
fn write_over(
    db: &Database,
    file_name: &str,
    approval: &Approval<'_>,
    seen: &[FamilyRow],
    write: &ImportWrite<'_>,
) -> anyhow::Result<Result<StoredImport, SaveResult>> {
    let guard = FamilyGuard {
        file_name,
        rows: seen,
    };
    if let Some(stored) = db.store_import(Some(guard), write)? {
        return Ok(Ok(stored));
    }
    let current = db.local_family_revisions(file_name)?;
    let change = approval.change_to(&current);
    Ok(Err(SaveResult::Conflict { current, change }))
}

/// Whether two angle tables show a cutter the same rows in the same order.
fn same_angle_table(fresh: &[AngleSetting], stored: &[AngleSetting]) -> bool {
    fresh.len() == stored.len()
        && fresh.iter().zip(stored).all(|(a, b)| {
            a.facet == b.facet
                && a.angle == b.angle
                && a.index == b.index
                && a.notes == b.notes
                && a.tool == b.tool
                && a.tool_line == b.tool_line
        })
}

#[cfg(test)]
pub fn import_native_for_test(
    db: &Arc<Mutex<Database>>,
    file_name: &str,
    text: &str,
) -> anyhow::Result<i64> {
    let (vault, rows) = {
        let guard = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        (guard.catalogue_id()?, guard.local_family_revisions(file_name)?)
    };
    let written = HashMap::new();
    let approval = Approval {
        vault: vault.as_deref(),
        approved: Some(&rows),
        written: &written,
    };
    let parsed = local::import_native_design(file_name, text.as_bytes())?;
    match save_imported_design(db, parsed, file_name, &approval, &PickReport::default())? {
        SaveResult::Saved(saved) if saved.replaced => Ok(saved.id),
        SaveResult::Saved(_) => anyhow::bail!("The import did not replace the original row"),
        SaveResult::Unchanged { .. } => anyhow::bail!("The import changed nothing"),
        SaveResult::Conflict { change, .. } => anyhow::bail!("Import approval changed: {change}"),
    }
}

/// Whether the import and the stored row have the same design files, name and bytes, in both
/// directions: a row that loses its `.psdd` to an import without one holds another design
/// even when its `.asc` is unchanged.
fn holds_identical_design_files(fresh: &FacetingDiagramDetail, stored: &FullDiagramRecord) -> bool {
    local::holds_same_file(fresh, stored)
        && stored
            .attached_files
            .iter()
            .filter(|file| local::is_design_file_name(&file.name))
            .all(|old| {
                fresh
                    .attached_files
                    .iter()
                    .any(|file| file.name == old.name && file.content == old.content)
            })
}

/// The sentence about the link to the source design the provenance stamp of `file_name` names.
///
/// The stamp is written by `gui::editor::native_io` into the file with the id, the catalogue's
/// identity and the row's design identity, and `Database::store_import` checks it against the
/// row of THIS catalogue; titles and file names are never matched. A stamp of another
/// catalogue or design is refused, an older stamp with the entry id alone is linked
/// unverified. `None` for a proved link and for a source design that no longer exists.
/// `title` is that of the source of an unproved link.
fn provenance_sentence(
    outcome: ProvenanceOutcome,
    file_name: &str,
    title: Option<&str>,
) -> Option<String> {
    match outcome {
        // Nothing to tell: the link is stored, or the design it names does not exist.
        ProvenanceOutcome::SourceGone | ProvenanceOutcome::Linked => None,
        ProvenanceOutcome::Refused => Some(format!(
            "{file_name}: not linked to a source, because the design it names belongs to \
             another library or is another design now"
        )),
        ProvenanceOutcome::LinkedUnverified => {
            let source = title.map_or_else(String::new, |title| format!(" to \"{title}\""));
            Some(format!(
                "{file_name}: linked{source} without proof, because the file names its source \
                 only by number"
            ))
        }
    }
}

/// Plans and imports `path` in one call, for tests: [`plan_import`], then [`import_plan`].
/// The app asks the cutter between the two; the tests that do not need the question use this.
#[cfg(test)]
pub(super) fn import_path(
    db: &Arc<Mutex<Database>>,
    path: &Path,
    recurse: bool,
    on_progress: impl FnMut(usize),
) -> RunOutcome {
    let stop = AtomicBool::new(false);
    let refused = |message: String| {
        let mut report = PickReport::default();
        report.failed.push(message);
        RunOutcome {
            report,
            conflicts: None,
        }
    };
    match plan_import(db, path, recurse, &stop) {
        Ok(plan) => import_plan(db, plan, PickReport::default(), &stop, on_progress),
        Err(PlanRefusal::Message(message)) => refused(message),
        Err(PlanRefusal::Stopped) => refused("stopped".to_owned()),
    }
}

/// [`import_path`], for tests outside the import: over `folder` without subfolders, giving
/// the ids it imported.
#[cfg(test)]
pub fn import_folder_for_test(db: &Arc<Mutex<Database>>, folder: &Path) -> Vec<i64> {
    import_path(db, folder, false, |_| {})
        .report
        .imported_ids()
        .to_vec()
}

/// Imports exactly the files of `plan`. `on_progress(done)` is called after each file, with
/// the number of files done so far. Always runs off the UI thread.
///
/// The folder is not scanned again, so the set is the one the cutter was asked about. A file or
/// design file whose content is no longer the planned one is skipped and listed as changed; a
/// name whose catalogue rows changed is not written and comes back in
/// [`RunOutcome::conflicts`] to be asked about again (see [`Approval`]).
///
/// `db` is locked only around each file's database work (the collision check and the
/// writes), never around file I/O, parsing, `.gem`/`.gcs` conversion or measuring. A
/// UI-thread callback that needs `db` therefore waits for one row's write at most.
///
/// `report` is what the runs before this one of the same pick did; this run adds to it. Like the
/// rows this run writes or finds unchanged, only a design file with their own id replaces the
/// rows it holds. `stop` is looked at before each file: a raised flag ends the run, and the
/// files not started are counted in the report.
pub(super) fn import_plan(
    db: &Arc<Mutex<Database>>,
    plan: ImportPlan,
    report: PickReport,
    stop: &AtomicBool,
    on_progress: impl FnMut(usize),
) -> RunOutcome {
    import_plan_observed(db, plan, report, stop, on_progress, |_| {})
}

/// [`import_plan`], telling `after_read` about each file once its approved bytes are in memory
/// and before they are parsed: from there on nothing is read from the disk again.
pub(super) fn import_plan_observed(
    db: &Arc<Mutex<Database>>,
    plan: ImportPlan,
    report: PickReport,
    stop: &AtomicBool,
    mut on_progress: impl FnMut(usize),
    mut after_read: impl FnMut(&Path),
) -> RunOutcome {
    let ImportPlan {
        origin,
        vault,
        files: candidates,
        problems,
        notes,
        invalid,
    } = plan;
    let total = candidates.len();
    let mut batch = Batch {
        report,
        ..Batch::default()
    };
    batch.report.unread.extend(problems);
    batch.report.left_out.extend(notes);
    batch.report.invalid.extend(invalid);
    let mut not_reached = 0;
    for (i, planned) in candidates.into_iter().enumerate() {
        if stop.load(Ordering::SeqCst) {
            not_reached = total - i;
            break;
        }
        batch.import_one(db, planned, vault.as_deref(), &mut after_read);
        on_progress(i + 1);
    }
    let Batch {
        mut report,
        written: _,
        mut conflicts,
        changes,
        listings: _,
    } = batch;
    // A stopped run asks no second question: those files were not imported.
    if stop.load(Ordering::SeqCst) {
        not_reached += conflicts.len();
        conflicts.clear();
    }
    report.not_reached += not_reached;
    let conflicts = (!conflicts.is_empty()).then(|| Conflicts {
        plan: ImportPlan {
            origin,
            vault,
            files: conflicts,
            problems: Vec::new(),
            notes: Vec::new(),
            invalid: Vec::new(),
        },
        changes,
    });
    RunOutcome { report, conflicts }
}

/// What a run has done so far.
///
/// The vault keys a local design by its bare file name (`local://<file_name>`), and
/// `diagram_entries.url` is UNIQUE. A file that is the design a row already holds replaces
/// that row; another design under the same name (`round.asc` from two folders, say) is stored
/// under a numbered name beside it. The report carries both into the summary.
#[derive(Default)]
struct Batch {
    /// What the pick has done, this run included.
    report: PickReport,
    /// The rows this run has written, as it left them: a later file of the same name may
    /// meet them.
    written: HashMap<i64, FamilyRow>,
    /// The files to ask about again, and what changed for each.
    conflicts: Vec<PlannedFile>,
    changes: Vec<String>,
    /// The listing of the folder the last file came from.
    listings: Listings,
}

impl Batch {
    /// Reads, parses and saves one planned file, noting what became of it.
    fn import_one(
        &mut self,
        db: &Arc<Mutex<Database>>,
        planned: PlannedFile,
        vault: Option<&str>,
        after_read: &mut impl FnMut(&Path),
    ) {
        let file_name = planned.name.clone();
        let input = match read_approved(&planned, &mut self.listings) {
            Ok(input) => input,
            Err(message) => {
                self.report.failed.push(message);
                return;
            }
        };
        let broken = input.invalid.is_some();
        self.report.invalid.extend(input.invalid);
        after_read(&planned.path);
        let (parsed, warnings) =
            match parse_candidate(&file_name, &input.bytes, input.design_file.as_ref()) {
                Ok(result) => result,
                Err(message) => {
                    self.report.failed.push(message);
                    return;
                }
            };
        let approval = Approval {
            vault,
            approved: planned.approved.as_deref(),
            written: &self.written,
        };
        match save_imported_design(db, parsed, &file_name, &approval, &self.report) {
            Ok(SaveResult::Saved(saved)) => {
                // The row is new to the set unless an earlier file brought it.
                let brought = self.report.claims(saved.id);
                self.report.record_written(saved.id);
                self.written.insert(saved.row.id, saved.row);
                self.report.notes.extend(saved.provenance_note);
                if !warnings.is_empty() {
                    tracing::info!("Import: '{file_name}' converted with notes: {warnings:?}");
                    self.report.notes.push(warning_line(&file_name, &warnings));
                }
                if let Some(stored_as) = saved.stored_as {
                    self.report
                        .renamed
                        .push(format!("{file_name} as {stored_as}"));
                } else if saved.replaced && brought {
                    // Not an update of a design the library held: this pick brought both.
                    self.report.notes.push(format!(
                        "{file_name}: two versions of one design; the newer file was kept"
                    ));
                } else if saved.replaced {
                    self.report.updated.push(file_name);
                }
            }
            Ok(SaveResult::Unchanged { id }) => {
                if !warnings.is_empty() {
                    self.report.notes.push(warning_line(&file_name, &warnings));
                }
                self.report.record_unchanged(id);
            }
            // A file that waits for an answer is in no list of the report.
            Ok(SaveResult::Conflict { current, change }) => {
                // The run that answers the question reads the design file again and names it.
                if broken {
                    self.report.invalid.pop();
                }
                self.changes.push(format!("{file_name}: {change}"));
                self.conflicts.push(PlannedFile {
                    approved: Some(current),
                    ..planned
                });
            }
            Err(e) => self
                .report
                .failed
                .push(format!("{file_name} (save error: {e})")),
        }
    }
}

#[cfg(test)]
mod tests;
