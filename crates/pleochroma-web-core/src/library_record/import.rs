//! The import plan of the browser library: what importing one parsed file comes to, and the
//! file names the library holds (see the parent module's doc comment for the identity rules).

use std::collections::{HashMap, HashSet};

use pleochroma_vault::{
    local::{
        ImportTarget, ImportedAsc, SettleRules, design_attachment_position, family_place,
        file_name_key, free_local_name, native_design_attachment_position,
        reconcile_import_among, supplied_fields,
    },
    model::{FieldSet, entry::FullDiagramRecord, file::AttachedFile},
};

use super::{
    LibraryEntry, RECORD_VERSION, StoredFiles, design_attachment, design_id_for, list_item,
    local_file_name, normalize_tags,
};

/// What importing one parsed file into the library comes to.
#[derive(Debug, Clone)]
pub enum ImportPlan {
    /// The library already holds exactly this file under its url: write nothing.
    Identical {
        /// The existing entry's design id.
        design_id: String,
    },
    /// Write this entry and these attachments.
    Store(Box<StoreImport>),
    /// The file is another design than the one that holds its name, and the first 999 numbered
    /// names are all taken too: nothing is written.
    NoFreeName {
        /// The file's own name.
        file_name: String,
    },
}

/// The payload of [`ImportPlan::Store`].
#[derive(Debug, Clone)]
pub struct StoreImport {
    /// The entry to write (`item.id` is `0` for a new entry).
    pub entry: LibraryEntry,
    /// The attachments to write beside it.
    pub attachments: StoredFiles,
    /// An entry of the same design existed and is being replaced (its id, tags and ignored
    /// mark are kept; the metadata is settled by the vault's three rules).
    pub replaced: bool,
    /// The file arrived under a name another design holds and is stored under this numbered
    /// name instead (`round (2).asc`); `None` when it keeps its own name.
    pub renamed_to: Option<String>,
}

/// The file names the library's entries hold, for finding the entry of a name and for numbering
/// a name that is taken.
///
/// Two names are one name when the vault's `file_name_key` says so (letter case, Unicode form
/// of an accent). The page builds it once from the entries it read and keeps it up to date with
/// [`Self::record`] while it stores.
#[derive(Debug, Clone, Default)]
pub struct LocalNames {
    /// `file_name_key` of each name, with the design id of the entry that holds it.
    by_key: HashMap<String, String>,
    /// The design ids this run has stored or found unchanged: only a design file with the
    /// entry's own `[meta]` id replaces one of them.
    settled: HashSet<String>,
}

impl LocalNames {
    /// The names of `entries`.
    #[must_use]
    pub fn of_entries<'a>(entries: impl IntoIterator<Item = &'a LibraryEntry>) -> Self {
        let mut names = Self::default();
        for entry in entries {
            names.insert(entry);
        }
        names
    }

    /// Notes `entry` as stored: its design id now holds the name of its url, and no other name.
    pub fn record(&mut self, entry: &LibraryEntry) {
        self.by_key.retain(|_, id| *id != entry.design_id);
        self.insert(entry);
        self.settled.insert(entry.design_id.clone());
    }

    /// Notes that a file of this run was found unchanged in the entry `design_id`.
    pub fn note_unchanged(&mut self, design_id: &str) {
        self.settled.insert(design_id.to_owned());
    }

    fn insert(&mut self, entry: &LibraryEntry) {
        if entry.is_local() {
            self.by_key.insert(
                file_name_key(local_file_name(&entry.item.url)),
                entry.design_id.clone(),
            );
        }
    }

    /// The design id of the entry that holds `file_name`.
    #[must_use]
    pub fn design_id_of(&self, file_name: &str) -> Option<&str> {
        self.by_key
            .get(&file_name_key(file_name))
            .map(String::as_str)
    }

    /// The design ids of the entries of the name family of `file_name` (`round.asc`,
    /// `round (2).asc`, ... in all four design kinds), the file's own kind first, then by number
    /// and by design id.
    #[must_use]
    pub fn family(&self, file_name: &str) -> Vec<&str> {
        let mut found: Vec<_> = self
            .by_key
            .iter()
            .filter_map(|(key, id)| Some((family_place(file_name, key)?, id.as_str())))
            .collect();
        found.sort_unstable();
        found.into_iter().map(|(_, id)| id).collect()
    }

    /// Whether an entry holds `file_name`.
    #[must_use]
    pub fn is_taken(&self, file_name: &str) -> bool {
        self.design_id_of(file_name).is_some()
    }
}

