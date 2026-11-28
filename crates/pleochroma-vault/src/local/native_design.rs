//! Cataloguing a self-contained `.psdd` design file: recognising its attachment
//! by name and turning one into the entry and detail rows a library import stores.
//!
//! The file carries the whole design, so a standalone one needs no `.asc` beside it;
//! the angle-settings table and header metadata are read from its own tiers and
//! schedule table. A design file next to a `.asc`/`.gem`/`.gcs` is attached to
//! that design instead (see `design_attachment_position` for the cutting-instructions
//! file the other readers use).

use super::{
    ExtrasStated, ImportedAsc, ImportedExtras, catalogue_rows, inclusion_effects_of,
    surface_finish_of,
};
#[cfg(feature = "sqlite")]
use crate::db::sqlite::Database;
use crate::model::{
    file::AttachedFile,
    frosting::{StoredTierFrosting, normalised},
    preview::PreviewAxis,
};
use pleochroma_formats::{
    asc::{AscLineEnding, AscSchedule, AscTier},
    native::design::{
        self, AttachmentBlob, AttachmentRole, DESIGN_READ_EXTENSIONS, DesignFile, DesignMetadata,
    },
};
use std::path::Path;

/// `true` when `file_name` names a self-contained design file: its last extension is `psdd`,
/// compared case-insensitively.
#[must_use]
pub fn is_native_design_name(file_name: &str) -> bool {
    design::is_design_path(Path::new(file_name))
}

/// The position (in `names`' order) of the first attachment that is a self-contained
/// design file, if any.
#[must_use]
pub fn native_design_attachment_position<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Option<usize> {
    names.into_iter().position(is_native_design_name)
}

/// The schedule a design file's tiers and schedule table describe, for the catalogue
/// columns (title, gear, symmetry, facet count, angle table).
///
/// Mast distances are not part of that view and stay `0.0`; nothing here is solved.
pub(super) fn schedule_of(file: &DesignFile) -> AscSchedule {
    let schedule = &file.schedule;
    let tiers = file
        .tiers
        .iter()
        .map(|tier| AscTier {
            angle_deg: tier.angle_deg.unwrap_or(0.0),
            mast: 0.0,
            name: tier.name.clone(),
            indices: tier.indices.clone().unwrap_or_default(),
            index_names: Vec::new(),
            notes: tier
                .original_notes
                .clone()
                .or_else(|| tier.note.clone())
                .unwrap_or_default(),
        })
        .collect();
    AscSchedule {
        gemcad_version: schedule.gemcad_version.clone(),
        gear_teeth: schedule.gear_teeth,
        gear_reference_angle: schedule.gear_reference_angle,
        symmetry_order: schedule.symmetry_order,
        mirror: schedule.mirror,
        refractive_index: schedule.refractive_index,
        headers: schedule.headers.clone(),
        footnotes: schedule.footnotes.clone(),
        tiers,
        warnings: Vec::new(),
        line_ending: AscLineEnding::default(),
    }
}

