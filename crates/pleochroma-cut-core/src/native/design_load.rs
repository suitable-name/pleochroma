//! Opening a self-contained `.psdd` design file: [`design_from_str`] and [`design_from_file`]
//! build a [`Design`] and a [`LoadedDesign`] from it. The writing side is
//! [`super::design_file`].

use super::{
    convert::{
        external_proportions_from_source, material_selection_for_load, preform_spec_from_table,
    },
    effects_io::{
        apply_tier_surfaces, inclusions_from_table, inclusions_held_whole, structure_from_table,
        structure_held_whole, surface_columns_held_whole,
    },
    load::{
        MaterialResolution, TierTableFault, apply_tier_frosting, apply_tier_ids_and_targets,
        apply_tier_meet_picks, apply_tier_relations, cheater_offsets_from_native,
        material_resolution_of, raw_tier_frosting_from_native, raw_tier_ids_from_native,
        raw_tier_meet_picks_from_native, raw_tier_relations_from_native,
        raw_tier_targets_from_native, reserve_concave_ids, restore_concave_tiers,
        tier_from_table_with_full_geometry, tier_notes_from_native,
    },
    snapshot::{check_custom_snapshot, custom_snapshot_notes},
    unknown_keys::UnknownFileKeys,
    variant_io::{unknown_variant_name, variant_bands_have_unknown_keys},
};
use crate::{
    crystal_axis::CrystalAxisPlan,
    design::{
        ConcaveFrame, ConcaveTierError, ConstraintTier, Design, EdgeAbrasionEffects, RelationError,
        ScheduleMeta, StoneRenderEffects, TierId,
    },
};
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_formats::native::{
    ConcaveTierTable, CustomMaterialSnapshot, MaterialTable, MeetPickFacetTable, SurfaceColumns,
    TierTable,
    design::{
        self, AttachmentBlob, CrystalAxisPlanTable, DesignFile, DesignFileError, DesignMetadata,
        RenderEffectsTable, ScheduleTable, attachment_blobs,
    },
};
use std::{collections::BTreeMap, fmt, sync::Arc};

/// Why a design file could not be turned into a [`Design`].
#[derive(Debug)]
#[non_exhaustive]
pub enum DesignLoadError {
    /// The text is not a valid design file (see [`DesignFileError`]).
    File(DesignFileError),
    /// A tier has no `angle_deg` or `indices` (only reachable from a hand-built
    /// [`DesignFile`]; [`design::parse`] already refuses such a file).
    TierMissingGeometry {
        /// Zero-based position of the tier in the file.
        index: usize,
    },
    /// A concave tier names a tool or motion this build does not know, or holds a
    /// value that fails validation (an out-of-range angle or index, a name that
    /// clashes with a flat tier). Refused rather than repaired: the file is the
    /// only copy of what the cutter authored.
    ConcaveTier {
        /// Zero-based position among the concave tiers in the file.
        index: usize,
        /// What is wrong with it.
        error: ConcaveTierLoadError,
    },
    /// A tier's `angle_relation` cannot be read or satisfied: the text is not
    /// canonical, it names a tier the file does not have, tiers read each other in a
    /// loop, or the result is not a facet angle. Refused rather than repaired, like a
    /// concave tier.
    Relation {
        /// Zero-based position of the tier in the file.
        index: usize,
        /// What is wrong with it.
        error: RelationError,
    },
}

/// Why a concave tier of a design file is not usable.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ConcaveTierLoadError {
    /// The tool code or the motion word is not one this build knows; the text says which.
    UnknownWord(String),
    /// The tier holds a value that fails validation.
    Invalid(ConcaveTierError),
}

impl fmt::Display for ConcaveTierLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownWord(reason) => write!(f, "{reason}"),
            Self::Invalid(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ConcaveTierLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::UnknownWord(_) => None,
            Self::Invalid(error) => Some(error),
        }
    }
}