/// The attachments of `files` that are design files (`.psdd`, `.asc`, `.gem`, `.gcs`): all the
/// vault's identity check reads, so a stored PDF or picture is not copied for it.
fn design_files(files: &[AttachedFile]) -> Vec<AttachedFile> {
    files
        .iter()
        .filter(|file| {
            native_design_attachment_position([file.name.as_str()]).is_some()
                || design_attachment_position([file.name.as_str()]).is_some()
        })
        .cloned()
        .collect()
}

/// `parsed` under the first numbered name that neither `names` nor `held` (the name of the
/// entry the file was found beside) holds; the file's own name when it gives up (every number
/// taken).
fn under_free_name(
    parsed: ImportedAsc,
    names: &LocalNames,
    held: Option<&str>,
) -> Result<ImportedAsc, String> {
    let file_name = local_file_name(&parsed.entry.url).to_owned();
    let held = held.map(file_name_key);
    let taken = |candidate: &str| {
        names.is_taken(candidate) || held.as_deref() == Some(file_name_key(candidate).as_str())
    };
    let free = free_local_name(&file_name, taken);
    free.map(|free| parsed.renamed(&free)).ok_or(file_name)
}

/// Settles a parsed import against the entry that holds its design.
///
/// `meta_id` is the design file's `[meta] id` (the web page parses it from the design);
/// a new entry is keyed by it, else by the url's UUID. `existing` is the entry the file may
/// replace with its attachments: the one the file's `[meta] id` names, else the one that holds
/// its file name ([`LocalNames::design_id_of`]). The vault's `reconcile_import` decides:
///
/// - the entry holds exactly this file and `skip_identical` is set: [`ImportPlan::Identical`];
/// - the file is the same design: the entry is replaced and keeps its id, so its side data stays
///   attached; a field in its `hand_edits` keeps its value (the title included), and a field
///   the last file supplied and this one lacks is cleared;
/// - the file is another design under a name the entry holds: it is stored as a new entry
///   under the first free numbered name (`round (2).asc`), `renamed_to` says which.
///
/// A file found by its id whose name another entry holds is stored under a free numbered name
/// the same way. The tags and marks of the file are added to an existing entry's (union of
/// tags, ignored and planner marks stay set), never removed.
#[must_use]
pub fn plan_import(
    parsed: ImportedAsc,
    meta_id: Option<&str>,
    existing: Option<(&LibraryEntry, &[AttachedFile])>,
    names: &LocalNames,
    now_ms: f64,
    skip_identical: bool,
) -> ImportPlan {
    let family: Vec<(&LibraryEntry, &[AttachedFile])> = existing.into_iter().collect();
    plan_import_among(parsed, meta_id, &family, names, now_ms, skip_identical)
}

