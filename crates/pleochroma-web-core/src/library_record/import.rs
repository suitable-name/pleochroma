//! The import plan of the browser library: what importing one parsed file comes to, and the
//! file names the library holds (see the parent module's doc comment for the identity rules).

use std::collections::HashMap;

use pleochroma_vault::{
    local::{
        ImportTarget, ImportedAsc, design_attachment_position, file_name_key, free_local_name,
        native_design_attachment_position, reconcile_import, supplied_fields,
    },
    model::{FieldSet, file::AttachedFile},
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
    let own_name = local_file_name(&parsed.entry.url).to_owned();
    let existing_name = existing.map(|(old, _)| local_file_name(&old.item.url));
    // The name belongs to an entry other than the one this file replaces.
    let held_by_other = names.is_taken(&own_name)
        && existing_name.is_none_or(|held| file_name_key(held) != file_name_key(&own_name));
    let mut parsed = parsed;
    if held_by_other {
        parsed = match under_free_name(parsed, names, None) {
            Ok(renamed) => renamed,
            Err(file_name) => return ImportPlan::NoFreeName { file_name },
        };
    }
    // Before the merge, which fills the detail from the stored entry.
    let supplied = supplied_fields(&parsed.entry, &parsed.detail);
    let record = existing.map(|(old, files)| old.full_record(design_files(files)));
    let mut target = reconcile_import(
        &mut parsed.entry,
        &mut parsed.detail,
        record.as_ref(),
        skip_identical,
    );
    let mut existing = existing;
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
    let renamed_to = {
        let name = local_file_name(&parsed.entry.url);
        (name != own_name).then(|| name.to_owned())
    };
    let ImportedAsc {
        entry,
        mut detail,
        extras,
        ..
    } = parsed;
    let attachments = std::mem::take(&mut detail.attached_files);
    detail.diagram_image_data = None;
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
        replaced: target == ImportTarget::Replaced,
        renamed_to,
    }))
}
