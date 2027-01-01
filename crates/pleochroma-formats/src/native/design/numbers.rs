//! The number checks of a design document: what [`super::validate`] holds every value to
//! that no field type can express.
//!
//! TOML has `nan` and `inf` literals, so a file can carry values that would silently
//! poison a solve, and a finite value beyond 1e6 in magnitude overflows in the first product
//! downstream. The rules are the `.asc` reader's: a finite angle, index position, gear
//! index offset and mast of at most 1e6 in magnitude, a refractive index above 1, a
//! symmetry order between 1 and [`AscParseError::MAX_GEAR_TEETH`]. The same bound caps the
//! side count of a cylinder preform, which follows the index gear's tooth count. A cylinder
//! below 3 sides and a girdle width at or below zero are stored as written. The numbers of
//! `[source]`, `[render_effects]` and `[crystal_axis_plan]` are held to being finite; their
//! ranges stay with `pleochroma-cut-core`.

use super::{codec::DesignFileError, schema::DesignFile};
use crate::{
    asc::AscParseError,
    limits::in_range,
    native::{
        ConcaveTierTable, NativeMeetConstraint, NativePreformShape, NativeTierTarget, TierTable,
    },
};

const fn invalid(field: &'static str, reason: String) -> DesignFileError {
    DesignFileError::InvalidField { field, reason }
}

/// Why `value` is refused: it is not finite, or it is beyond the magnitude bound.
const fn refusal(value: f64) -> &'static str {
    if value.is_finite() {
        "is beyond 1e6 in magnitude"
    } else {
        "is not a finite number"
    }
}

/// `Ok` when `value` is a finite number within the magnitude bound.
fn finite(field: &'static str, value: f64) -> Result<(), DesignFileError> {
    if in_range(value) {
        Ok(())
    } else {
        Err(invalid(field, format!("{value} {}", refusal(value))))
    }
}

/// `Ok` when `value`, found in the `row`-th entry (zero-based) of a table array, is a
/// finite number within the magnitude bound.
fn finite_in(field: &'static str, row: usize, value: f64) -> Result<(), DesignFileError> {
    if in_range(value) {
        Ok(())
    } else {
        Err(invalid(
            field,
            format!("entry {} holds {value}, which {}", row + 1, refusal(value)),
        ))
    }
}

fn finite_all_in(field: &'static str, row: usize, values: &[f64]) -> Result<(), DesignFileError> {
    values
        .iter()
        .try_for_each(|&value| finite_in(field, row, value))
}

fn optional_finite_in(
    field: &'static str,
    row: usize,
    value: Option<f64>,
) -> Result<(), DesignFileError> {
    value.map_or(Ok(()), |value| finite_in(field, row, value))
}

fn constraint_finite(
    field: &'static str,
    row: usize,
    constraint: &NativeMeetConstraint,
) -> Result<(), DesignFileError> {
    match constraint {
        NativeMeetConstraint::ScaleReference { mast } => finite_in(field, row, *mast),
        NativeMeetConstraint::MeetExisting | NativeMeetConstraint::MeetNamed { .. } => Ok(()),
    }
}

/// Checks every number of `file` that feeds the solver: the schedule, the preform, the
/// girdle width, the material overrides, `[source]`, `[render_effects]`,
/// `[crystal_axis_plan]` and each tier. The numbers of the three tables are checked for being
/// finite; their ranges stay with `pleochroma-cut-core`.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] naming the first value that is not finite or is out
/// of range.
pub(super) fn check_numbers(file: &DesignFile) -> Result<(), DesignFileError> {
    check_schedule(file)?;
    check_preform(file)?;
    if let Some(mm) = file.girdle_diameter_mm {
        finite("girdle_diameter_mm", mm)?;
    }
    if let Some(ri) = file.material.refractive_index_override {
        finite("material.refractive_index_override", ri)?;
    }
    if let Some(sg) = file.material.specific_gravity_override {
        finite("material.specific_gravity_override", sg)?;
    }
    check_source(file)?;
    check_render_effects(file)?;
    check_crystal_axis_plan(file)?;
    for (row, tier) in file.tiers.iter().enumerate() {
        check_tier(row, tier)?;
    }
    for (row, tier) in file.concave_tiers.iter().enumerate() {
        check_concave_tier(row, tier)?;
    }
    Ok(())
}

