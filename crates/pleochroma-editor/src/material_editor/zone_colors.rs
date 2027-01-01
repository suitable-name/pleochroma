//! What a new body color does to the stored color zones and Color Pattern of a material: the
//! one rule of both material editors. The base zone takes the new color; shaped zones keep
//! theirs.

use pleochroma::{
    cast::f64_to_f32,
    optics::{
        absorption::{AbsorptionTensor, legacy_rgb_bands},
        materials::AbsorptionUnit,
        zoning::{ZoneAbsorption, ZonedAbsorption},
    },
};
use pleochroma_cut_core::{
    material::pattern::{
        ColorPattern, ColorRef, ColorSlot, ZoneColor, bands_from_rows, decode_pattern,
        encode_pattern, known_keys, per_mm_factor, rows_from_bands,
    },
    rough_plan::zoned_plan::{base_zone_bands, decode_zoned, encode_zoned},
};

/// The per-millimeter band rows of the body color swatch whose triple is `rgb`, the color a
/// material without zones renders for it. Empty for the clear swatch.
#[must_use]
pub fn swatch_rows(rgb: [f32; 3]) -> Vec<[f32; 3]> {
    let factor = per_mm_factor(AbsorptionUnit::ModelUnit);
    rows_from_bands(&legacy_rgb_bands(rgb))
        .into_iter()
        .filter(|row| row[2] > 0.0)
        .map(|[centre, width, peak]| [centre, width, f64_to_f32(f64::from(peak) * factor)])
        .collect()
}

/// `zoning` with its base zone replaced by the color `bands` (`[centre_nm, width_nm, per_mm]`
/// rows).
///
/// `None` when the bands are what the base zone already holds (nothing was edited: a
/// pleochroic or non-Gaussian base zone must not be flattened by a plain re-save), when the
/// base zone is pleochroic, or when the result does not validate.
#[must_use]
pub fn with_base_bands(zoning: &ZonedAbsorption, bands: &[[f32; 3]]) -> Option<ZonedAbsorption> {
    // A Two-Color base is edited in the pattern editor; a plain color must not flatten it.
    if base_zone_bands(&zoning.base) == bands || zoning.base.tensor.pleochroic() {
        return None;
    }
    // Energy rows (width above 500) stay energy bands, like `GemMaterial::with_body_color_bands`;
    // a row the zone model cannot use makes the whole edit unusable.
    let rebuilt = bands_from_rows(bands);
    if rebuilt.len() != bands.len() {
        return None;
    }
    let mut updated = zoning.clone();
    updated.base = ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(rebuilt));
    updated.validate().ok()?;
    Some(updated)
}

/// Puts `bands` into the one-color base of `pattern`. Returns whether it changed; a two- or
/// three-color base is left alone.
pub fn set_pattern_base_bands(pattern: &mut ColorPattern, bands: &[[f32; 3]]) -> bool {
    let base = ColorRef {
        zone: 0,
        slot: ColorSlot::Single,
    };
    let Some(lch) = pattern
        .color(base)
        .filter(|color| color.bands != bands)
        .map(|color| color.lch)
    else {
        return false;
    };
    pattern.set_color(base, ZoneColor::solved(lch, bands.to_vec()))
}

/// [`with_base_bands`] and [`set_pattern_base_bands`] on the stored texts of a material. A
/// text that does not change stays byte for byte.
///
/// # Errors
///
/// The sentence for the user when a text that would change cannot be read, holds data this
/// version does not know, or cannot be written.
pub fn recolor_stored(
    zoning: &mut Option<String>,
    pattern: &mut Option<String>,
    bands: &[[f32; 3]],
) -> Result<(), String> {
    let new_zoning = match zoning.as_deref() {
        Some(text) => recolored_zoning(text, bands)?,
        None => None,
    };
    let new_pattern = match pattern.as_deref() {
        Some(text) => recolored_pattern(text, bands)?,
        None => None,
    };
    if new_zoning.is_some() {
        *zoning = new_zoning;
    }
    if new_pattern.is_some() {
        *pattern = new_pattern;
    }
    Ok(())
}