/// `value` trimmed, or `None` when nothing is left.
fn text(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Sets `slot` from `value` when `value` holds text; an unset field leaves `slot` alone.
fn set_text(slot: &mut Option<String>, value: &str) {
    if let Some(value) = text(value) {
        *slot = Some(value);
    }
}

/// Copies the `[meta]` fields that have a counterpart in the library row into `imported`.
///
/// Only the stored fields: the derived ones (ratios, volume, facet count, the angle
/// table) stay what [`catalogue_rows`] computed from the tiers. `id`, `notes`,
/// `license`, `copyright` and the timestamps have no column here; they stay in the
/// design file, which the row keeps as an attachment. The row-side state (tags, marks) is
/// [`extras_of`].
fn apply_meta(imported: &mut ImportedAsc, meta: &DesignMetadata) {
    if let Some(title) = text(&meta.title) {
        imported.entry.title = title;
    }
    if let Some(design_id) = text(&meta.source_design_id) {
        imported.entry.design_id = design_id;
    }
    let detail = &mut imported.detail;
    if let Some(url) = text(&meta.source_url) {
        detail.page_url = url;
    }
    set_text(&mut detail.designer, &meta.designer);
    set_text(&mut detail.designer_info, &meta.designer_info);
    set_text(&mut detail.source_citation, &meta.source_citation);
    set_text(&mut detail.shape, &meta.shape);
    set_text(&mut detail.competition_diagram, &meta.competition);
    set_text(&mut detail.pdf_file, &meta.pdf_file);
    set_text(&mut detail.gem_file, &meta.gem_file);
    if let Some(category) = text(&meta.shape_category)
        && category.parse::<i64>().is_ok()
    {
        detail.shape_category = Some(category);
    }
}

/// The row-side state `file` states: its tags and marks from `[meta]`, and the frosting, crystal
/// axis, surface finish and inclusion choice from its tiers and render effects. A design file
/// states all four render-state fields, so [`ImportedExtras::stated`] is
/// [`ExtrasStated::Design`].
fn extras_of(file: &DesignFile) -> ImportedExtras {
    let mut tags: Vec<String> = file.meta.tags.iter().filter_map(|t| text(t)).collect();
    tags.sort();
    tags.dedup();
    ImportedExtras {
        tags,
        ignored: file.meta.ignored,
        planner_excluded: file.meta.planner_excluded,
        stated: ExtrasStated::Design,
        frosting: frosting_of(file),
        preview_axis: preview_axis_of(file),
        surface_finish: surface_finish_of(file),
        inclusion_effects: inclusion_effects_of(file),
    }
}

/// The design file in `bytes` (`.psdd` text) with its document read and checked but its
/// attachments left undecoded; `None` for bytes that are not a readable design file.
///
/// For a reader of the document's own tables (`[meta]`, the schedule, the tiers, the render
/// effects). Decoding and hashing every attachment, as `design::parse` does, would cost the size
/// of the attached PDFs and images for nothing; a damaged attachment does not make the tables
/// unreadable.
pub(super) fn parse_document(bytes: &[u8]) -> Option<DesignFile> {
    let text = std::str::from_utf8(bytes).ok()?;
    design::parse_structure(text).ok()
}

/// The row-side state a stored design file (`.psdd` bytes) states, as [`extras_of`] reads it;
/// `None` for bytes that are not a readable design file.
///
/// One parse of the file serves all four render-state fields, where the single-field helpers
/// ([`surface_finish_of_bytes`](super::surface_finish_of_bytes),
/// [`inclusion_effects_of_bytes`](super::inclusion_effects_of_bytes), [`preview_axis_of_bytes`])
/// parse it once each. None of them decodes the file's attachments.
#[must_use]
pub fn extras_of_bytes(bytes: &[u8]) -> Option<ImportedExtras> {
    Some(extras_of(&parse_document(bytes)?))
}

/// Adds the design file's attachments to `imported`: the diagram image goes to the
/// row's image fields (when it has none yet), every other file becomes an attached
/// file unless one of that name is already there. A design file carries at most the
/// one `.asc` the row already holds from the schedule, so a second `.asc` is not added.
fn apply_attachments(imported: &mut ImportedAsc, blobs: Vec<AttachmentBlob>) {
    let is_asc = |name: &str| name.to_ascii_lowercase().ends_with(".asc");
    let detail = &mut imported.detail;
    for blob in blobs {
        if blob.role == AttachmentRole::DiagramImage {
            if detail.diagram_image_data.is_none() {
                detail.diagram_image_name = Some(blob.name);
                detail.diagram_image_data = Some(blob.data);
            }
            continue;
        }
        let duplicate = detail.attached_files.iter().any(|f| f.name == blob.name);
        let second_asc = blob.role == AttachmentRole::Asc
            && detail.attached_files.iter().any(|f| is_asc(&f.name));
        if !duplicate && !second_asc {
            detail.attached_files.push(AttachedFile {
                name: blob.name,
                url: blob.source_url,
                content: blob.data,
            });
        }
    }
}

/// Fills `imported`'s library row from the design file `file`, whose attachments are decoded and
/// verified (`blobs`, as [`design::parse_verified`] returns them).
///
/// The stored `[meta]` fields (title, designer, source, shape, competition, PDF/`.gem`
/// names, ...) go to the row, the row-side marks to [`ImportedAsc::extras`], and every
/// `[[attachments]]` file becomes an attachment. The caller's parse decoded and hashed the
/// attachments once; nothing here decodes them again.
///
/// Everything the file does NOT store is left as the schedule import produced it, so
/// the derived columns are recomputed exactly as for any other import.
pub fn apply_verified_design_file_meta(
    imported: &mut ImportedAsc,
    file: &DesignFile,
    blobs: Vec<AttachmentBlob>,
) {
    apply_meta(imported, &file.meta);
    imported.extras = extras_of(file);
    apply_attachments(imported, blobs);
}

/// Reads the design file `bytes` found beside a schedule and applies it to `imported` as
/// [`apply_verified_design_file_meta`] does, so the row of a schedule imported with its design
/// file states what that file states: the `[meta]` fields, the tags and marks, the frosting, the
/// crystal axis, the surface finish and the inclusion choice.
///
/// Returns `false`, leaving `imported` as it was, for bytes that are not a readable design file
/// (not UTF-8, another format, a newer version, a failed attachment check): such a file stays
/// attached to the row and sets nothing.
pub(super) fn apply_beside_design_file(imported: &mut ImportedAsc, bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return false;
    };
    let Ok((file, blobs)) = design::parse_verified(text) else {
        return false;
    };
    apply_verified_design_file_meta(imported, &file, blobs);
    true
}