/// `Ok` when `value` is absent or a finite number within the magnitude bound.
fn optional_finite(field: &'static str, value: Option<f64>) -> Result<(), DesignFileError> {
    value.map_or(Ok(()), |value| finite(field, value))
}

/// The five printed proportions of `[source]`.
fn check_source(file: &DesignFile) -> Result<(), DesignFileError> {
    let Some(source) = &file.source else {
        return Ok(());
    };
    optional_finite("source.vol_w3", source.vol_w3)?;
    optional_finite("source.lw", source.lw)?;
    optional_finite("source.cw", source.cw)?;
    optional_finite("source.pw", source.pw)?;
    optional_finite("source.hw", source.hw)
}

/// Every number of `[render_effects]` and its two nested tables. Ranges stay with
/// `pleochroma-cut-core`.
fn check_render_effects(file: &DesignFile) -> Result<(), DesignFileError> {
    let Some(effects) = &file.render_effects else {
        return Ok(());
    };
    finite(
        "render_effects.inclusion_sigma_s",
        effects.inclusion_sigma_s,
    )?;
    finite("render_effects.c_axis_tilt_deg", effects.c_axis_tilt_deg)?;
    finite(
        "render_effects.c_axis_azimuth_deg",
        effects.c_axis_azimuth_deg,
    )?;
    optional_finite(
        "render_effects.c_axis_second_azimuth_deg",
        effects.c_axis_second_azimuth_deg,
    )?;
    finite(
        "render_effects.edge_rounding_radius",
        effects.edge_rounding_radius,
    )?;
    finite(
        "render_effects.edge_abrasion_width",
        effects.edge_abrasion_width,
    )?;
    finite(
        "render_effects.edge_abrasion_alpha",
        effects.edge_abrasion_alpha,
    )?;
    finite(
        "render_effects.edge_abrasion_halo_rq_nm",
        effects.edge_abrasion_halo_rq_nm,
    )?;
    if let Some(inclusions) = &effects.inclusions {
        finite("render_effects.inclusions.density", inclusions.density)?;
        optional_finite("render_effects.inclusions.turn_deg", inclusions.turn_deg)?;
    }
    if let Some(structure) = &effects.structure {
        optional_finite("render_effects.structure.size", structure.size)?;
        finite(
            "render_effects.structure.color_low_nm",
            structure.color_low_nm,
        )?;
        finite(
            "render_effects.structure.color_high_nm",
            structure.color_high_nm,
        )?;
        finite("render_effects.structure.purity", structure.purity)?;
        finite("render_effects.structure.coverage", structure.coverage)?;
    }
    Ok(())
}

/// The numbers of `[crystal_axis_plan]`.
fn check_crystal_axis_plan(file: &DesignFile) -> Result<(), DesignFileError> {
    let Some(plan) = &file.crystal_axis_plan else {
        return Ok(());
    };
    optional_finite("crystal_axis_plan.tilt_deg", plan.tilt_deg)?;
    optional_finite("crystal_axis_plan.azimuth_deg", plan.azimuth_deg)?;
    finite("crystal_axis_plan.tolerance_deg", plan.tolerance_deg)?;
    optional_finite("crystal_axis_plan.weight_per_deg", plan.weight_per_deg)
}

/// Checks the numbers only the writer holds a document to: a refractive-index override that
/// is not finite and above 1, and a concave tier whose tool diameter ratio is not positive.
///
/// The reader accepts both (a stored file must keep opening; `pleochroma-cut-core` refuses
/// the first at open and the second when it loads the concave tier), and a girdle width at
/// or below zero is stored as written.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for the override,
/// [`DesignFileError::ConcaveTierMissingGeometry`] for the diameter.
pub(super) fn check_writable_numbers(file: &DesignFile) -> Result<(), DesignFileError> {
    if let Some(ri) = file.material.refractive_index_override
        && (!in_range(ri) || ri <= 1.0)
    {
        return Err(invalid(
            "material.refractive_index_override",
            format!("{ri} is not a finite number above 1 and within 1e6"),
        ));
    }
    for (index, tier) in file.concave_tiers.iter().enumerate() {
        if tier.diameter_ratio <= 0.0 {
            return Err(DesignFileError::ConcaveTierMissingGeometry { index });
        }
    }
    Ok(())
}