/// The new text of stored zones, `None` when `bands` change nothing.
fn recolored_zoning(text: &str, bands: &[[f32; 3]]) -> Result<Option<String>, String> {
    let unreadable = |error: &dyn std::fmt::Display| {
        format!("The stored color zones cannot be edited by this version. ({error})")
    };
    let zoning = decode_zoned(text).map_err(|error| unreadable(&error))?;
    let Some(updated) = with_base_bands(&zoning, bands) else {
        return Ok(None);
    };
    let original = encode_zoned(&zoning).map_err(|error| unreadable(&error))?;
    if !known_keys(text, &original) {
        return Err("The stored color zones contain data this version cannot edit.".to_owned());
    }
    encode_zoned(&updated)
        .map(Some)
        .map_err(|error| unreadable(&error))
}

/// The new text of a stored pattern, `None` when `bands` change nothing.
fn recolored_pattern(text: &str, bands: &[[f32; 3]]) -> Result<Option<String>, String> {
    let unreadable = |error: &dyn std::fmt::Display| {
        format!("The stored color pattern cannot be edited by this version. ({error})")
    };
    let mut pattern = decode_pattern(text).map_err(|error| unreadable(&error))?;
    let original = encode_pattern(&pattern).map_err(|error| unreadable(&error))?;
    if !set_pattern_base_bands(&mut pattern, bands) {
        return Ok(None);
    }
    if !known_keys(text, &original) {
        return Err("The stored color pattern contains data this version cannot edit.".to_owned());
    }
    encode_pattern(&pattern)
        .map(Some)
        .map_err(|error| unreadable(&error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::absorption::AbsorptionBand;
    use pleochroma_cut_core::material::pattern::{PatternAxis, PatternColor, TemplateId, template};

    fn one_zone() -> ZonedAbsorption {
        ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![
            AbsorptionBand::new(500.0, 40.0, 0.2),
        ])))
    }

    /// A swatch is three per-millimeter bands, the clear one none;
    /// new bands reach the stored base zone, and the same bands leave the text as it is. Fails
    /// when a swatch leaves the zones alone or an unchanged color rewrites them.
    #[test]
    fn a_swatch_reaches_the_base_zone() {
        assert_eq!(swatch_rows([0.0; 3]), [] as [[f32; 3]; 0]);
        let rows = swatch_rows([0.3, 0.2, 0.1]);
        let centres: Vec<f32> = rows.iter().map(|row| row[0]).collect();
        assert_eq!(centres, [620.0, 540.0, 450.0]);

        let stored = encode_zoned(&one_zone()).expect("encodes");
        let mut zoning = Some(stored.clone());
        recolor_stored(&mut zoning, &mut None, &[[500.0, 40.0, 0.2]]).expect("unchanged");
        assert_eq!(zoning.as_deref(), Some(stored.as_str()));
        recolor_stored(&mut zoning, &mut None, &rows).expect("recolors");
        let held = decode_zoned(&zoning.expect("zones")).expect("decodes");
        assert_eq!(base_zone_bands(&held.base), rows);
    }

    /// A one-color base takes new band rows and the shaped zones keep theirs; the same rows, a
    /// two-color base, a pleochroic zone base and a band the zone model refuses change nothing.
    #[test]
    fn the_base_color_of_a_pattern_is_replaced_only_when_it_is_one_color() {
        let base = ColorRef {
            zone: 0,
            slot: ColorSlot::Single,
        };
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]));
        }
        let zones = pattern.zones.clone();
        let rows = [[520.0, 35.0, 0.4]];
        assert!(set_pattern_base_bands(&mut pattern, &rows));
        let held = pattern.color(base).expect("a one-color base");
        assert_eq!(held.bands, rows);
        assert_eq!(pattern.zones, zones);
        assert!(!set_pattern_base_bands(&mut pattern, &rows));

        pattern.base.color = PatternColor::Dichroic {
            along: ZoneColor::solved([50.0, 40.0, 30.0], vec![[600.0, 40.0, 0.5]]),
            across: ZoneColor::solved([60.0, 30.0, 120.0], vec![[500.0, 40.0, 0.3]]),
        };
        let before = pattern.clone();
        assert!(!set_pattern_base_bands(&mut pattern, &[[610.0, 35.0, 0.4]]));
        assert_eq!(pattern, before);

        let band = |centre| vec![AbsorptionBand::new(centre, 40.0, 0.2)];
        let pleochroic = ZonedAbsorption::new(ZoneAbsorption::per_mm(AbsorptionTensor::uniaxial(
            band(500.0),
            band(560.0),
        )));
        assert!(with_base_bands(&pleochroic, &rows).is_none());
        assert!(with_base_bands(&one_zone(), &[[500.0, 0.0, 0.2]]).is_none());
    }
}