/// Two index-wheel positions this close are the same facet (the editor's own tolerance for
/// naming a frosted facet; the surface-finish reader uses it too).
pub(super) const SAME_INDEX_EPSILON: f64 = 1e-6;

/// The frosting `file`'s tiers state (`frosted` for a whole tier, `frosted_facets` for single
/// facets), by tier position and by facet slot in the tier's `indices`: the form the library
/// stores. A frosted facet position that is none of the tier's `indices` names nothing and is
/// dropped.
fn frosting_of(file: &DesignFile) -> Vec<StoredTierFrosting> {
    let rows = file
        .tiers
        .iter()
        .enumerate()
        .filter_map(|(position, tier)| {
            let tier_position = u32::try_from(position).ok()?;
            if tier.frosted {
                return Some(StoredTierFrosting::whole(tier_position));
            }
            let indices = tier.indices.as_deref()?;
            let facets: Vec<u32> = indices
                .iter()
                .enumerate()
                .filter(|&(_, &index)| {
                    tier.frosted_facets
                        .iter()
                        .any(|&frosted| (frosted - index).abs() < SAME_INDEX_EPSILON)
                })
                .filter_map(|(slot, _)| u32::try_from(slot).ok())
                .collect();
            (!facets.is_empty()).then_some(StoredTierFrosting {
                tier: tier_position,
                facets,
            })
        });
    normalised(rows.collect())
}

/// The crystal axis `file`'s `[render_effects]` table sets for the stone, as the cached-render
/// fingerprints name it: `None` unless the table turns the override on.
///
/// For a caller that has parsed the file already (the side-table backfill), so the file is not
/// parsed again by [`preview_axis_of_bytes`].
#[must_use]
pub fn preview_axis_of(file: &DesignFile) -> Option<PreviewAxis> {
    let effects = file.render_effects.as_ref()?;
    PreviewAxis::from_effects(
        effects.c_axis_override_enabled,
        effects.c_axis_tilt_deg,
        effects.c_axis_azimuth_deg,
        effects.c_axis_second_azimuth_deg,
    )
}

/// The crystal axis a stored design file (`.psdd` bytes) sets, as [`preview_axis_of`] reads it;
/// `None` for bytes that are not a readable design file.
///
/// Used to backfill `diagram_preview_axes` for existing rows, and by a mirror of a library's
/// files, which needs no database for it.
#[must_use]
pub fn preview_axis_of_bytes(bytes: &[u8]) -> Option<PreviewAxis> {
    preview_axis_of(&parse_document(bytes)?)
}

