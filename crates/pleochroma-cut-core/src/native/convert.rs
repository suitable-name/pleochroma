//! Conversions between the on-disk mirror types of [`pleochroma_formats::native`] and this
//! crate's editor types.
//!
//! The editor types are [`Design`], [`ConstraintTier`], [`MaterialSelection`] and
//! [`PreformSpec`]. `pleochroma`'s [`pleochroma::geometry::meet_solver::MeetConstraint`] is
//! converted too. These need the editor types, so they live here, not in the format crate.
//! The color variant lives in [`super::variant_io`] and the custom-material snapshot in
//! [`super::snapshot`].
//!
//! These are free functions, not `From`/`Into` impls. Most pairs involve two foreign types
//! (the mirror types and `MeetConstraint`), and the orphan rules do not allow a trait impl
//! between two types that are both foreign to this crate.

use super::{
    compat_color::CompatColorMemo,
    design_load::ConcaveTierLoadError,
    variant_io::{color_variant_from_table, color_variant_to_table, variant_is_current},
};
use crate::{
    design::{ConcaveTier, ConcaveTool, ConstraintTier, Design, TierId, TierTarget, ToolMotion},
    material::{MaterialSelection, pattern::ColorPattern},
    preform::{PlaneSet, PreformShape, PreformSpec},
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::MeetConstraint,
        stone_metrics::{ExternalProportions, measure_solid},
    },
    optics::materials::GemMaterial,
};
use pleochroma_formats::native::{
    ConcaveTierTable, MaterialTable, NativeMeetConstraint, NativePreformShape, NativeTierTarget,
    PreformTable, SourceTable, TierTable, design::DesignFileError,
};
use std::sync::Arc;

pub(super) fn native_meet_constraint_from(constraint: &MeetConstraint) -> NativeMeetConstraint {
    match constraint {
        MeetConstraint::MeetExisting => NativeMeetConstraint::MeetExisting,
        MeetConstraint::MeetNamed(names) => NativeMeetConstraint::MeetNamed {
            names: names.clone(),
        },
        MeetConstraint::ScaleReference(mast) => {
            NativeMeetConstraint::ScaleReference { mast: *mast }
        }
    }
}

/// The editor constraint of a saved one, or `None` for a kind a newer build wrote that this
/// build does not know ([`NativeMeetConstraint`] is `#[non_exhaustive]`). The loader refuses
/// such a file instead of guessing a constraint: the file is the only copy of what the cutter
/// authored.
pub(super) fn meet_constraint_from_native(
    constraint: NativeMeetConstraint,
) -> Option<MeetConstraint> {
    match constraint {
        NativeMeetConstraint::MeetExisting => Some(MeetConstraint::MeetExisting),
        NativeMeetConstraint::MeetNamed { names } => Some(MeetConstraint::MeetNamed(names)),
        NativeMeetConstraint::ScaleReference { mast } => Some(MeetConstraint::ScaleReference(mast)),
        _ => None,
    }
}

/// Mirrors a [`TierTarget`] into its on-disk [`NativeTierTarget`].
#[must_use]
pub(super) const fn native_tier_target_from(target: TierTarget) -> NativeTierTarget {
    match target {
        TierTarget::DepthMm(mm) => NativeTierTarget::DepthMm { mm },
        TierTarget::GirdleThicknessMm(mm) => NativeTierTarget::GirdleThicknessMm { mm },
        TierTarget::TableWidthMm(mm) => NativeTierTarget::TableWidthMm { mm },
        TierTarget::GirdleThicknessRatio(ratio) => NativeTierTarget::GirdleThicknessRatio { ratio },
        TierTarget::TableWidthRatio(ratio) => NativeTierTarget::TableWidthRatio { ratio },
        TierTarget::CenterPoint => NativeTierTarget::CenterPoint,
    }
}