impl fmt::Display for DesignLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(e) => write!(f, "{e}"),
            Self::TierMissingGeometry { index } => write!(
                f,
                "tier {} has no recorded angle/indices to rebuild it from",
                index + 1
            ),
            Self::ConcaveTier { index, error } => {
                write!(f, "concave tier {} is not usable: {error}", index + 1)
            }
            Self::Relation { index, error } => {
                write!(
                    f,
                    "the relation for tier {} is not usable: {error}",
                    index + 1
                )
            }
        }
    }
}

impl std::error::Error for DesignLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::File(e) => Some(e),
            Self::ConcaveTier { error, .. } => Some(error),
            Self::Relation { error, .. } => Some(error),
            Self::TierMissingGeometry { .. } => None,
        }
    }
}

/// Everything [`design_from_file`] found.
#[derive(Debug)]
pub struct LoadedDesign {
    /// The loaded design.
    pub design: Design,
    /// Whether the material name is a built-in preset (see [`MaterialResolution`]).
    pub material_resolution: MaterialResolution,
    /// The printed proportions of the catalogue row the design came from, if any.
    pub printed_proportions: Option<ExternalProportions>,
    /// The custom-material snapshot, when the material is not a built-in preset and
    /// the file carried one -- see [`super::try_gem_material_from_custom_snapshot`].
    pub restorable_custom_material: Option<CustomMaterialSnapshot>,
    /// The history trail, oldest first.
    pub history_entries: Vec<String>,
    /// The file's `draft` flag: the design did not solve when it was saved.
    pub draft: bool,
    /// The `[meta]` table (all fields unset when the file has none).
    pub metadata: DesignMetadata,
    /// The attachments with their bytes decoded and verified, in file order.
    pub attachments: Vec<AttachmentBlob>,
    /// What the loader set aside or repaired while reading the file, one sentence per item
    /// (for example a saved meet pick it could not keep, a value of a newer version it keeps
    /// only to write it back, or a number it brought into range). Empty for a file read as
    /// written.
    pub load_notes: Vec<String>,
}

/// What an open message appends for [`LoadedDesign::load_notes`] (`" Notes: one; two."`);
/// empty when there is nothing to tell.
///
/// The notes are sentences of their own, so the full stop that ends each is left out before
/// they are joined.
#[must_use]
pub fn load_notes_suffix(notes: &[String]) -> String {
    if notes.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = notes
        .iter()
        .map(|note| note.trim_end_matches('.'))
        .collect();
    format!(" Notes: {}.", parts.join("; "))
}

fn schedule_meta_from_table(table: &ScheduleTable) -> ScheduleMeta {
    ScheduleMeta {
        gemcad_version: table.gemcad_version.clone(),
        gear_teeth: table.gear_teeth,
        gear_index_offset: table.gear_index_offset,
        symmetry_order: table.symmetry_order,
        mirror: table.mirror,
        refractive_index: table.refractive_index,
        headers: table.headers.clone(),
        footnotes: table.footnotes.clone(),
    }
}