/// Writes the row state in `extras` onto the saved row `entry_id`.
///
/// That is the tags, the ignored mark, the Rough Planner exclusion, the frosting, the design's
/// own crystal axis, its surface finish and its inclusion choice. The marks only set: an unset
/// mark never clears one the row already has, and a tag the row already carries is a no-op. The
/// frosting, the axis, the surface finish and the inclusion choice REPLACE the row's when the
/// source states them ([`ImportedExtras::stated`]: an import whose file states none clears them),
/// since they describe the design the import just wrote. A source that cannot state a field (a
/// plain `.asc`) leaves the row's value alone.
///
/// Each write is its own transaction, so a failure in the middle leaves the earlier ones in
/// place. `Database::save_design_with_extras` writes the entry, the detail and these extras in
/// one transaction; this function stays for a caller that has only the extras to write.
///
/// # Errors
///
/// The underlying database error.
#[cfg(feature = "sqlite")]
pub fn apply_imported_extras(
    db: &Database,
    entry_id: i64,
    extras: &ImportedExtras,
) -> anyhow::Result<()> {
    if extras.stated >= ExtrasStated::Frosting {
        db.set_diagram_frosting(entry_id, &extras.frosting)?;
    }
    if extras.stated >= ExtrasStated::Design {
        db.set_preview_axis(entry_id, extras.preview_axis)?;
        db.set_diagram_surface_finish(entry_id, &extras.surface_finish)?;
        db.set_diagram_inclusion_effects(entry_id, extras.inclusion_effects.as_deref())?;
    }
    for tag in &extras.tags {
        db.add_tag_to_entry(entry_id, tag)?;
    }
    if extras.ignored {
        db.set_diagram_ignored(entry_id, true)?;
    }
    if extras.planner_excluded {
        db.set_planner_excluded(entry_id, true)?;
    }
    Ok(())
}

/// `file_name` without its design extension (`.psdd`, compared case-insensitively); the
/// whole name when it does not end in one.
pub(super) fn design_file_stem(file_name: &str) -> &str {
    DESIGN_READ_EXTENSIONS
        .iter()
        .find_map(|extension| {
            let suffix = format!(".{extension}");
            file_name
                .len()
                .checked_sub(suffix.len())
                .filter(|&at| file_name.is_char_boundary(at))
                .filter(|&at| file_name[at..].eq_ignore_ascii_case(&suffix))
                .map(|at| &file_name[..at])
        })
        .unwrap_or(file_name)
}

/// Parses one design file's (`.psdd`) `bytes` into an [`ImportedAsc`] ready to save into
/// the local library, with the file itself as its first attachment.
///
/// The `[meta]` table and the `[[attachments]]` fill the row through
/// [`apply_verified_design_file_meta`]; the ratios, volume, facet count and angle table come
/// from the tiers and schedule, never from the file's metadata.
///
/// `file_name` gives the title fallback (its stem) and the synthetic
/// `local://<file_name>` url, which dedupes a re-import by name exactly like a `.asc`
/// import does. The measured proportions are left for the caller to fill in from the
/// angle table, as for a `.asc`.
///
/// # Errors
///
/// A human-readable message when `bytes` is not UTF-8 text, is not a design file, or
/// is one this build cannot read (a newer major version, a malformed table).
pub fn import_native_design(file_name: &str, bytes: &[u8]) -> Result<ImportedAsc, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|e| format!("the design file is not UTF-8 text: {e}"))?;
    let (file, blobs) = design::parse_verified(text).map_err(|e| e.to_string())?;
    let schedule = schedule_of(&file);
    let stem = design_file_stem(file_name);
    let mut imported = catalogue_rows(
        file_name,
        stem,
        &schedule,
        vec![AttachedFile {
            name: file_name.to_string(),
            url: String::new(),
            content: bytes.to_vec(),
        }],
    );
    apply_verified_design_file_meta(&mut imported, &file, blobs);
    // The angle table holds the flat tiers only; the file's concave tiers are counted here so
    // the "concave only" filter finds the design wherever it was imported.
    imported.detail.concave_tiers = u32::try_from(file.concave_tiers.len()).unwrap_or(u32::MAX);
    imported.detail.concave_facets = file
        .concave_tiers
        .iter()
        .map(|tier| u32::try_from(tier.indices.len()).unwrap_or(u32::MAX))
        .fold(0_u32, u32::saturating_add);
    Ok(imported)
}

#[cfg(test)]
pub mod tests;
