//! Resolves a stone's pattern without changing the shared material preset.

use super::{
    ColorPattern, PATTERN_BASE_FORMAT_VERSION, PATTERN_FORMAT_VERSION, PatternAxis, PatternColor,
    PatternError, ZoneProblem, convert::zone_absorption, follow_noted_pattern,
};
use crate::material::PER_MM_PATH_SCALE;
use pleochroma::{
    optics::{
        materials::{AbsorptionUnit, GemMaterial, variants::MAX_VARIANT_BANDS},
        zoning::ZonedAbsorption,
    },
    render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM,
};

/// Applies a solved color pattern at the stone's physical width in millimeters.
///
/// An unset or invalid width uses the render's 7 mm default. The base absorption is replaced
/// and the zoning is set from the pattern (none for a uniform pattern). No other optical
/// property is changed, and the material's own preset is never mutated.
///
/// Every format version from 1 up to [`PATTERN_FORMAT_VERSION`] is accepted. A zone color's
/// rank is not checked against `material`: a one-color zone on a pleochroic host renders as
/// saved, and the editor labels it. The zone tensors are applied as stored.
///
/// # Errors
///
/// Returns the pattern's validation error when its colors or geometry cannot render, and
/// [`PatternError::UnsupportedVersion`] for a version above [`PATTERN_FORMAT_VERSION`].
pub fn apply_color_pattern(
    mut material: GemMaterial,
    pattern: &ColorPattern,
    stone_width_mm: f64,
) -> Result<GemMaterial, PatternError> {
    // Every version up to the newest this build reads: a stored version 1 pattern keeps loading.
    if pattern.version < PATTERN_BASE_FORMAT_VERSION || pattern.version > PATTERN_FORMAT_VERSION {
        return Err(PatternError::UnsupportedVersion(pattern.version));
    }
    if let PatternAxis::Fixed { tilt_rad, turn_rad } = pattern.axis
        && !(tilt_rad.is_finite() && turn_rad.is_finite())
    {
        return Err(PatternError::BadZone {
            zone: None,
            problem: ZoneProblem::BadAxis,
        });
    }
    for zone in std::iter::once(&pattern.base).chain(&pattern.zones) {
        let bad_variant = matches!(
            &zone.color,
            PatternColor::Variant { absorption, .. } if !absorption.is_usable()
        );
        if bad_variant
            || zone.color.zone_colors().into_iter().any(|color| {
                !color.lch.iter().all(|value| value.is_finite())
                    || color.bands.len() > MAX_VARIANT_BANDS
                    || color.bands.iter().any(|row| {
                        !row.iter().all(|value| value.is_finite()) || row[1] <= 0.0 || row[2] < 0.0
                    })
            })
        {
            return Err(PatternError::BadZone {
                zone: Some(zone.name.clone()),
                problem: ZoneProblem::BadBands,
            });
        }
    }
    let base = zone_absorption(&pattern.base)?;
    // `to_zoned` deliberately returns None for Uniform, so validate its base separately.
    let mut base_validation = ZonedAbsorption::new(base.clone());
    base_validation.frame = pattern.axis.frame();
    base_validation.boundary_softness_mm = pattern.softness;
    base_validation
        .validate()
        .map_err(|error| PatternError::from_zoning(error, &pattern.base, &pattern.zones))?;
    let width = if stone_width_mm.is_finite() && stone_width_mm > 0.0 {
        stone_width_mm
    } else {
        f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM)
    };
    let zoning = match pattern.to_zoned()? {
        Some(zones) if pattern.relative_to_stone => {
            // The scaling `resolve_relative` applies; the validation error names the cause.
            let scaled = zones.scaled(width);
            scaled
                .validate()
                .map_err(|error| PatternError::from_zoning(error, &pattern.base, &pattern.zones))?;
            Some(scaled)
        }
        other => other,
    };
    material.absorption = base.tensor;
    material.absorption_unit = AbsorptionUnit::PerMm;
    // Render setup replaces this with physical width / actual model width. Keeping
    // the normal unit-width preview scale also makes direct material consumers sane.
    material.absorption_path_scale = PER_MM_PATH_SCALE;
    material.zoning = zoning;
    follow_noted_pattern(&mut material);
    Ok(material)
}