/// The effects a `[render_effects]` table states, brought into range, and one sentence for each
/// part the design does not hold exactly as the file states it.
fn render_effects_from_table(table: &RenderEffectsTable) -> (StoneRenderEffects, Vec<String>) {
    let stated = StoneRenderEffects {
        inclusion_sigma_s: table.inclusion_sigma_s,
        c_axis_override_enabled: table.c_axis_override_enabled,
        c_axis_tilt_deg: table.c_axis_tilt_deg,
        c_axis_azimuth_deg: table.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: table.c_axis_second_azimuth_deg,
        girdle_frosted: table.girdle_frosted,
        edge_rounding_radius: table.edge_rounding_radius,
        inclusions: table.inclusions.as_ref().and_then(inclusions_from_table),
        structure: table.structure.as_ref().and_then(structure_from_table),
        edge_abrasion: EdgeAbrasionEffects {
            width: table.edge_abrasion_width,
            alpha: table.edge_abrasion_alpha,
            halo_rq_nm: table.edge_abrasion_halo_rq_nm,
        },
    };
    let effects = stated.sanitised();
    let mut notes = Vec::new();
    if effects != stated {
        notes.push(
            "A render effect value in the file was out of range or not a number and was brought \
             into range."
                .to_owned(),
        );
    }
    if let Some(inclusions) = &table.inclusions
        && !inclusions_held_whole(inclusions)
    {
        notes.push(if effects.inclusions.is_none() {
            format!(
                "The inclusion preset \"{}\" is not in this version's catalogue: the design opens \
                 without inclusions, and a save writes the stored setting back while the \
                 inclusions are unchanged.",
                inclusions.preset
            )
        } else {
            "Part of the inclusion setting was not understood or was out of range: the design \
             uses what this version reads, and a save writes the stored setting back while the \
             inclusions are unchanged."
                .to_owned()
        });
    }
    if let Some(structure) = &table.structure
        && !structure_held_whole(structure)
    {
        notes.push(if effects.structure.is_none() {
            format!(
                "The play-of-color pattern \"{}\" is not known to this version: the design opens \
                 without it, and a save writes the stored setting back while it is unchanged.",
                structure.pattern
            )
        } else {
            "Part of the play-of-color setting was not understood or was out of range: the \
             design uses what this version reads, and a save writes the stored setting back \
             while it is unchanged."
                .to_owned()
        });
    }
    (effects, notes)
}

/// Rebuilds a [`Design`] from a design file.
///
/// The file is checked first as [`design::parse`] checks a text (its structure and every
/// number, then the attachments), so a file built by hand is held to the same rules. Every
/// tier's id, note, cheater offset and target are read from the tier's own
/// record. A tier with no id gets a fresh one; ids the file names are kept. The
/// attachments are decoded and their size and SHA-256 checked in one pass, which also
/// yields the blobs. Tier relations are
/// restored and applied (a stored angle that drifted from its relation is corrected),
/// and keys this build does not claim are kept on [`Design::file_extras`] so the next
/// save writes them back.
///
/// # Errors
///
/// [`DesignLoadError::TierMissingGeometry`] for a tier without `angle_deg`/`indices`;
/// [`DesignLoadError::File`] wrapping the [`DesignFileError`] of the check, for example
/// [`DesignFileError::Attachments`] for attachments that do not verify;
/// [`DesignLoadError::Relation`] for a relation that cannot be read or satisfied.
pub fn design_from_file(file: DesignFile) -> Result<LoadedDesign, DesignLoadError> {
    design::validate_without_attachments(&file).map_err(|error| match error {
        DesignFileError::TierMissingGeometry { index } => {
            DesignLoadError::TierMissingGeometry { index }
        }
        other => DesignLoadError::File(other),
    })?;
    let attachments = attachment_blobs(&file.attachments)
        .map_err(|e| DesignLoadError::File(DesignFileError::Attachments(e)))?;
    design_from_verified(file, attachments)
}

/// The sentence for a tier whose surface finish this build cannot hold whole.
fn surface_note(name: &str) -> String {
    format!(
        "Tier {name}: its surface finish has a grade or a value this version does not know or \
         had to bring into range. The tier opens with what this version reads, and a save writes \
         the stored finish back while it is unchanged."
    )
}

/// Sets the render effects and the crystal axis plan of `design` from their tables, and adds
/// the notes their reading raised to `load_notes`.
fn apply_effects_and_axis_plan(
    design: &mut Design,
    render_effects: Option<&RenderEffectsTable>,
    crystal_axis_plan: Option<&CrystalAxisPlanTable>,
    load_notes: &mut Vec<String>,
) {
    if let Some(table) = render_effects {
        let (effects, effect_notes) = render_effects_from_table(table);
        design.render_effects = effects;
        load_notes.extend(effect_notes);
    }
    design.crystal_axis_plan = crystal_axis_plan
        .map(CrystalAxisPlan::from_table)
        .filter(|plan| !plan.is_blank());
    if let Some(table) = crystal_axis_plan {
        load_notes.extend(CrystalAxisPlan::repair_notes(table));
    }
}

