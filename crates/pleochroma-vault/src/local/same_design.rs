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
use pleochroma_formats::asc::{AscSchedule, decode_asc_bytes, parse_asc, title_header};

/// What one design file says about the design it holds.
struct Stated {
    /// `[meta].id` of a `.psdd` file, when it states one.
    id: Option<String>,
    /// The title the catalogue row of this file gets: the `[meta]` title of a design file, else
    /// the first header that is no marker, else the file's stem.
    title: String,
    /// The catalogue row the file's source-entry footnote names.
    source_entry: Option<i64>,
    /// The cut structure of the schedule: the second witness beside an equal title.
    structure: StructureKey,
}

/// What of a cut two files of one design must agree on, whatever the order of the tiers or of
/// the indices: the gear, and per tier its side (`-0.0` the culet, `+0.0` the table, a negative
/// angle the pavilion) and its index positions as `f64` bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StructureKey {
    /// The teeth of the index gear.
    gear_teeth: u32,
    /// One entry per tier: the side flag and the sorted index bits; the list itself is sorted.
    tiers: Vec<(bool, Vec<u64>)>,
}

impl StructureKey {
    /// The key of `schedule`.
    pub(super) fn of(schedule: &AscSchedule) -> Self {
        let mut tiers: Vec<(bool, Vec<u64>)> = schedule
            .tiers
            .iter()
            .map(|tier| {
                let mut indices: Vec<u64> =
                    tier.indices.iter().map(|index| index.to_bits()).collect();
                indices.sort_unstable();
                (tier.angle_deg.is_sign_negative(), indices)
            })
            .collect();
        tiers.sort();
        Self {
            gear_teeth: u32::try_from(schedule.gear_teeth).unwrap_or(0),
            tiers,
        }
    }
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
            .or_else(|| title_header(&schedule.headers).map(str::to_owned))
            .unwrap_or_else(|| design_file_stem(&file.name).to_owned());
        return Some(Stated {
            id: trimmed(&parsed.meta.id),
            title,
            source_entry: parse_source_entry_footnote(&schedule.footnotes),
            structure: StructureKey::of(&schedule),
        });
    }
    if !file.name.to_ascii_lowercase().ends_with(".asc") {
        return None;
    }
    let schedule = parse_asc(&decode_asc_bytes(&file.content)).ok()?;
    let title = title_header(&schedule.headers)
        .unwrap_or_else(|| strip_asc_extension(&file.name))
        .to_owned();
    Some(Stated {
        id: None,
        title,
        source_entry: parse_source_entry_footnote(&schedule.footnotes),
        structure: StructureKey::of(&schedule),
    })
}

/// The `[meta].id` the design file among `files` states; `None` without a `.psdd` or without an id.
#[must_use]
pub fn stated_design_id(files: &[AttachedFile]) -> Option<String> {
    let file = primary_design_attachment(files)?;
    if !super::is_native_design_name(&file.name) {
        return None;
    }
    trimmed(&parse_document(&file.content)?.meta.id)
}

/// What showed that two files are one design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Proof {
    /// Both design files state one `[meta].id`.
    DesignId,
    /// The fresh file carries the source-entry footnote of the stored row.
    SourceEntry,
    /// The titles and the cut structure agree.
    TitleAndCut,
}

/// The answer of [`sameness`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sameness {
    /// One design, and what showed it.
    Same(Proof),
    /// Two designs.
    Different,
    /// Nothing could be compared.
    Unknown,
}

/// Whether the fresh design files `fresh` are the design of the stored row `stored`.
///
/// Decided from the primary design file of each side, in this order: (a) two `.psdd` files that
/// both state a `[meta].id` are the same design exactly when the ids are equal; (b) a fresh file
/// that carries the source-entry footnote of this row is the same design; (c) otherwise the
/// titles the two files state, trimmed and case folded, must be equal AND the cut structure
/// (the gear and, per tier, its side and its index positions, in any order) must agree: an equal
/// title alone is no proof, because two designs can share a title or a file stem.
///
/// The answer is [`Sameness::Same`] with its proof, [`Sameness::Different`], or
/// [`Sameness::Unknown`] when a side has no primary file or one of the files cannot be read.
///
/// When the stored primary file is a `.psdd` and the fresh import has none, the stored file
/// compared is the attachment of the same kind as the fresh file (the stored `.asc`, `.gem` or
/// `.gcs`) if the record has one, and the stored primary file only otherwise.
#[must_use]
pub(super) fn sameness(fresh: &[AttachedFile], stored: &FullDiagramRecord) -> Sameness {
    let (Some(fresh_file), Some(primary)) = (
        primary_design_attachment(fresh),
        primary_design_attachment(&stored.attached_files),
    ) else {
        return Sameness::Unknown;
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
        return Sameness::Unknown;
    };
    if let (Some(fresh_id), Some(old_id)) = (&fresh.id, &old.id) {
        return if fresh_id.eq_ignore_ascii_case(old_id) {
            Sameness::Same(Proof::DesignId)
        } else {
            Sameness::Different
        };
    }
    if fresh.source_entry == Some(stored.entry_id) {
        return Sameness::Same(Proof::SourceEntry);
    }
    if fold(fresh.title.trim()) == fold(old.title.trim()) && fresh.structure == old.structure {
        Sameness::Same(Proof::TitleAndCut)
    } else {
        Sameness::Different
    }
}
