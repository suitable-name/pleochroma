//! Conversions from a [`Design`] to the self-contained `.psdd` design file
//! ([`pleochroma_formats::native::design::DesignFile`]). The reading side is
//! [`super::design_load`].
//!
//! The per-field conversions live in [`super::convert`], so a design survives
//! `Design -> file -> Design` unchanged, including one that came from a catalogue
//! `.asc` and its refractive-index range choice (stored in `[meta]`). Every tier is
//! written in full with its stable tier id; notes, cheater offsets and targets travel
//! inside the tier's own record, never matched to a tier by array position.

use super::{
    compat_color::CompatColorMemo,
    convert::{
        LegacyColor, concave_tier_tables, material_selection_from_table,
        material_table_from_selection, preform_table_from_spec, source_table_from_proportions,
        tier_table_from_tier,
    },
    effects_io::{inclusions_to_write, structure_to_write, surface_columns_to_write},
    snapshot::check_custom_snapshot,
    unknown_keys::UnknownFileKeys,
    variant_io::{carry_band_keys, parked_variant_still_applies},
};
use crate::{
    crystal_axis::CrystalAxisPlan,
    design::{
        Design, ScheduleMeta, StoneRenderEffects, TierFrosting, TierId, TierMeetPick, TierRelation,
    },
};
use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_formats::native::{
    CustomMaterialSnapshot, HistoryTable, MaterialTable, MeetPickFacetTable, RayBandsTable,
    SourceTable,
    design::{
        self, AttachmentBlob, CrystalAxisPlanTable, DesignFile, DesignFileError, DesignMetadata,
        RenderEffectsTable, RiRangeChoice, ScheduleTable,
    },
};

/// The most history entries a design file keeps; the newest are retained.
pub const DESIGN_HISTORY_LIMIT: usize = 200;

/// What a design file carries besides the [`Design`] itself and its printed
/// proportions: the custom-material snapshot, the history trail, the `[meta]`
/// descriptive table and the byte-exact attachments.
///
/// `Default` is "none of it".
#[derive(Debug, Clone, Default)]
pub struct DesignExtras<'a> {
    /// See [`CustomMaterialSnapshot`]. `Some` only when `design.material.name` names a custom
    /// material (not a built-in [`pleochroma::optics::materials::GemMaterial::by_name`] preset)
    /// that the caller's catalogue resolved. This crate has no catalogue to check that, so the
    /// caller must get it right.
    pub custom_material: Option<&'a CustomMaterialSnapshot>,
    /// Edit trail, oldest first; the newest [`DESIGN_HISTORY_LIMIT`] are written.
    pub history_entries: &'a [String],
    /// The `[meta]` table, with caller-supplied id and ISO-8601 UTC timestamps; `None`
    /// writes no table. See [`DesignMetadata`] for what belongs in it.
    pub metadata: Option<&'a DesignMetadata>,
    /// Files kept byte for byte, written in this order; limits (names, 64 MiB total)
    /// are checked by [`design::to_string`].
    pub attachments: &'a [AttachmentBlob],
}

fn schedule_table_from_meta(meta: &ScheduleMeta) -> ScheduleTable {
    ScheduleTable {
        gemcad_version: meta.gemcad_version.clone(),
        gear_teeth: meta.gear_teeth,
        gear_index_offset: meta.gear_index_offset,
        symmetry_order: meta.symmetry_order,
        mirror: meta.mirror,
        refractive_index: meta.refractive_index,
        headers: meta.headers.clone(),
        footnotes: meta.footnotes.clone(),
        unknown: toml::Table::new(),
    }
}