/// Sets the material selection of `design` from the file's material table, checks the custom
/// snapshot, and adds the notes their reading raised to `load_notes`.
fn apply_material_for_load(
    design: &mut Design,
    material: &MaterialTable,
    load_notes: &mut Vec<String>,
) -> Result<(), DesignLoadError> {
    let (selection, material_notes) =
        material_selection_for_load(material).map_err(DesignLoadError::File)?;
    design.material = selection;
    load_notes.extend(material_notes);
    if let Some(custom) = &material.custom {
        check_custom_snapshot(custom).map_err(DesignLoadError::File)?;
        load_notes.extend(custom_snapshot_notes(custom));
    }
    Ok(())
}

/// Sets the refractive-index range choice of `design` from `meta`, with a sentence in `notes`
/// for each stated end that cannot be used.
fn apply_ri_range(design: &mut Design, meta: &DesignMetadata, notes: &mut Vec<String>) {
    design.ri_range_choice = meta.ri_range_choice();
    for key in meta.unused_ri_range_keys() {
        notes.push(format!(
            "The value of {key} is not a usable refractive index (a number of at most 1000000) \
             and is not used. The file keeps it."
        ));
    }
}

/// Restores the concave tiers of a file in the frame the file states for them.
fn restore_concave_in_frame(
    design: &mut Design,
    concave_tiers: Vec<ConcaveTierTable>,
    concave_frame: &str,
) -> Result<(), DesignLoadError> {
    if !concave_tiers.is_empty() {
        // The reader has refused any other string; the default only keeps this total.
        design.concave_frame = ConcaveFrame::from_file_str(concave_frame).unwrap_or_default();
    }
    restore_concave_tiers(design, concave_tiers)
        .map_err(|(index, error)| DesignLoadError::ConcaveTier { index, error })
}

/// The saved tiers as constraint tiers; a tier without its full geometry fails the load.
fn constraint_tiers_from_tables(
    tiers: Vec<TierTable>,
) -> Result<Vec<ConstraintTier>, DesignLoadError> {
    tiers
        .into_iter()
        .enumerate()
        .map(|(index, saved)| {
            tier_from_table_with_full_geometry(saved)
                .map_err(|fault| tier_fault_error(fault, index))
        })
        .collect()
}

/// The load error for `fault` of the tier at `index`. A kind this build does not know
/// is a file error naming the field, never a missing-geometry error. Pulled out of
/// [`constraint_tiers_from_tables`] so the mapping is tested without such a kind.
pub(super) fn tier_fault_error(fault: TierTableFault, index: usize) -> DesignLoadError {
    match fault {
        TierTableFault::MissingGeometry => DesignLoadError::TierMissingGeometry { index },
        TierTableFault::UnknownKind(field) => {
            DesignLoadError::File(DesignFileError::InvalidField {
                field,
                reason: format!("tier {} holds a kind this build does not know", index + 1),
            })
        }
    }
}