fn check_schedule(file: &DesignFile) -> Result<(), DesignFileError> {
    let schedule = &file.schedule;
    let order = schedule.symmetry_order;
    if order == 0 || order > AscParseError::MAX_GEAR_TEETH {
        return Err(invalid(
            "schedule.symmetry_order",
            format!(
                "{order} is not between 1 and {}",
                AscParseError::MAX_GEAR_TEETH
            ),
        ));
    }
    finite("schedule.gear_reference_angle", schedule.gear_index_offset)?;
    let ri = schedule.refractive_index;
    if !in_range(ri) || ri <= 1.0 {
        return Err(invalid(
            "schedule.refractive_index",
            format!("{ri} is not a finite number above 1 and within 1e6"),
        ));
    }
    Ok(())
}

fn check_preform(file: &DesignFile) -> Result<(), DesignFileError> {
    let preform = &file.preform;
    finite("preform.half_width", preform.half_width)?;
    finite("preform.length_over_width", preform.length_over_width)?;
    finite("preform.depth", preform.depth)?;
    finite("preform.y_offset", preform.y_offset)?;
    match &preform.shape {
        NativePreformShape::Block => {}
        NativePreformShape::Cylinder { sides } => {
            if *sides > AscParseError::MAX_GEAR_TEETH {
                return Err(invalid(
                    "preform.shape",
                    format!(
                        "a cylinder of {sides} sides is more than the {} of the largest index gear",
                        AscParseError::MAX_GEAR_TEETH
                    ),
                ));
            }
        }
        NativePreformShape::Planes { planes, .. } => {
            for (row, plane) in planes.iter().enumerate() {
                finite_all_in("preform.shape", row, plane)?;
            }
        }
    }
    Ok(())
}

fn check_tier(row: usize, tier: &TierTable) -> Result<(), DesignFileError> {
    constraint_finite("tiers.constraint", row, &tier.constraint)?;
    if let Some(meet) = &tier.imported_meet {
        constraint_finite("tiers.imported_meet", row, meet)?;
    }
    finite_all_in("tiers.detached", row, &tier.detached)?;
    optional_finite_in("tiers.angle_deg", row, tier.angle_deg)?;
    if let Some(indices) = &tier.indices {
        finite_all_in("tiers.indices", row, indices)?;
    }
    optional_finite_in("tiers.cheater_offset_deg", row, tier.cheater_offset_deg)?;
    if let Some(
        NativeTierTarget::DepthMm { mm }
        | NativeTierTarget::GirdleThicknessMm { mm }
        | NativeTierTarget::TableWidthMm { mm }
        | NativeTierTarget::GirdleThicknessRatio { ratio: mm }
        | NativeTierTarget::TableWidthRatio { ratio: mm },
    ) = tier.target
    {
        finite_in("tiers.target", row, mm)?;
    }
    finite_all_in("tiers.frosted_facets", row, &tier.frosted_facets)?;
    optional_finite_in("tiers.surface_rq_nm", row, tier.surface_rq_nm)?;
    optional_finite_in("tiers.surface_lap_deg", row, tier.surface_lap_deg)?;
    optional_finite_in("tiers.surface_aniso", row, tier.surface_aniso)?;
    optional_finite_in("tiers.ground_alpha", row, tier.ground_alpha)?;
    for facet in &tier.surface_facets {
        finite_in("tiers.surface_facets", row, facet.at)?;
        optional_finite_in("tiers.surface_facets", row, facet.rq_nm)?;
        optional_finite_in("tiers.surface_facets", row, facet.lap_deg)?;
        optional_finite_in("tiers.surface_facets", row, facet.aniso)?;
        optional_finite_in("tiers.surface_facets", row, facet.ground_alpha)?;
    }
    for facet in &tier.meet_pick {
        finite_in("tiers.meet_pick", row, facet.at)?;
    }
    Ok(())
}

fn check_concave_tier(row: usize, tier: &ConcaveTierTable) -> Result<(), DesignFileError> {
    finite_in("concave_tiers.angle_deg", row, tier.angle_deg)?;
    finite_all_in("concave_tiers.indices", row, &tier.indices)?;
    finite_in("concave_tiers.tool_azimuth_deg", row, tier.tool_azimuth_deg)?;
    finite_all_in("concave_tiers.displacement", row, &tier.displacement)?;
    optional_finite_in("concave_tiers.tool_angle_deg", row, tier.tool_angle_deg)
}