/// The `[render_effects]` table of `effects`. `extras` is what the file this design was opened
/// from held that this build could not hold whole (see [`UnknownFileKeys`]).
fn render_effects_table(
    effects: &StoneRenderEffects,
    extras: Option<&UnknownFileKeys>,
) -> RenderEffectsTable {
    RenderEffectsTable {
        inclusion_sigma_s: effects.inclusion_sigma_s,
        c_axis_override_enabled: effects.c_axis_override_enabled,
        c_axis_tilt_deg: effects.c_axis_tilt_deg,
        c_axis_azimuth_deg: effects.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: effects.c_axis_second_azimuth_deg,
        girdle_frosted: effects.girdle_frosted,
        edge_rounding_radius: effects.edge_rounding_radius,
        edge_abrasion_width: effects.edge_abrasion.width,
        edge_abrasion_alpha: effects.edge_abrasion.alpha,
        edge_abrasion_halo_rq_nm: effects.edge_abrasion.halo_rq_nm,
        inclusions: inclusions_to_write(
            effects.inclusions.as_ref(),
            extras.and_then(|keys| keys.inclusions.as_ref()),
        ),
        structure: structure_to_write(
            effects.structure.as_ref(),
            extras.and_then(|keys| keys.structure.as_ref()),
        ),
        unknown: extras.map_or_default(|keys| keys.render_effects.clone()),
    }
}

/// The newest [`DESIGN_HISTORY_LIMIT`] entries of `entries`.
fn bounded_history(entries: &[String]) -> Vec<String> {
    let start = entries.len().saturating_sub(DESIGN_HISTORY_LIMIT);
    entries.get(start..).unwrap_or_default().to_vec()
}

/// A picked corner as the `meet_pick` entries of its tier's file record: three facets, each
/// the facet's tier id and index-wheel position.
fn meet_pick_columns(pick: &TierMeetPick) -> Vec<MeetPickFacetTable> {
    pick.facets
        .iter()
        .map(|facet| MeetPickFacetTable::new(facet.tier.0, facet.index))
        .collect()
}

/// A tier's frosting as the two columns of its file record: the whole-tier flag and the
/// single frosted facets' positions (a polished tier is `(false, [])`, which is not written).
fn frosting_columns(frosting: Option<&TierFrosting>) -> (bool, Vec<f64>) {
    match frosting {
        Some(TierFrosting::Tier) => (true, Vec::new()),
        Some(TierFrosting::Facets(positions)) => (false, positions.clone()),
        None => (false, Vec::new()),
    }
}

/// The `[crystal_axis_plan]` table to write for `plan`. `parked` is the table the opened file
/// held: it is written back as read while the plan is still what the loader derived from it, and
/// only its unknown keys stay once the plan has changed.
fn plan_table_to_write(
    plan: Option<&CrystalAxisPlan>,
    parked: Option<&CrystalAxisPlanTable>,
) -> Option<CrystalAxisPlanTable> {
    let table = plan.map(CrystalAxisPlan::to_table);
    let Some(parked) = parked else {
        return table;
    };
    let held = Some(CrystalAxisPlan::from_table(parked)).filter(|record| !record.is_blank());
    if plan == held.as_ref() {
        return Some(parked.clone());
    }
    table.map(|mut table| {
        table.unknown.clone_from(&parked.unknown);
        table
    })
}

/// Whether the rows of `table` are the rows `parked` held, compared as `f32` (the precision the
/// design holds).
fn same_ray_rows(table: &RayBandsTable, parked: &RayBandsTable) -> bool {
    table.o_rows() == parked.o_rows()
        && table.e_rows() == parked.e_rows()
        && table.beta_rows() == parked.beta_rows()
}

/// Writes the parts of the opened file's material tables that this build kept aside back into
/// `material`: a color variant it could not read whole, the keys of a variant it reads (and of
/// its bands, while a band is unchanged), and the keys of the custom material's ray bands while
/// its rows are unchanged.
fn carry_material_keys(material: &mut MaterialTable, design: &Design, extras: &UnknownFileKeys) {
    match &extras.color_variant {
        Some(parked)
            if parked_variant_still_applies(
                parked,
                design.material.color_variant_override.is_some(),
                design.material.body_color_override,
            ) =>
        {
            material.color_variant = Some(parked.clone());
        }
        Some(_) => {}
        None => {
            if let Some(variant) = material.color_variant.as_mut() {
                variant.unknown.clone_from(&extras.color_variant_keys);
                if let Some(parked) = &extras.color_variant_bands {
                    carry_band_keys(variant, parked);
                }
            }
        }
    }
    if let Some(parked) = &extras.ray_bands
        && let Some(table) = material
            .custom
            .as_mut()
            .and_then(|custom| custom.absorption_ray_bands_per_mm.as_mut())
        && same_ray_rows(table, parked)
    {
        table.unknown.clone_from(&parked.unknown);
    }
}