/// [`design_from_file`] for a file whose attachments are already decoded and verified
/// (`attachments`, as [`design::parse_verified`] returns them).
fn design_from_verified(
    file: DesignFile,
    attachments: Vec<AttachmentBlob>,
) -> Result<LoadedDesign, DesignLoadError> {
    let DesignFile {
        girdle_diameter_mm,
        draft,
        preform,
        material,
        schedule,
        source,
        history,
        render_effects,
        crystal_axis_plan,
        tiers,
        concave_tiers,
        concave_frame,
        meta,
        unknown,
        ..
    } = file;
    let notes = tier_notes_from_native(&tiers);
    let offsets = cheater_offsets_from_native(&tiers);
    let raw_ids = raw_tier_ids_from_native(&tiers);
    let raw_targets = raw_tier_targets_from_native(&tiers);
    let raw_relations = raw_tier_relations_from_native(&tiers);
    let raw_frosting = raw_tier_frosting_from_native(&tiers);
    let raw_meet_picks = raw_tier_meet_picks_from_native(&tiers);
    let raw_surfaces: Vec<_> = tiers.iter().map(TierTable::surface_columns).collect();
    // The keys this build does not claim, set aside before the tables are consumed;
    // the per-tier ones are matched to their tier's id once the ids are assigned.
    let tier_unknown: Vec<toml::Table> = tiers.iter().map(|t| t.unknown.clone()).collect();
    let concave_unknown: Vec<toml::Table> =
        concave_tiers.iter().map(|t| t.unknown.clone()).collect();
    let history_unknown = history.as_ref().map_or_default(|h| h.unknown.clone());
    let mut load_notes = Vec::new();
    let mut design = Design::new(
        preform_spec_from_table(&preform).map_err(DesignLoadError::File)?,
        schedule_meta_from_table(&schedule),
        constraint_tiers_from_tables(tiers)?,
    );
    design.girdle_diameter_mm = girdle_diameter_mm;
    apply_effects_and_axis_plan(
        &mut design,
        render_effects.as_ref(),
        crystal_axis_plan.as_ref(),
        &mut load_notes,
    );
    design.preform_y_offset = preform.y_offset;
    apply_material_for_load(&mut design, &material, &mut load_notes)?;
    apply_ri_range(&mut design, &meta, &mut load_notes);
    design.tier_notes = notes;
    design.cheater_offsets_deg = offsets;
    reserve_concave_ids(&mut design, &concave_tiers);
    apply_tier_ids_and_targets(&mut design, raw_ids, raw_targets);
    apply_tier_frosting(&mut design, &raw_frosting);
    load_notes.extend(apply_tier_meet_picks(&mut design, &raw_meet_picks));
    apply_tier_surfaces(&mut design, &raw_surfaces);
    apply_tier_relations(&mut design, &raw_relations)
        .map_err(|(index, error)| DesignLoadError::Relation { index, error })?;
    restore_concave_in_frame(&mut design, concave_tiers, &concave_frame)?;
    let surfaces = surfaces_not_held_whole(&design, &raw_surfaces, &mut load_notes);
    note_unknown_attachment_roles(&attachments, &mut load_notes);
    let extras = UnknownFileKeys {
        top: unknown,
        preform: preform.unknown,
        material: material.unknown.clone(),
        schedule: schedule.unknown,
        history: history_unknown,
        tiers: unknown_keys_by_id(&design.tier_ids, tier_unknown),
        concave_tiers: unknown_keys_by_id(&design.concave_tier_ids, concave_unknown),
        surfaces,
        source: source
            .as_ref()
            .map_or_default(|table| table.unknown.clone()),
        meet_picks: meet_picks_with_keys(&design.tier_ids, &raw_meet_picks),
        ..parked_tables(
            render_effects.as_ref(),
            crystal_axis_plan.as_ref(),
            &material,
        )
    };
    if !extras.is_empty() {
        design.file_extras = Some(Arc::new(extras));
    }

    let material_resolution = material_resolution_of(design.material.name.as_deref());
    let restorable_custom_material = matches!(material_resolution, MaterialResolution::Unresolved)
        .then(|| material.custom.clone())
        .flatten();
    Ok(LoadedDesign {
        design,
        material_resolution,
        printed_proportions: source.as_ref().map(external_proportions_from_source),
        restorable_custom_material,
        history_entries: history.map_or_else(Vec::new, |h| h.entries),
        draft,
        metadata: meta,
        attachments,
        load_notes,
    })
}