/// The inverse of [`native_tier_target_from`]; `None` for a target kind this build does not
/// know ([`NativeTierTarget`] is `#[non_exhaustive]`), which the loader refuses.
#[must_use]
pub(super) const fn tier_target_from_native(target: NativeTierTarget) -> Option<TierTarget> {
    Some(match target {
        NativeTierTarget::DepthMm { mm } => TierTarget::DepthMm(mm),
        NativeTierTarget::GirdleThicknessMm { mm } => TierTarget::GirdleThicknessMm(mm),
        NativeTierTarget::TableWidthMm { mm } => TierTarget::TableWidthMm(mm),
        NativeTierTarget::GirdleThicknessRatio { ratio } => TierTarget::GirdleThicknessRatio(ratio),
        NativeTierTarget::TableWidthRatio { ratio } => TierTarget::TableWidthRatio(ratio),
        NativeTierTarget::CenterPoint => TierTarget::CenterPoint,
        _ => return None,
    })
}

/// Mirrors a [`PreformShape`] into its on-disk [`NativePreformShape`]. A plane set is
/// written as its `[nx, ny, nz, m]` rows, in order, with its source note.
pub(super) fn native_preform_shape_from(shape: &PreformShape) -> NativePreformShape {
    match shape {
        PreformShape::Block => NativePreformShape::Block,
        PreformShape::Cylinder { sides } => NativePreformShape::Cylinder {
            sides: u32::try_from(*sides).unwrap_or(u32::MAX),
        },
        PreformShape::Planes(set) => NativePreformShape::Planes {
            planes: set
                .planes
                .iter()
                .map(|&(n, m)| [n.x, n.y, n.z, m])
                .collect(),
            source: set.source.clone(),
        },
    }
}

/// The inverse of [`native_preform_shape_from`]; the rows come back bit for bit.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `preform.shape` when the shape is a kind this build
/// does not know ([`NativePreformShape`] is `#[non_exhaustive]`).
pub(super) fn preform_shape_from_native(
    shape: &NativePreformShape,
) -> Result<PreformShape, DesignFileError> {
    known_preform_shape(match shape {
        NativePreformShape::Block => Some(PreformShape::Block),
        NativePreformShape::Cylinder { sides } => Some(PreformShape::Cylinder {
            sides: usize::try_from(*sides).unwrap_or(usize::MAX),
        }),
        NativePreformShape::Planes { planes, source } => {
            Some(PreformShape::Planes(Arc::new(PlaneSet {
                planes: planes
                    .iter()
                    .map(|&[nx, ny, nz, m]| (DVec3::new(nx, ny, nz), m))
                    .collect(),
                source: source.clone(),
            })))
        }
        _ => None,
    })
}

/// `converted` (what the match of [`preform_shape_from_native`] built), or the
/// `preform.shape` error when the shape was a kind this build does not know (`None`, F24).
/// Pulled out so the refusal is tested without such a kind, which cannot be built outside the
/// format crate.
pub(super) fn known_preform_shape(
    converted: Option<PreformShape>,
) -> Result<PreformShape, DesignFileError> {
    converted
        .ok_or_else(|| preform_file_error("a preform shape this build does not know".to_owned()))
}

/// `y_offset` mirrors [`Design::preform_y_offset`]. It is a design-level anchor that
/// `PreformSpec` does not carry, so it rides alongside the mirrored spec fields.
#[must_use]
pub(super) fn preform_table_from_spec(spec: &PreformSpec, y_offset: f64) -> PreformTable {
    PreformTable::new(
        native_preform_shape_from(&spec.shape),
        spec.half_width,
        spec.length_over_width,
        spec.depth,
    )
    .with_y_offset(y_offset)
}

const fn preform_file_error(reason: String) -> DesignFileError {
    DesignFileError::InvalidField {
        field: "preform.shape",
        reason,
    }
}

/// The plane count below which a set cannot close a solid.
const MIN_PLANE_SET_PLANES: usize = 4;