/// The `meet_pick` entries to write for a tier whose pick is `pick`. `parked` holds the entries
/// the opened file had for this tier when they carried keys this build does not claim: they are
/// written back as read while `pick` still names the same facets.
fn meet_pick_to_write(
    pick: Option<&TierMeetPick>,
    parked: Option<&Vec<MeetPickFacetTable>>,
) -> Vec<MeetPickFacetTable> {
    let fresh = pick.map_or_default(meet_pick_columns);
    match parked {
        Some(parked)
            if parked.len() == fresh.len()
                && parked.iter().zip(&fresh).all(|(old, new)| {
                    old.tier == new.tier && old.at.to_bits() == new.at.to_bits()
                }) =>
        {
            parked.clone()
        }
        _ => fresh,
    }
}

/// `source` with the keys the opened file's `[source]` carried that this build does not claim;
/// a file with such keys and no printed proportions keeps a table of just those keys.
fn source_with_keys(
    source: Option<SourceTable>,
    extras: Option<&UnknownFileKeys>,
) -> Option<SourceTable> {
    let keys = extras
        .map(|extras| &extras.source)
        .filter(|keys| !keys.is_empty());
    match (source, keys) {
        (Some(mut table), Some(keys)) => {
            table.unknown.clone_from(keys);
            Some(table)
        }
        (None, Some(keys)) => Some(SourceTable {
            unknown: keys.clone(),
            ..SourceTable::default()
        }),
        (source, None) => source,
    }
}

fn build_file(
    design: &Design,
    source: Option<SourceTable>,
    custom: Option<&CustomMaterialSnapshot>,
    history: &[String],
    legacy: LegacyColor<'_>,
) -> DesignFile {
    let extras = design.file_extras.as_deref();
    // A design whose id list is not in step with its tiers (built by pushing onto
    // `tiers` directly) gets one synthetic id per position, consistently. Everything that is
    // looked up by the tier's id is then left out together: relations, frosting, meet picks,
    // targets and surfaces.
    let ids_in_step = design.tier_ids.len() == design.tiers.len();
    if !ids_in_step {
        tracing::debug!(
            ids = design.tier_ids.len(),
            tiers = design.tiers.len(),
            "the tier ids are not in step with the tiers: relations, frosting, meet picks, \
             targets and surfaces are not written"
        );
    }
    let tiers = design
        .tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| {
            let id = ids_in_step
                .then(|| design.tier_id_at(index))
                .flatten()
                .unwrap_or(TierId(index as u64));
            let (frosted, frosted_facets) =
                frosting_columns(ids_in_step.then(|| design.tier_frosting(index)).flatten());
            let surface = ids_in_step.then(|| design.tier_surface(index)).flatten();
            tier_table_from_tier(
                tier,
                design.tier_notes.get(&index).cloned(),
                design.cheater_offsets_deg.get(&index).copied(),
                Some(id),
                ids_in_step.then(|| design.tier_target(index)).flatten(),
            )
            .with_angle_deg(Some(tier.angle_deg))
            .with_angle_relation(
                ids_in_step
                    .then(|| design.tier_relation(index))
                    .flatten()
                    .map(TierRelation::to_canonical),
            )
            .with_frosting(frosted, frosted_facets)
            .with_meet_pick(meet_pick_to_write(
                ids_in_step.then(|| design.tier_meet_pick(index)).flatten(),
                extras.and_then(|keys| keys.meet_picks.get(&id)),
            ))
            .with_surface(surface_columns_to_write(
                surface,
                extras.and_then(|keys| keys.surfaces.get(&id)),
                f64::from(design.meta.gear_teeth_abs()),
            ))
        })
        .collect();
    let mut material =
        material_table_from_selection(&design.material, legacy).with_custom(custom.cloned());
    if let Some(extras) = extras {
        carry_material_keys(&mut material, design, extras);
    }
    // The version follows the content (see the schema docs in `pleochroma_formats::native`).
    // A concave tier list needs version 2 at least.
    let file = DesignFile::new(
        preform_table_from_spec(&design.preform, design.preform_y_offset),
        material,
        schedule_table_from_meta(&design.meta),
        design.girdle_diameter_mm,
        tiers,
    )
    .with_history(HistoryTable::new(bounded_history(history)))
    // Written only when an effect is on, so a design without effects keeps its bytes.
    .with_render_effects(render_effects_table(&design.render_effects, extras))
    // Written only for a design the Rough Planner handed over, so other files keep their bytes.
    .with_crystal_axis_plan(plan_table_to_write(
        design.crystal_axis_plan.as_ref(),
        extras.and_then(|keys| keys.crystal_axis_plan.as_ref()),
    ))
    // Also sets `version = 2` and the frame, and only when the list is non-empty. The
    // frame is the design's own, so a design opened as `v0` is saved as `v0`.
    .with_concave_tiers_in(design.concave_frame.as_str(), concave_tier_tables(design));
    let file = with_unknown_keys(file, design);
    match source_with_keys(source, extras) {
        Some(source) => file.with_source(source),
        None => file,
    }
}

