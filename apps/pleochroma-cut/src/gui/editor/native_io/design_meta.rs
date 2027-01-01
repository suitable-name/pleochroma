//! The `[meta]` table and `[[attachments]]` a Save writes into the `.psdd` file.
//!
//! The file stores what an importer cannot recompute (see
//! `pleochroma_formats::native::design`'s module documentation for the full list) and
//! nothing else. A Save starts from what the open design arrived with
//! ([`DesignFileExtras`]: its `[meta]` table with unknown keys, and its attachments),
//! then overlays what the design's library row says, while that row still holds this design
//! ([`read_design_row`]): the row is where the owner edits
//! title, designer, source, shape, tags and the marks, so it wins for those. Fields
//! the library has no column for (`id`, `notes`, `license`, `copyright`, the creation
//! time, unknown keys) come from the session unchanged.
//! The RI range choice (`ri_min`, `ri_max`, `ri_range_source`) is one of them: the Design
//! Settings sheet writes it into the session's `[meta]` table, and a Save writes it back as it
//! stands. The estimate is stored as the choice only, never as a number.
//!
//! Everything here is plain data in, plain data out: [`assemble`] and
//! [`merge_attachment_blobs`] touch neither the database nor the clock, so they are tested
//! directly; [`read_design_row`] is the database half of a Save and
//! [`prepare_design_extras`] the thin clock wrapper.

use super::catalogue::DesignRow;
use crate::gui::{
    editor::state::{DesignFileExtras, fresh_design_uuid},
    library::row_write,
};
use pleochroma_cut_core::{
    native::{AttachmentBlob, DesignMetadata},
    rough_plan::saved::naming::civil_from_unix_seconds,
};
use pleochroma_formats::native::design::MAX_ATTACHMENT_BYTES;
pub(super) use pleochroma_vault::local::{merge_attachment_blobs, row_attachment_blobs};
use pleochroma_vault::{db::sqlite::Database, model::entry::FullDiagramRecord};
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// What the design's library row holds, read once per Save.
pub(super) struct RowState {
    record: FullDiagramRecord,
    tags: Vec<String>,
    ignored: bool,
    planner_excluded: bool,
}

/// What a Save writes: the `[meta]` table and the attachments, in file order.
pub(super) struct PreparedExtras {
    /// The `[meta]` table, with `id`, `created_at` and `modified_at` set.
    pub(super) metadata: DesignMetadata,
    /// The attachments, sorted by name.
    pub(super) attachments: Arc<Vec<AttachmentBlob>>,
    /// The design's library row holds something else, so nothing was taken from it.
    pub(super) row_is_foreign: bool,
}

/// What the library row of a design gives a Save.
pub(super) enum RowLook {
    /// No row: there never was one, or it was deleted.
    NoRow,
    /// The row holds this design.
    Held { id: i64, state: Box<RowState> },
    /// The row holds something else now, or it cannot be told.
    Foreign,
}

/// `value` trimmed, or `""` for an absent one.
fn plain(value: Option<&str>) -> String {
    value.map_or_default(str::trim).to_string()
}