/// The spec's size fields are read back exactly as the table holds them (a plane set's
/// are its recorded bounding box; they are not recomputed from the planes).
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `preform.shape` when a plane set has fewer than four
/// planes, a plane without a normal, or does not close into a finite solid of positive volume
/// (the check of [`PreformSpec::from_planes`]), or when a block or cylinder has a half width,
/// length ratio or depth that is not a positive number.
pub(super) fn preform_spec_from_table(
    table: &PreformTable,
) -> Result<PreformSpec, DesignFileError> {
    let shape = preform_shape_from_native(&table.shape)?;
    if let PreformShape::Planes(set) = &shape {
        if set.planes.len() < MIN_PLANE_SET_PLANES {
            return Err(preform_file_error(format!(
                "a plane set of {} planes cannot close a solid, it needs at least \
                 {MIN_PLANE_SET_PLANES}",
                set.planes.len()
            )));
        }
        if let Some(row) = set.planes.iter().position(|(normal, _)| {
            let length_squared = normal.length_squared();
            !length_squared.is_finite() || length_squared <= 0.0
        }) {
            return Err(preform_file_error(format!(
                "plane {} has no normal direction",
                row + 1
            )));
        }
        if measure_solid(&set.planes).is_none() {
            return Err(preform_file_error(
                "the planes do not close into a finite solid of positive volume".to_owned(),
            ));
        }
    } else {
        let sizes = [
            ("half_width", table.half_width),
            ("length_over_width", table.length_over_width),
            ("depth", table.depth),
        ];
        if let Some((name, value)) = sizes
            .into_iter()
            .find(|(_, value)| !(value.is_finite() && *value > 0.0))
        {
            return Err(preform_file_error(format!(
                "{name} {value} is not a positive number"
            )));
        }
    }
    Ok(PreformSpec {
        shape,
        half_width: table.half_width,
        length_over_width: table.length_over_width,
        depth: table.depth,
    })
}

/// Whether a material table holds the legacy triple of a color variant.
#[derive(Clone, Copy, Debug)]
pub(super) enum LegacyColor<'a> {
    /// The triple is written (a design file), solved through the document's memo.
    Solved(&'a CompatColorMemo),
    /// The triple is left out: the table is an identity, which the variant and host already fix.
    Omitted,
}

#[must_use]
pub(super) fn material_table_from_selection(
    selection: &MaterialSelection,
    legacy: LegacyColor<'_>,
) -> MaterialTable {
    let table = MaterialTable::new(
        selection.name.clone(),
        selection.specific_gravity_override,
        selection.refractive_index_override,
    );
    let mut table = if let Some(choice) = &selection.color_variant_override {
        // The variant wins on load. The legacy fields written next to it are only the fallback
        // an older build shows: the nearest triple of the variant's own color, not the
        // selection's possibly stale triple or bands. The triple is also recorded in the
        // variant table, so a reader can tell when an older build changed the top-level one.
        match legacy {
            LegacyColor::Solved(memo) => {
                let fallback = memo.triple(choice, selection.name.as_deref());
                table
                    .with_body_color_override(Some(body_color_to_table(fallback)))
                    .with_color_variant(Some(color_variant_to_table(choice, Some(fallback))))
            }
            // An identity names the variant and the host, from which the triple follows;
            // it does not pay the solve.
            LegacyColor::Omitted => {
                table.with_color_variant(Some(color_variant_to_table(choice, None)))
            }
        }
    } else {
        table
            .with_body_color_override(selection.body_color_override.map(body_color_to_table))
            .with_body_color_bands_override(
                selection
                    .body_color_bands_override
                    .as_ref()
                    .filter(|b| !b.is_empty())
                    .map(|rows| rows.iter().copied().map(body_color_to_table).collect()),
                selection.absorption_path_scale_override.map(stored_f64),
            )
    };
    table.color_pattern_override = selection.color_pattern_override.as_ref().map(pattern_text);
    table
}

/// The text a design file holds for `pattern`. A pattern the codec refuses is written as the
/// plain serialisation, so the reader's check (and the checked writer's read-back) refuses it
/// by name instead of the writer dropping it.
fn pattern_text(pattern: &ColorPattern) -> String {
    crate::material::pattern::encode_pattern(pattern)
        .or_else(|_| serde_json::to_string(pattern))
        .unwrap_or_default()
}

// The `f64` the file stores for `v`: its shortest round-trip decimal read as `f64`.
pub(super) use pleochroma_formats::native::stored_f64;