/// Writes back the keys the file this design was opened from carried and this build
/// does not claim (see [`UnknownFileKeys`]). A design that was not opened from a
/// design file has none, and `file` is returned unchanged.
fn with_unknown_keys(mut file: DesignFile, design: &Design) -> DesignFile {
    let Some(extras) = design.file_extras.as_deref() else {
        return file;
    };
    file.unknown.clone_from(&extras.top);
    file.preform.unknown.clone_from(&extras.preform);
    file.material.unknown.clone_from(&extras.material);
    file.schedule.unknown.clone_from(&extras.schedule);
    if !extras.history.is_empty() {
        file.history
            .get_or_insert_with(|| HistoryTable::new(Vec::new()))
            .unknown
            .clone_from(&extras.history);
    }
    for table in &mut file.tiers {
        if let Some(keys) = table.tier_id.and_then(|id| extras.tiers.get(&TierId(id))) {
            table.unknown.clone_from(keys);
        }
    }
    for (table, id) in file.concave_tiers.iter_mut().zip(&design.concave_tier_ids) {
        if let Some(keys) = extras.concave_tiers.get(id) {
            table.unknown.clone_from(keys);
        }
    }
    file
}

/// Builds the self-contained design file for `design`.
///
/// `printed_proportions` becomes the `[source]` table (nothing is written when it is
/// all-`None`). `extras` supplies the custom-material snapshot, the history trail
/// (bounded to [`DESIGN_HISTORY_LIMIT`], newest kept), the `[meta]` table and the
/// attachments. A design whose [`Design::ri_range_choice`] is not `Off` writes it into the
/// `[meta]` table it gets (an `Off` choice leaves the table as given). The `draft` flag is
/// `false`; a caller that knows the design did not solve uses [`design_to_string_with_draft`]
/// or sets [`DesignFile::draft`] and writes the file with [`design_file_to_string`].
///
/// Infallible: `[meta]` and attachment limits are checked by [`design::to_string`]
/// (and so by [`design_to_string`]), which is where an oversize or duplicate-named
/// attachment surfaces as a typed error.
#[must_use]
pub fn design_to_file(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
) -> DesignFile {
    design_to_file_remembering(
        design,
        printed_proportions,
        extras,
        &CompatColorMemo::default(),
    )
}

/// [`design_to_file`] for an owner that saves the same document again: the legacy color
/// triple of a color variant is taken from `memo`, which solves only when its inputs changed.
#[must_use]
pub fn design_to_file_remembering(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    memo: &CompatColorMemo,
) -> DesignFile {
    file_with_legacy(
        design,
        printed_proportions,
        extras,
        LegacyColor::Solved(memo),
    )
}

fn file_with_legacy(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    legacy: LegacyColor<'_>,
) -> DesignFile {
    let mut meta = extras.metadata.cloned().unwrap_or_default();
    if design.ri_range_choice != RiRangeChoice::Off {
        meta.set_ri_range_choice(design.ri_range_choice);
    }
    build_file(
        design,
        printed_proportions.map(source_table_from_proportions),
        extras.custom_material,
        extras.history_entries,
        legacy,
    )
    .with_meta(meta)
    // Each blob carries what its own entry held beyond this build's fields.
    .with_attachments(extras.attachments)
}