/// Formats Unix seconds as ISO-8601 UTC (`2026-10-02T09:30:00Z`).
pub(super) fn iso8601_utc(unix_seconds: i64) -> String {
    let (year, month, day, hour, minute, second) = civil_from_unix_seconds(unix_seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// A random version-4 UUID as 8-4-4-4-12 lowercase hexadecimal -- the id a Save gives a
/// design that somehow reaches it without one.
///
/// Every design opened or created in the editor already has its UUID by then (see
/// `state::design_identity`), so this only fires for a state built without going through
/// those paths.
pub(super) fn new_design_id() -> String {
    fresh_design_uuid()
}

/// Overlays what the row says onto `meta`: the fields the library edits (title,
/// designer, source, shape, competition, PDF/`.gem` names, tags, the two marks).
fn overlay_row(meta: &mut DesignMetadata, row: &RowState) {
    let record = &row.record;
    meta.title = record.title.trim().to_string();
    meta.designer = plain(record.designer.as_deref());
    meta.designer_info = plain(record.designer_info.as_deref());
    meta.source_citation = plain(record.source_citation.as_deref());
    meta.source_url = plain(Some(&record.page_url));
    meta.source_design_id = plain(record.design_id.as_deref());
    meta.shape = plain(record.shape.as_deref());
    meta.shape_category = plain(record.shape_category.as_deref());
    meta.competition = plain(record.competition_diagram.as_deref());
    meta.pdf_file = plain(record.pdf_file.as_deref());
    meta.gem_file = plain(record.gem_file.as_deref());
    meta.tags.clone_from(&row.tags);
    meta.ignored = row.ignored;
    meta.planner_excluded = row.planner_excluded;
}

/// Sorts and de-duplicates the tags (deterministic output) and drops blank ones.
fn normalise_tags(tags: &mut Vec<String>) {
    for tag in tags.iter_mut() {
        *tag = tag.trim().to_string();
    }
    tags.retain(|tag| !tag.is_empty());
    tags.sort();
    tags.dedup();
}

/// The `[meta]` table to write: `base` (what the design arrived with) overlaid with
/// the library row when there is one, then `id` (a fresh one from `new_id` when
/// absent), `created_at` (`now` when absent) and `modified_at` (`now`) set.
pub(super) fn assemble_metadata(
    base: &DesignMetadata,
    row: Option<&RowState>,
    now: &str,
    new_id: impl FnOnce() -> String,
) -> DesignMetadata {
    let mut meta = base.clone();
    if let Some(row) = row {
        overlay_row(&mut meta, row);
    }
    normalise_tags(&mut meta.tags);
    if meta.id.is_empty() {
        meta.id = new_id();
    }
    if meta.created_at.is_empty() {
        meta.created_at = now.to_string();
    }
    meta.modified_at = now.to_string();
    meta
}

/// Refuses a set of attachments the file format cannot hold, before any of it is
/// encoded: a ready-to-toast message naming the total and the limit.
///
/// # Errors
///
/// The message, when the summed size exceeds [`MAX_ATTACHMENT_BYTES`].
#[cfg(test)]
pub(super) fn check_attachment_budget(blobs: &[AttachmentBlob]) -> Result<(), String> {
    validate_attachment_total(blobs.iter().map(|blob| blob.data.len() as u64).sum())
}

fn validate_attachment_total(total: u64) -> Result<(), String> {
    if total > MAX_ATTACHMENT_BYTES {
        return Err(format!(
            "the attached files total {} MiB, more than the {} MiB a design file holds -- \
             remove some of the design's attachments in the library, then save again",
            total.div_ceil(1024 * 1024),
            MAX_ATTACHMENT_BYTES / (1024 * 1024),
        ));
    }
    Ok(())
}

/// Builds the metadata and attachments for one Save from `base`, the library row (when
/// there is one) and the clock value `now`.
///
/// # Errors
///
/// A ready-to-toast message when the attachments exceed the file's size limit.
pub(super) fn assemble(
    base: &DesignFileExtras,
    row: Option<&RowState>,
    now: &str,
    new_id: impl FnOnce() -> String,
) -> Result<PreparedExtras, String> {
    let row_blobs = row.map_or_else(Vec::new, |row| {
        let record = &row.record;
        let image = record
            .diagram_image_name
            .as_deref()
            .zip(record.diagram_image_data.as_deref());
        row_attachment_blobs(&record.attached_files, image)
    });
    let attachments = shared_attachments(&base.attachments, row_blobs)?;
    Ok(PreparedExtras {
        metadata: assemble_metadata(&base.metadata, row, now, new_id),
        attachments,
        row_is_foreign: false,
    })
}

/// Selects blobs by name and role before copying any retained data.
fn shared_attachments(
    base: &Arc<Vec<AttachmentBlob>>,
    row: Vec<AttachmentBlob>,
) -> Result<Arc<Vec<AttachmentBlob>>, String> {
    use std::borrow::Cow;

    let ordered = merge_attachment_blobs(base, row);
    let total = ordered.iter().map(|blob| blob.data.len() as u64).sum();
    validate_attachment_total(total)?;
    if ordered.len() == base.len()
        && ordered
            .iter()
            .zip(base.iter())
            .all(|(left, right)| left.as_ref() == right)
    {
        Ok(Arc::clone(base))
    } else {
        Ok(Arc::new(ordered.into_iter().map(Cow::into_owned).collect()))
    }
}

/// Reads `entry_id`'s row for a Save: `Ok(None)` when no row has that id (deleted while
/// the design was open).
pub(super) fn read_row(db: &Database, entry_id: i64) -> Result<Option<RowState>, String> {
    let read =
        |what: &str, e: anyhow::Error| format!("could not read the library row ({what}): {e}");
    let Some(record) = db
        .get_diagram_full(entry_id)
        .map_err(|e| read("details", e))?
    else {
        return Ok(None);
    };
    let tags = db
        .tags_for_entry(entry_id)
        .map_err(|e| read("tags", e))?
        .into_iter()
        .map(|t| t.name)
        .collect();
    let ignored = db
        .is_diagram_ignored(entry_id)
        .map_err(|e| read("ignored mark", e))?;
    let planner_excluded = db
        .planner_excluded_among(&[entry_id])
        .map_err(|e| read("planner exclusion", e))?
        .contains(&entry_id);
    Ok(Some(RowState {
        record,
        tags,
        ignored,
        planner_excluded,
    }))
}

/// Reads the library row of a design, only while it holds that design: unchanged, or changed
/// by this window's own writes. For a worker, under the library lock.
///
/// # Errors
///
/// A ready-to-toast message when the row cannot be read.
pub(super) fn read_design_row(db: &Database, row: &DesignRow) -> Result<RowLook, String> {
    read_design_row_with(db, row, read_row)
}

/// [`read_design_row`] with the reading of the row handed in, so that a test can write
/// between the two looks.
///
/// # Errors
///
/// A ready-to-toast message when the row cannot be read.
pub(super) fn read_design_row_with(
    db: &Database,
    row: &DesignRow,
    read: impl FnOnce(&Database, i64) -> Result<Option<RowState>, String>,
) -> Result<RowLook, String> {
    let source = match row {
        DesignRow::None => return Ok(RowLook::NoRow),
        DesignRow::Unconfirmed => return Ok(RowLook::Foreign),
        DesignRow::Bound(source) => source,
    };
    let revision =
        |error: anyhow::Error| format!("could not read the library row (revision): {error:#}");
    // A row id of another library says nothing about this one.
    if !source.belongs_to(&row_write::bind(db).map_err(revision)?.identity()) {
        return Ok(RowLook::Foreign);
    }
    let id = source.row.id;
    let Some(before) = source.current_row(db).map_err(revision)? else {
        let found = db
            .get_diagram_full(id)
            .map_err(|e| format!("could not read the library row (details): {e}"))?;
        return Ok(if found.is_none() {
            RowLook::NoRow
        } else {
            RowLook::Foreign
        });
    };
    let Some(state) = read(db, id)? else {
        return Ok(RowLook::NoRow);
    };
    // Another program may have written between the look and the read.
    if source.current_row(db).map_err(revision)?.as_ref() != Some(&before) {
        return Ok(RowLook::Foreign);
    }
    Ok(RowLook::Held {
        id,
        state: Box::new(state),
    })
}

/// The metadata and attachments a Save writes for the row as `look` found it, stamped with
/// the current time. It copies the attachments, so call it without the library lock.
///
/// # Errors
///
/// A ready-to-toast message when the attachments exceed the file's size limit.
pub(super) fn prepare_design_extras(
    look: RowLook,
    base: &DesignFileExtras,
) -> Result<PreparedExtras, String> {
    let (row, foreign) = match look {
        RowLook::Held { state, .. } => (Some(state), false),
        RowLook::NoRow => (None, false),
        RowLook::Foreign => (None, true),
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs().cast_signed());
    let mut prepared = assemble(base, row.as_deref(), &iso8601_utc(now), new_design_id)?;
    prepared.row_is_foreign = foreign;
    Ok(prepared)
}

#[cfg(test)]
impl RowState {
    /// A row state built from plain parts, for the tests.
    pub(super) const fn record_for_test(&self) -> &FullDiagramRecord {
        &self.record
    }

    pub(super) const fn for_test(
        record: FullDiagramRecord,
        tags: Vec<String>,
        ignored: bool,
        planner_excluded: bool,
    ) -> Self {
        Self {
            record,
            tags,
            ignored,
            planner_excluded,
        }
    }
}