/// A stored `f64` material value at the `f32` precision the renderer and `GemMaterial` use.
///
/// A value outside the `f32` range becomes an infinity and one that is not a number stays so;
/// the readers that take a file's numbers check the result with `is_finite`.
pub(super) fn narrow(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// `f32` triple -> the `f64` triple `MaterialTable` stores, each component through its
/// shortest round-trip decimal ([`stored_f64`]). A plain `f64::from(0.2f32)` would serialise
/// as `0.20000000298023224`, which a cutter would see for a color picked as "0.2". The decimal
/// identifies the `f32` uniquely, so [`checked_body_color`] returns the identical bits.
pub(super) fn body_color_to_table(rgb: [f32; 3]) -> [f64; 3] {
    rgb.map(stored_f64)
}

const fn material_file_error(field: &'static str, reason: String) -> DesignFileError {
    DesignFileError::InvalidField { field, reason }
}

/// The inverse of [`body_color_to_table`]: nearest `f32` per component, which for a
/// value written by that function is the original `f32` exactly.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `field` when a component is not finite or is negative
/// at the `f32` precision.
fn checked_body_color(field: &'static str, rgb: [f64; 3]) -> Result<[f32; 3], DesignFileError> {
    let narrowed = rgb.map(narrow);
    if narrowed.iter().all(|v| v.is_finite() && *v >= 0.0) {
        Ok(narrowed)
    } else {
        Err(material_file_error(
            field,
            format!("{rgb:?} must be three finite numbers, none negative"),
        ))
    }
}

/// The color variant a material table holds, with `notes` told what was set aside.
///
/// A variant with a name this build does not know, an unusable variant (a lenient read only)
/// and a variant an older build left behind are each left out, and `notes` gets a sentence.
fn variant_of_table(
    table: &MaterialTable,
    lenient: bool,
    notes: &mut Vec<String>,
) -> Result<Option<crate::material::VariantChoice>, DesignFileError> {
    let mut variant = None;
    if let Some(variant_table) = &table.color_variant {
        match color_variant_from_table(variant_table) {
            Ok(Some(found)) => variant = Some(found),
            Ok(None) => notes.push(format!(
                "The color variant \"{}\" uses a name this version does not know. The design \
                 opens with the legacy color stored next to it, and a save writes the variant \
                 back while that color is unchanged.",
                variant_table.label
            )),
            Err(error) if lenient => notes.push(format!(
                "The color variant \"{}\" was left out because it is not usable ({error}). The \
                 design opens with the legacy color stored next to it.",
                variant_table.label
            )),
            Err(error) => return Err(error),
        }
    }
    if let Some(found) = &variant
        && !variant_is_current(table)
    {
        tracing::warn!(
            label = %found.label,
            "the color variant was changed by an older version (the color next to it \
             differs from the one recorded inside it): the design opens with that color"
        );
        notes.push(format!(
            "The color variant \"{}\" was changed by an older version: the design opens with \
             the color stored next to it.",
            found.label
        ));
        variant = None;
    }
    Ok(variant)
}

fn selection_from_table(
    table: &MaterialTable,
    lenient: bool,
) -> Result<(MaterialSelection, Vec<String>), DesignFileError> {
    let mut notes = Vec::new();
    let pattern = table
        .color_pattern_override
        .as_deref()
        .map(|text| -> Result<_, DesignFileError> {
            let pattern =
                crate::material::pattern::decode_pattern(text).map_err(pattern_file_error)?;
            crate::material::pattern::apply_color_pattern(
                GemMaterial::diamond(),
                &pattern,
                f64::from(pleochroma::render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM),
            )
            .map_err(pattern_file_error)?;
            Ok(pattern)
        })
        .transpose()?;
    let variant = variant_of_table(table, lenient, &mut notes)?;
    // A variant wins over the legacy fields written next to it, so they are dropped on load.
    let legacy = variant.is_none();
    let body_color_override = table
        .body_color_override
        .filter(|_| legacy)
        .map(|rgb| checked_body_color("material.body_color_override", rgb))
        .transpose()?;
    let bands = table
        .body_color_bands_override
        .as_ref()
        .filter(|b| legacy && !b.is_empty());
    let body_color_bands_override = bands
        .map(|rows| {
            rows.iter()
                .map(|&rgb| checked_body_color("material.body_color_bands_override", rgb))
                .collect::<Result<Vec<_>, _>>()
        })
        .transpose()?;
    let absorption_path_scale_override = bands
        .and(table.absorption_path_scale_override)
        .map(|scale| {
            let narrowed = narrow(scale);
            if narrowed.is_finite() && narrowed >= 0.0 {
                Ok(narrowed)
            } else {
                Err(material_file_error(
                    "material.absorption_path_scale_override",
                    format!("{scale} is not a finite number that is not negative"),
                ))
            }
        })
        .transpose()?;
    if let Some(ri) = table.refractive_index_override
        && !(narrow(ri).is_finite() && ri > 1.0)
    {
        return Err(material_file_error(
            "material.refractive_index_override",
            format!("{ri} is not a finite number above 1"),
        ));
    }
    let selection = MaterialSelection {
        name: table.name.clone(),
        specific_gravity_override: table.specific_gravity_override,
        refractive_index_override: table.refractive_index_override,
        body_color_override,
        body_color_bands_override,
        absorption_path_scale_override,
        color_pattern_override: pattern,
        color_variant_override: variant,
    };
    Ok((selection, notes))
}

/// The selection a material table holds, read as strictly as the file writer checks it: this is
/// the check the checked writers run on the table they are about to write.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `material.color_pattern_override` when the pattern
/// does not decode or apply, for `material.color_variant` when a variant this build knows is
/// not usable (see [`color_variant_from_table`]), for `material.body_color_override` or
/// `material.body_color_bands_override` when a component is not finite or is negative, for
/// `material.absorption_path_scale_override` when it is not a finite number that is not
/// negative, and for `material.refractive_index_override` when it is not a finite number above
/// 1.
pub(super) fn material_selection_from_table(
    table: &MaterialTable,
) -> Result<MaterialSelection, DesignFileError> {
    selection_from_table(table, false).map(|(selection, _)| selection)
}

/// [`material_selection_from_table`] for a file being opened: a color variant this build knows
/// but cannot use is left out with a sentence in the returned notes, and the design opens with
/// the legacy color stored next to it. The notes also name a variant with an unknown name and
/// one an older build changed.
///
/// # Errors
///
/// The errors of [`material_selection_from_table`], except the one for an unusable variant.
pub(super) fn material_selection_for_load(
    table: &MaterialTable,
) -> Result<(MaterialSelection, Vec<String>), DesignFileError> {
    selection_from_table(table, true)
}

fn pattern_file_error(error: impl std::fmt::Display) -> DesignFileError {
    DesignFileError::InvalidField {
        field: "material.color_pattern_override",
        reason: error.to_string(),
    }
}

/// Mirrors an [`ExternalProportions`] into its on-disk [`SourceTable`] row.
#[must_use]
pub(super) fn source_table_from_proportions(props: &ExternalProportions) -> SourceTable {
    SourceTable {
        vol_w3: props.vol_w3,
        lw: props.lw,
        cw: props.cw,
        pw: props.pw,
        hw: props.hw,
        unknown: toml::Table::new(),
    }
}

/// The inverse of [`source_table_from_proportions`].
#[must_use]
pub(super) const fn external_proportions_from_source(table: &SourceTable) -> ExternalProportions {
    ExternalProportions {
        vol_w3: table.vol_w3,
        lw: table.lw,
        cw: table.cw,
        pw: table.pw,
        hw: table.hw,
    }
}

/// Mirrors one editor tier into its on-disk row.
///
/// The imported meet and the `.asc` file's original `G` note ride along, so a reload can
/// restore the "Adopt Meet" action and re-export the file's real note text.
///
/// `note`, `cheater_offset_deg`, `tier_id` and `target` are this tier's entries from the
/// [`Design`] maps. They are keyed by position or by [`TierId`], so the caller looks each up
/// by the tier's position and passes it in.
///
/// `tier.indices` is written as authored, never shifted. The shift that
/// `Design::to_asc_schedule_from_solved_with_cheater_offsets` bakes into an exported `.asc`
/// must not be read back as the tier's base indices on the next load.
#[must_use]
pub(super) fn tier_table_from_tier(
    tier: &ConstraintTier,
    note: Option<String>,
    cheater_offset_deg: Option<f64>,
    tier_id: Option<TierId>,
    target: Option<TierTarget>,
) -> TierTable {
    TierTable::new(
        tier.name.clone(),
        native_meet_constraint_from(&tier.constraint),
        tier.detached.clone(),
    )
    .with_indices(Some(tier.indices.clone()))
    .with_imported_meet(tier.imported_meet.as_ref().map(native_meet_constraint_from))
    .with_original_notes(tier.original_notes.clone())
    .with_note(note)
    .with_cheater_offset_deg(cheater_offset_deg)
    .with_tier_id(tier_id.map(TierId::value))
    .with_target(target.map(native_tier_target_from))
}

/// A concave tier as its file record: the tool and motion become the standard's
/// own strings, everything else is copied, so the conversion is lossless in both
/// directions (see [`concave_tier_from_table`]).
#[must_use]
pub(super) fn concave_tier_table_from_tier(tier: &ConcaveTier) -> ConcaveTierTable {
    ConcaveTierTable {
        name: tier.name.clone(),
        angle_deg: tier.angle_deg,
        indices: tier.indices.clone(),
        instructions: tier.instructions.clone(),
        tool: tier.tool.code().to_owned(),
        tool_azimuth_deg: tier.tool_azimuth_deg,
        displacement: tier.displacement,
        diameter_ratio: tier.diameter_ratio,
        tool_angle_deg: tier.tool_angle_deg,
        motion: tier.motion.word().to_owned(),
        // The id is the design's, not the tier's: `concave_tier_tables` attaches it.
        concave_tier_id: None,
        unknown: toml::Table::new(),
    }
}

/// The inverse of [`concave_tier_table_from_tier`]. The error is the reason a
/// human can act on: a tool code or motion this build does not know is refused
/// rather than replaced by a default, since a guessed tool cuts a different stone.
/// Range checks (angles, indices, diameter) are the caller's
/// [`Design::validate_concave_tiers`], which needs the design's gear.
///
/// # Errors
///
/// [`ConcaveTierLoadError::UnknownWord`] for a tool code or a motion word this build does not
/// know.
pub(super) fn concave_tier_from_table(
    table: ConcaveTierTable,
) -> Result<ConcaveTier, ConcaveTierLoadError> {
    let tool = table
        .tool
        .parse::<ConcaveTool>()
        .map_err(|e| ConcaveTierLoadError::UnknownWord(e.to_string()))?;
    let motion = ToolMotion::from_word(&table.motion).ok_or_else(|| {
        ConcaveTierLoadError::UnknownWord(format!(
            "unknown tool motion {:?} (expected reciprocating or plunge)",
            table.motion
        ))
    })?;
    Ok(ConcaveTier {
        name: table.name,
        angle_deg: table.angle_deg,
        indices: table.indices,
        instructions: table.instructions,
        tool,
        tool_azimuth_deg: table.tool_azimuth_deg,
        displacement: table.displacement,
        diameter_ratio: table.diameter_ratio,
        tool_angle_deg: table.tool_angle_deg,
        motion,
    })
}

/// Every concave tier of `design` as file records, in stored order, each carrying its
/// stable id (the cutting-mode marks of a concave step hang on it, so it must survive a
/// reopen). A tier the design has no id for yet is written without one and gets a fresh
/// id on load.
#[must_use]
pub(super) fn concave_tier_tables(design: &Design) -> Vec<ConcaveTierTable> {
    design
        .concave_tiers
        .iter()
        .enumerate()
        .map(|(index, tier)| ConcaveTierTable {
            concave_tier_id: design
                .concave_tier_ids
                .get(index)
                .copied()
                .map(TierId::value),
            ..concave_tier_table_from_tier(tier)
        })
        .collect()
}