/// The file record that names `design`, for an identity key.
///
/// It is [`design_to_file`] without the legacy color triple of a color variant. The triple is a
/// function of the variant and the host, which the record holds, so it adds nothing to an
/// identity and costs a solve per call. The record is not a design file to write: use [`design_to_file`] for that.
#[must_use]
pub fn design_to_identity_file(design: &Design) -> DesignFile {
    file_with_legacy(design, None, &DesignExtras::default(), LegacyColor::Omitted)
}

/// What [`design_to_string`] and [`design_to_string_with_draft`] check of the design itself:
/// the tier relations must evaluate and the concave tiers must be valid, so the file they
/// write is one this build opens.
fn check_design_for_save(design: &Design) -> Result<(), DesignFileError> {
    design
        .evaluate_relations()
        .map_err(|error| DesignFileError::InvalidField {
            field: "tiers.angle_relation",
            reason: error.to_string(),
        })?;
    design
        .validate_concave_tiers()
        .map_err(|(index, error)| DesignFileError::InvalidField {
            field: "concave_tiers",
            reason: format!("concave tier {}: {error}", index + 1),
        })
}

/// What the checked writers check of the material tables of `file`: the selection must read
/// back as this build reads it, and a custom-material snapshot must hold usable numbers.
fn check_file_material(file: &DesignFile) -> Result<(), DesignFileError> {
    material_selection_from_table(&file.material)?;
    if let Some(custom) = &file.material.custom {
        check_custom_snapshot(custom)?;
    }
    Ok(())
}

/// [`design::to_string`] for a file built by [`design_to_file`], after a check.
///
/// The check covers what that
/// function leaves to the writer: the material tables must read back as this build reads them
/// (a color variant with a non-positive width or more bands than the GPU holds, a color
/// pattern the codec refuses, a non-finite color, a custom-material snapshot with an unusable
/// number). Every save of a design goes through this function or [`design_to_string`], so the
/// file written is never one the reader refuses.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for a material table the reader would refuse or a `[meta]`
/// value it would refuse, [`DesignFileError::Attachments`] for a bad, duplicate or oversize
/// attachment, and [`DesignFileError::Serialize`] (in practice unreachable).
pub fn design_file_to_string(file: &DesignFile) -> Result<String, DesignFileError> {
    check_file_material(file)?;
    design::to_string(file)
}

/// [`design_to_file`] plus [`design_file_to_string`]: the text to write to a `.psdd`
/// file. The design's own tier relations and concave tiers are checked too.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for a `[meta]` value or a material table the reader would
/// refuse, for a tier relation that does not evaluate and for a concave tier that is not valid,
/// [`DesignFileError::Attachments`] for a bad, duplicate or oversize attachment, and
/// [`DesignFileError::Serialize`] (in practice unreachable).
pub fn design_to_string(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
) -> Result<String, DesignFileError> {
    design_to_string_with_draft(design, printed_proportions, extras, false)
}

/// [`design_to_string`] with the file's `draft` flag set to `draft`: the design did not solve
/// when it was saved (see [`crate::native::CatalogueAsc::draft_reason`]).
///
/// # Errors
///
/// The same as [`design_to_string`].
pub fn design_to_string_with_draft(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    draft: bool,
) -> Result<String, DesignFileError> {
    let memo = CompatColorMemo::default();
    design_to_string_remembering(design, printed_proportions, extras, draft, &memo)
}

/// [`design_to_string_with_draft`] for an owner that saves the same document again, see
/// [`design_to_file_remembering`]. The text is the same as without a memo.
///
/// # Errors
///
/// The same as [`design_to_string`].
pub fn design_to_string_remembering(
    design: &Design,
    printed_proportions: Option<&ExternalProportions>,
    extras: &DesignExtras<'_>,
    draft: bool,
    memo: &CompatColorMemo,
) -> Result<String, DesignFileError> {
    check_design_for_save(design)?;
    let file =
        design_to_file_remembering(design, printed_proportions, extras, memo).with_draft(draft);
    design_file_to_string(&file)
}