/// [`plan_import`] against the whole numbered name family of the file.
///
/// `family` holds the
/// entries `round.asc`, `round (2).asc`, ... ([`LocalNames::family`]) or, for a file found by its
/// `[meta]` id, the one entry that id names. The vault's `reconcile_import_among` picks the entry
/// that holds the same file or is the same design; a file that is none of them is stored under
/// the first free numbered name, so importing the same folder twice adds no entry. An entry
/// found by name keeps its own name (`round (2).asc`) when it is replaced.
#[must_use]
pub fn plan_import_among(
    parsed: ImportedAsc,
    meta_id: Option<&str>,
    family: &[(&LibraryEntry, &[AttachedFile])],
    names: &LocalNames,
    now_ms: f64,
    skip_identical: bool,
) -> ImportPlan {
    let own_name = local_file_name(&parsed.entry.url).to_owned();
    let existing_name = family
        .first()
        .map(|(old, _)| local_file_name(&old.item.url));
    // The name belongs to an entry other than the one this file replaces.
    let held_by_other = names.is_taken(&own_name)
        && !family.iter().any(|(old, _)| {
            file_name_key(local_file_name(&old.item.url)) == file_name_key(&own_name)
        });
    let mut parsed = parsed;
    if held_by_other {
        parsed = match under_free_name(parsed, names, None) {
            Ok(renamed) => renamed,
            Err(file_name) => return ImportPlan::NoFreeName { file_name },
        };
    }
    // Before the merge, which fills the detail from the stored entry.
    let supplied = supplied_fields(&parsed.entry, &parsed.detail);
    let records: Vec<FullDiagramRecord> = family
        .iter()
        .map(|(old, files)| old.full_record(design_files(files)))
        .collect();
    let by_id_only: Vec<i64> = family
        .iter()
        .filter(|(old, _)| names.settled.contains(&old.design_id))
        .map(|(old, _)| old.item.id)
        .collect();
    let rules = SettleRules {
        skip_identical,
        by_id_only: &by_id_only,
    };
    let (mut target, found) =
        reconcile_import_among(&mut parsed.entry, &mut parsed.detail, &records, &rules);
    let mut existing = found
        .and_then(|row| records.iter().position(|record| std::ptr::eq(record, row)))
        .and_then(|position| family.get(position).copied());
    if target == ImportTarget::Replaced
        && !held_by_other
        && let Some((old, _)) = existing
        && family_place(&own_name, local_file_name(&old.item.url)).is_some()
    {
        // An entry of the name family keeps its own name, a numbered one included.
        parsed = parsed.renamed(local_file_name(&old.item.url));
    }
    if target == ImportTarget::OtherDesign {
        // Nothing was merged: the file is a design of its own, beside the entry that has its name.
        parsed = match under_free_name(parsed, names, existing_name) {
            Ok(renamed) => renamed,
            Err(file_name) => return ImportPlan::NoFreeName { file_name },
        };
        existing = None;
        target = ImportTarget::Absent;
    }
    if let (ImportTarget::Identical, Some((old, _))) = (target, existing) {
        return ImportPlan::Identical {
            design_id: old.design_id.clone(),
        };
    }
    let name = local_file_name(&parsed.entry.url);
    // An entry replaced under its own name (also a numbered one) was not renamed.
    let renamed_to = (name != own_name && (target != ImportTarget::Replaced || held_by_other))
        .then(|| name.to_owned());
    store_plan(
        parsed,
        existing,
        meta_id,
        now_ms,
        supplied,
        target == ImportTarget::Replaced,
        renamed_to,
    )
}

/// The name a diagram image is stored under when the file did not name it.
const DIAGRAM_IMAGE_FALLBACK_NAME: &str = "diagram-image";

/// The [`ImportPlan::Store`] of `parsed`: a new entry, or `existing` replaced (its id, tags and
/// marks kept, `supplied` as the file's fields).
fn store_plan(
    parsed: ImportedAsc,
    existing: Option<(&LibraryEntry, &[AttachedFile])>,
    meta_id: Option<&str>,
    now_ms: f64,
    supplied: FieldSet,
    replaced: bool,
    renamed_to: Option<String>,
) -> ImportPlan {
    let ImportedAsc {
        entry,
        mut detail,
        extras,
        ..
    } = parsed;
    let mut attachments = std::mem::take(&mut detail.attached_files);
    // The diagram image (lifted out of a design file by the vault) is kept as a file of its own
    // among the attachments, named by the light detail's `diagram_image_name`.
    if let Some(data) = detail
        .diagram_image_data
        .take()
        .filter(|data| !data.is_empty())
    {
        let name = detail
            .diagram_image_name
            .clone()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| DIAGRAM_IMAGE_FALLBACK_NAME.to_owned());
        if !attachments.iter().any(|file| file.name == name) {
            attachments.push(AttachedFile {
                name: name.clone(),
                url: String::new(),
                content: data,
            });
        }
        detail.diagram_image_name = Some(name);
    }
    let design_file = design_attachment(&attachments).map(|file| file.name.clone());

    let (design_id, id, added_ms, tags, ignored, planner_excluded) = match existing {
        Some((old, _)) => (
            old.design_id.clone(),
            old.item.id,
            old.added_ms,
            normalize_tags(old.tags.iter().chain(&extras.tags)),
            old.item.ignored || extras.ignored,
            old.planner_excluded || extras.planner_excluded,
        ),
        None => (
            design_id_for(&entry.url, meta_id),
            0,
            now_ms,
            normalize_tags(&extras.tags),
            extras.ignored,
            extras.planner_excluded,
        ),
    };
    let item_design_id = (!entry.design_id.is_empty()).then(|| entry.design_id.clone());
    let item = list_item(id, entry.title, entry.url, item_design_id, &detail, ignored);
    ImportPlan::Store(Box::new(StoreImport {
        entry: LibraryEntry {
            version: RECORD_VERSION,
            design_id,
            item,
            detail,
            tags,
            planner_excluded,
            added_ms,
            updated_ms: now_ms,
            design_file,
            hand_edits: existing.map_or(FieldSet::EMPTY, |(old, _)| old.hand_edits),
            file_fields: supplied,
        },
        attachments,
        replaced,
        renamed_to,
    }))
}
