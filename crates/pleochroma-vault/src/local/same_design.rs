//! Whether a freshly imported file is the design a stored row holds, or another design that
//! only shares the file name (and so the row's `local://` url).
//!
//! Content never enters the catalogue key of a local design, so the question is answered from
//! what the two files state: the id of a design file, the source-entry footnote, the title.

use super::{
    design_file::DesignFileKind,
    native_design::{design_file_stem, parse_document, schedule_of},
    parse_source_entry_footnote, primary_design_attachment,
    search::fold,
    strip_asc_extension,
};
use crate::model::{entry::FullDiagramRecord, file::AttachedFile};
use pleochroma_formats::asc::{decode_asc_bytes, parse_asc};

/// What one design file says about the design it holds.
struct Stated {
    /// `[meta].id` of a `.psdd` file, when it states one.
    id: Option<String>,
    /// The title the catalogue row of this file gets: the `[meta]` title of a design file, else
    /// the first header, else the file's stem.
    title: String,
    /// The catalogue row the file's source-entry footnote names.
    source_entry: Option<i64>,
}

/// `value` trimmed, or `None` when nothing is left.
fn trimmed(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// What `file` states, read as the importer reads it. `None` for a file that does not parse
/// (and for a `.gem` or `.gcs`, which is only ever the primary file of a row that has no `.asc`
/// beside it).
fn stated(file: &AttachedFile) -> Option<Stated> {
    if super::is_native_design_name(&file.name) {
        let parsed = parse_document(&file.content)?;
        let schedule = schedule_of(&parsed);
        let title = trimmed(&parsed.meta.title)
            .or_else(|| schedule.headers.first().and_then(|header| trimmed(header)))
            .unwrap_or_else(|| design_file_stem(&file.name).to_owned());
        return Some(Stated {
            id: trimmed(&parsed.meta.id),
            title,
            source_entry: parse_source_entry_footnote(&schedule.footnotes),
        });
    }
    if !file.name.to_ascii_lowercase().ends_with(".asc") {
        return None;
    }
    let schedule = parse_asc(&decode_asc_bytes(&file.content)).ok()?;
    let title = schedule
        .headers
        .first()
        .and_then(|header| trimmed(header))
        .unwrap_or_else(|| strip_asc_extension(&file.name).to_owned());
    Some(Stated {
        id: None,
        title,
        source_entry: parse_source_entry_footnote(&schedule.footnotes),
    })
}

/// Whether the fresh design files `fresh` are the design of the stored row `stored`.
///
/// Decided from the primary design file of each side, in this order: (a) two `.psdd` files that
/// both state a `[meta].id` are the same design exactly when the ids are equal; (b) a fresh file
/// that carries the source-entry footnote of this row is the same design; (c) otherwise the
/// titles the two files state, trimmed and case folded, are equal or not. A side without a
/// primary file, or one that cannot be read, counts as the same design.
///
/// When the stored primary file is a `.psdd` and the fresh import has none, the stored file
/// compared is the attachment of the same kind as the fresh file (the stored `.asc`, `.gem` or
/// `.gcs`) if the record has one, and the stored primary file only otherwise.
#[must_use]
pub(super) fn is_same_design(fresh: &[AttachedFile], stored: &FullDiagramRecord) -> bool {
    let (Some(fresh_file), Some(primary)) = (
        primary_design_attachment(fresh),
        primary_design_attachment(&stored.attached_files),
    ) else {
        return true;
    };
    let stored_file = if super::is_native_design_name(&primary.name)
        && !super::is_native_design_name(&fresh_file.name)
    {
        DesignFileKind::from_file_name(&fresh_file.name)
            .and_then(|kind| {
                stored
                    .attached_files
                    .iter()
                    .find(|file| DesignFileKind::from_file_name(&file.name) == Some(kind))
            })
            .unwrap_or(primary)
    } else {
        primary
    };
    let (Some(fresh), Some(old)) = (stated(fresh_file), stated(stored_file)) else {
        return true;
    };
    if let (Some(fresh_id), Some(old_id)) = (&fresh.id, &old.id) {
        return fresh_id.eq_ignore_ascii_case(old_id);
    }
    if fresh.source_entry == Some(stored.entry_id) {
        return true;
    }
    fold(fresh.title.trim()) == fold(old.title.trim())
}