/// The tables of the file that this build holds less of than they state, and the unknown keys of
/// the tables that carry values: the render effects (and their two sub-tables), the crystal axis
/// plan and the color variant. Every other field of the result is empty.
fn parked_tables(
    render_effects: Option<&RenderEffectsTable>,
    crystal_axis_plan: Option<&CrystalAxisPlanTable>,
    material: &MaterialTable,
) -> UnknownFileKeys {
    UnknownFileKeys {
        render_effects: render_effects.map_or_default(|table| table.unknown.clone()),
        inclusions: render_effects
            .and_then(|table| table.inclusions.as_ref())
            .filter(|table| !inclusions_held_whole(table))
            .cloned(),
        structure: render_effects
            .and_then(|table| table.structure.as_ref())
            .filter(|table| !structure_held_whole(table))
            .cloned(),
        crystal_axis_plan: crystal_axis_plan
            .filter(|table| !CrystalAxisPlan::holds_whole(table))
            .cloned(),
        color_variant: material
            .color_variant
            .as_ref()
            .filter(|table| unknown_variant_name(table).is_some())
            .cloned(),
        color_variant_keys: material
            .color_variant
            .as_ref()
            .filter(|table| unknown_variant_name(table).is_none())
            .map_or_default(|table| table.unknown.clone()),
        color_variant_bands: material
            .color_variant
            .as_ref()
            .filter(|table| {
                unknown_variant_name(table).is_none() && variant_bands_have_unknown_keys(table)
            })
            .cloned(),
        ray_bands: material
            .custom
            .as_ref()
            .and_then(|custom| custom.absorption_ray_bands_per_mm.as_ref())
            .filter(|table| !table.unknown.is_empty())
            .cloned(),
        ..UnknownFileKeys::default()
    }
}

/// The `meet_pick` entries of the tiers whose entries carry keys this build does not claim, by
/// tier id (`raw` is in the order of `ids`).
fn meet_picks_with_keys(
    ids: &[TierId],
    raw: &[Vec<MeetPickFacetTable>],
) -> BTreeMap<TierId, Vec<MeetPickFacetTable>> {
    ids.iter()
        .copied()
        .zip(raw)
        .filter(|(_, facets)| facets.iter().any(|facet| !facet.unknown.is_empty()))
        .map(|(id, facets)| (id, facets.clone()))
        .collect()
}

/// The surface columns of the tiers whose record this build does not hold whole, by tier id,
/// with one sentence in `notes` for each.
fn surfaces_not_held_whole(
    design: &Design,
    raw: &[SurfaceColumns],
    notes: &mut Vec<String>,
) -> BTreeMap<TierId, SurfaceColumns> {
    let mut kept = BTreeMap::new();
    for (index, (columns, &id)) in raw.iter().zip(&design.tier_ids).enumerate() {
        if surface_columns_held_whole(columns, f64::from(design.meta.gear_teeth_abs())) {
            continue;
        }
        let name = design
            .tiers
            .get(index)
            .map_or("", |tier| tier.name.as_str());
        notes.push(surface_note(name));
        kept.insert(id, columns.clone());
    }
    kept
}

/// One sentence in `notes` for each attachment whose role this build does not know. The role
/// and every other unclaimed key stay on the blob itself (see [`AttachmentBlob::extensions`]).
fn note_unknown_attachment_roles(attachments: &[AttachmentBlob], notes: &mut Vec<String>) {
    for blob in attachments {
        if blob.extensions.holds_unknown_role() {
            notes.push(format!(
                "The attachment {} has a role this version does not know. It is kept as it is.",
                blob.name
            ));
        }
    }
}

/// The non-empty unknown-key tables of a tier list, matched to the tier ids in order.
fn unknown_keys_by_id(ids: &[TierId], unknown: Vec<toml::Table>) -> BTreeMap<TierId, toml::Table> {
    ids.iter()
        .copied()
        .zip(unknown)
        .filter(|(_, keys)| !keys.is_empty())
        .collect()
}

/// [`design::parse_verified`] plus the load of [`design_from_file`]: the one call that opens a
/// `.psdd` file's text. The attachments are decoded and checked once.
///
/// # Errors
///
/// [`DesignLoadError::File`] for text that is not a valid design file (including a
/// newer major version), or the error [`design_from_file`] returns.
pub fn design_from_str(text: &str) -> Result<LoadedDesign, DesignLoadError> {
    let (file, attachments) = design::parse_verified(text).map_err(DesignLoadError::File)?;
    design_from_verified(file, attachments)
}
