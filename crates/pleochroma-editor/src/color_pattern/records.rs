//! The record math of storing a material's Color Pattern and installing stored color zones on a
//! material.
//!
//! The desktop's vault write and the browser's stored record carry the same records: the
//! material record whose band column holds the base zone's band rows (so a build that knows no
//! zones shows the base color), the pattern as JSON text, and the zones as stored. Both front
//! ends call [`pattern_save_records`] to build them and [`install_zoning`] to put stored zones
//! back on a material. Nothing here touches a vault, a store or a clock.

use super::colors::lch_of_rows;
use crate::{
    embedded_material::PATTERN_DEFAULT_WIDTH_MM, lch_color::face_up_path_mm,
    material_editor::LibraryMaterialRecord,
};
use pleochroma::optics::{
    materials::{AbsorptionUnit, GemMaterial},
    zoning::ZonedAbsorption,
};
use pleochroma_cut_core::{
    material::{
        LibraryMaterial, RayBandRows, absorption_bands_to_json, absorption_ray_bands_to_json,
        pattern::{
            ColorPattern, PatternAxis, PatternColor, PatternError, TemplateId, ZoneColor,
            bands_from_rows, encode_pattern, follow_noted_pattern, rows_from_bands, template,
        },
    },
    rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, decode_zoned, encode_zoned, resolve_relative},
};

/// The records a material pattern save writes.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternSaveRecords {
    /// The material record to store: rebuilt from the material's current record with the base
    /// zone's band rows in the band column, no color recipe and no legacy color triple.
    pub record: LibraryMaterialRecord,
    /// The pattern as stored JSON text ([`encode_pattern`]).
    pub pattern_json: String,
    /// The pattern format version the text was written in.
    pub pattern_version: u32,
    /// The zones as stored: `(zoned JSON text, relative to the stone, zoning format version)`,
    /// or `None` for a pattern that stores no zoning row.
    pub zoning: Option<(String, bool, u32)>,
}

/// The band rows of the pattern's base zone, as the material record stores them: the Single
/// color, or the Along (Alpha) color of a Two- or Three-Color base, or the `o_ray` set of a
/// variant base. Rows the material model cannot use are dropped (a stored column holding one
/// would be ignored as a whole).
fn base_rows(pattern: &ColorPattern) -> Vec<[f32; 3]> {
    let color = match &pattern.base.color {
        PatternColor::Single(color) => color,
        PatternColor::Dichroic { along, .. } => along,
        PatternColor::Trichroic { alpha, .. } => alpha,
        PatternColor::Variant { absorption, .. } => {
            let bands: Vec<_> = absorption
                .o_ray
                .iter()
                .map(pleochroma::optics::materials::variants::VariantBandRow::to_band)
                .collect();
            return rows_from_bands(&bands);
        }
    };
    rows_from_bands(&bands_from_rows(&color.bands))
}

/// The band column of `material` once its color pattern and zones are removed: the base zone's
/// own color, with its rows per ray where the base has more than one color.
///
/// `None` keeps the stored column: no zones are stored (the column holds the color already),
/// they cannot be read, band rows cannot carry the base, or its rays do not suit the
/// material's optical character. A caller that takes the column clears the color recipe and
/// the legacy color triple, which would take precedence over it.
#[must_use]
pub fn column_without_zones(
    material: &LibraryMaterial<'_>,
    zoned_json: Option<&str>,
) -> Option<String> {
    let tensor = decode_zoned(zoned_json?).ok()?.base.tensor;
    if tensor.pleochroic() {
        let rays = RayBandRows::from_tensor(&tensor)?;
        return rays
            .fits(material.gem_material().optical_character)
            .then(|| absorption_ray_bands_to_json(&rays))
            .flatten();
    }
    let rows = rows_from_bands(&tensor.o_ray);
    (rows.len() == tensor.o_ray.len())
        .then(|| absorption_bands_to_json(&rows))
        .flatten()
}

/// What storing a pattern writes beside the material record's other fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatternRows {
    /// The pattern as stored JSON text ([`encode_pattern`]).
    pub pattern_json: String,
    /// The pattern format version the text was written in.
    pub pattern_version: u32,
    /// The zones as stored: `(zoned JSON text, relative to the stone, zoning format version)`,
    /// or `None` for a pattern that stores no zoning row.
    pub zoning: Option<(String, bool, u32)>,
    /// The base zone's band rows as the material record's band column stores them.
    pub bands_json: Option<String>,
}

/// Validates `pattern` and converts it to the rows of the saved material `name`.
///
/// `stone_width_mm` is the width a relative pattern must resolve at (not positive or not a
/// finite number: not checked).
///
/// # Errors
///
/// The sentence for a color that is not solved yet, a pattern that cannot become zones, a
/// relative pattern that does not resolve at `stone_width_mm`, or a pattern or zone text that
/// cannot be written.
pub fn pattern_rows(
    name: &str,
    pattern: &ColorPattern,
    stone_width_mm: f64,
) -> Result<PatternRows, String> {
    if let Some(at) = pattern.unsolved_colors().first() {
        return Err(PatternError::NeedsColor {
            zone: pattern
                .zone(at.zone)
                .map_or_default(|zone| zone.name.clone()),
        }
        .to_string());
    }
    let zoned = pattern
        .to_stored_zoned()
        .map_err(|error| error.to_string())?;
    let zoning = match &zoned {
        Some(zoned) => {
            if pattern.relative_to_stone
                && stone_width_mm.is_finite()
                && stone_width_mm > 0.0
                && resolve_relative(zoned, stone_width_mm).is_none()
            {
                return Err(format!(
                    "The pattern zones of '{name}' cannot be scaled to a girdle width of {stone_width_mm} mm"
                ));
            }
            let text = encode_zoned(zoned).map_err(|error| {
                format!("The color zones of '{name}' could not be saved: {error}")
            })?;
            Some((text, pattern.relative_to_stone, ZONING_FORMAT_VERSION))
        }
        None => None,
    };
    let pattern_json = encode_pattern(pattern)
        .map_err(|error| format!("The color pattern of '{name}' could not be saved: {error}"))?;
    Ok(PatternRows {
        pattern_json,
        pattern_version: pattern.format_version(),
        zoning,
        bands_json: absorption_bands_to_json(&base_rows(pattern)),
    })
}

/// The records of storing `pattern` as the pattern of the saved material `stored`.
///
/// The material record is rebuilt from `stored` (the material's current record) with the base
/// zone's band rows; a color recipe or legacy triple would take precedence over those bands, so
/// both are cleared. The rows are [`pattern_rows`]'s.
///
/// # Errors
///
/// As [`pattern_rows`].
pub fn pattern_save_records(
    stored: &LibraryMaterialRecord,
    pattern: &ColorPattern,
    stone_width_mm: f64,
) -> Result<PatternSaveRecords, String> {
    let rows = pattern_rows(&stored.name, pattern, stone_width_mm)?;
    let record = LibraryMaterialRecord {
        name: stored.name.clone(),
        absorption_rgb: [0.0; 3],
        color_recipe_json: None,
        absorption_bands_json: rows.bands_json,
        ..stored.clone()
    };
    Ok(PatternSaveRecords {
        record,
        pattern_json: rows.pattern_json,
        pattern_version: rows.pattern_version,
        zoning: rows.zoning,
    })
}

/// The pattern "Add Pattern" starts from: Uniform, its base the material's own band color,
/// shown at the face-up path of a stone `stone_width_mm` wide.
#[must_use]
pub fn uniform_pattern_from_bands(bands: Vec<[f32; 3]>, stone_width_mm: f64) -> ColorPattern {
    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    let lch = lch_of_rows(&bands, face_up_path_mm(Some(stone_width_mm)));
    pattern.base.color = PatternColor::Single(ZoneColor::solved(lch, bands));
    pattern
}

/// The stored zones turned back into an editable pattern, for a material that has zones (the
/// Rough Color wizard's) and no stored pattern.
#[must_use]
pub fn pattern_from_zones(
    zoning: &ZonedAbsorption,
    relative_to_stone: bool,
    stone_width_mm: f64,
) -> ColorPattern {
    let path_mm = face_up_path_mm(Some(stone_width_mm));
    ColorPattern::from_zoned(zoning, relative_to_stone, |rows| lch_of_rows(rows, path_mm))
}

/// The pattern a design file carries for a material stored with color zones and no pattern.
///
/// A file holds a material's zones as a pattern only. Its slider values are worked out at the
/// default stone width, so the same zones always give the same file data.
///
/// # Errors
///
/// The zones of `name` do not parse; a sentence for the user.
pub fn stored_zones_pattern(
    name: &str,
    zoned_json: &str,
    relative_to_stone: bool,
) -> Result<ColorPattern, String> {
    let zoning = decode_zoned(zoned_json)
        .map_err(|error| format!("The zones of '{name}' cannot be used: {error}"))?;
    Ok(pattern_from_zones(
        &zoning,
        relative_to_stone,
        PATTERN_DEFAULT_WIDTH_MM,
    ))
}

/// Installs the stored color zones `zoned_json` on `material` in place.
///
/// This is what `GemMaterial::with_zoning` does: the material becomes [`AbsorptionUnit::PerMm`],
/// its plain absorption the base zone's, and the zones go back into its `zoning`. A row
/// `relative` to the stone is scaled to `stone_width_mm` first (`0.0` or less, or not a number,
/// means the default stone width). A pattern that follows the Crystal Axis turns its zones to
/// the material's own axis ([`follow_noted_pattern`]).
///
/// # Errors
///
/// The zones do not parse or validate, or a relative row cannot be scaled to the width. The
/// message is a sentence for the user; `material` is left unchanged.
pub fn install_zoning(
    material: &mut GemMaterial,
    zoned_json: &str,
    relative: bool,
    stone_width_mm: f64,
) -> Result<(), String> {
    let stored = decode_zoned(zoned_json)
        .map_err(|error| format!("The zones of '{}' cannot be used: {error}", material.name))?;
    install_decoded_zoning(material, &stored, relative, stone_width_mm)
}

/// [`install_zoning`] for zones that are decoded already.
///
/// # Errors
///
/// A `relative` row cannot be scaled to the width. The message is a sentence for the user;
/// `material` is left unchanged.
pub fn install_decoded_zoning(
    material: &mut GemMaterial,
    stored: &ZonedAbsorption,
    relative: bool,
    stone_width_mm: f64,
) -> Result<(), String> {
    let width = crate::lch_color::stone_width_mm(Some(stone_width_mm));
    let zoning = if relative {
        let Some(scaled) = resolve_relative(stored, width) else {
            return Err(format!(
                "The zones of '{}' cannot be scaled to a stone {width} mm wide",
                material.name
            ));
        };
        scaled
    } else {
        stored.clone()
    };
    // The three assignments of `GemMaterial::with_zoning`, made in place.
    material.absorption = zoning.base.tensor.clone();
    material.absorption_unit = AbsorptionUnit::PerMm;
    material.zoning = Some(zoning);
    follow_noted_pattern(material);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A template with every color solved, one distinct band row each.
    fn solved(id: TemplateId) -> ColorPattern {
        let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
        for (n, at) in pattern.unsolved_colors().into_iter().enumerate() {
            let centre = 40.0_f32.mul_add(f32::from(u8::try_from(n).unwrap_or(u8::MAX)), 450.0);
            assert!(pattern.set_color_bands(at, vec![[centre, 30.0, 0.5]]));
        }
        pattern
    }

    fn stored(name: &str) -> LibraryMaterialRecord {
        LibraryMaterialRecord {
            name: name.to_owned(),
            refractive_index: 1.76,
            dispersion: 0.014,
            birefringence: 0.009,
            absorption_rgb: [0.1, 0.2, 0.3],
            color_recipe_json: Some("{}".to_owned()),
            crystal_system: Some("Trigonal".to_owned()),
            ..LibraryMaterialRecord::default()
        }
    }

    #[test]
    fn a_pattern_save_writes_the_base_rows_into_the_material_record() {
        let pattern = solved(TemplateId::Watermelon);
        let before = stored("Melon");
        let saved = pattern_save_records(&before, &pattern, 7.0).expect("the pattern saves");
        assert_eq!(saved.record.name, "Melon");
        // The material's band column holds the base zone's band rows.
        let expected = base_rows(&pattern);
        assert_eq!(expected.len(), 1, "the base zone carries one band row");
        let json = saved
            .record
            .absorption_bands_json
            .as_deref()
            .expect("bands");
        let rows: Vec<[f32; 3]> = serde_json::from_str(json).expect("band rows");
        assert_eq!(rows, expected);
        assert_eq!(
            rows,
            [[450.0, 30.0, 0.5]],
            "the base zone's first color is its single band row"
        );
        // A color recipe or legacy triple would win over the bands: both are cleared.
        assert_eq!(saved.record.color_recipe_json, None);
        assert_eq!(saved.record.absorption_rgb, [0.0; 3]);
        // Every other field of the material's record stays as it was.
        assert_eq!(saved.record.refractive_index, before.refractive_index);
        assert_eq!(saved.record.dispersion, before.dispersion);
        assert_eq!(saved.record.birefringence, before.birefringence);
        assert_eq!(saved.record.crystal_system, before.crystal_system);
        // The pattern text reads back as the same pattern, in its own format version.
        assert_eq!(saved.pattern_version, pattern.format_version());
        assert_eq!(
            pleochroma_cut_core::material::pattern::decode_pattern(&saved.pattern_json)
                .expect("decodes"),
            pattern
        );
        // The zoning row holds the zones the pattern stands for.
        let (zoned_json, relative, version) = saved.zoning.expect("zoned");
        assert_eq!(relative, pattern.relative_to_stone);
        assert_eq!(version, ZONING_FORMAT_VERSION);
        assert_eq!(
            decode_zoned(&zoned_json).expect("zones"),
            pattern.to_stored_zoned().expect("zones").expect("zones")
        );
    }

    /// The rows of a pattern are the ones written down here, not
    /// ones derived from the pattern by the code under test, and a stone-relative pattern
    /// reads back the same at another width. Fails when the zones are stored at the save
    /// width instead of unit-wide, when the band column takes another zone's rows, or when
    /// the record keeps its color recipe.
    #[test]
    fn the_stored_rows_are_the_written_ones_and_reopen_at_another_width() {
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        assert_eq!(pattern.zones.len(), 1, "a core inside a rim");
        for (at, row) in pattern
            .unsolved_colors()
            .into_iter()
            .zip([[610.0_f32, 45.0, 0.25], [520.0, 35.0, 0.75]])
        {
            assert!(pattern.set_color_bands(at, vec![row]));
        }
        let saved = pattern_save_records(&stored("Melon"), &pattern, 9.0).expect("saves");
        let rows: Vec<[f32; 3]> = serde_json::from_str(
            saved
                .record
                .absorption_bands_json
                .as_deref()
                .expect("bands"),
        )
        .expect("rows");
        assert_eq!(rows, [[610.0, 45.0, 0.25]], "the base zone's rows");
        assert_eq!(saved.record.color_recipe_json, None);
        let (zoned_json, relative, _) = saved.zoning.expect("zoned");
        assert!(relative);
        // Unit-wide in the store: the width of the save is nowhere in the geometry.
        let at_two = pattern_save_records(&stored("Melon"), &pattern, 2.0).expect("saves");
        assert_eq!(at_two.zoning.expect("zoned").0, zoned_json);
        let zones = decode_zoned(&zoned_json).expect("zones");
        let reopened = pattern_from_zones(&zones, true, 4.0);
        assert!(reopened.relative_to_stone);
        assert_eq!(reopened.zones.len(), 1);
        assert_eq!(reopened.zones[0].shape, pattern.zones[0].shape);
    }

    /// Fails when removing the pattern of a dichroic base leaves one ray's rows for every
    /// direction.
    #[test]
    fn removing_the_pattern_keeps_every_ray_of_the_base_zone() {
        let color = |centre: f32| ZoneColor::solved([50.0, 40.0, 100.0], vec![[centre, 30.0, 0.5]]);
        let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        pattern.base.color = PatternColor::Dichroic {
            along: color(540.0),
            across: color(450.0),
        };
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[610.0, 30.0, 0.5]]));
        }
        let mut before = stored("Melon");
        before.optical_character = Some("UniaxialPositive".to_owned());
        let saved = pattern_save_records(&before, &pattern, 7.0).expect("saves");
        let (zoned_json, ..) = saved.zoning.expect("zoned");
        let base = decode_zoned(&zoned_json).expect("zones").base.tensor;
        assert_ne!(base.o_ray, base.e_ray);

        let mut record = saved.record;
        let column = column_without_zones(&record.as_library(), Some(&zoned_json));
        record.absorption_bands_json = column;
        assert_eq!(record.as_library().gem_material().absorption, base);
        assert_eq!(column_without_zones(&record.as_library(), None), None);
    }

    #[test]
    fn an_unsolved_pattern_has_no_rows_and_a_solved_one_does() {
        let unsolved = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        let error = pattern_rows("Melon", &unsolved, 7.0).unwrap_err();
        assert!(error.contains("Pick a color"), "{error}");
        assert!(pattern_rows("Melon", &solved(TemplateId::Watermelon), 7.0).is_ok());
    }

    #[test]
    fn installed_zones_match_the_desktop_install() {
        let pattern = solved(TemplateId::Watermelon);
        let zoned = pattern.to_zoned().expect("zones").expect("zoned");
        let zoned_json = encode_zoned(&zoned).expect("encodes");
        let mut material = GemMaterial::diamond();
        install_zoning(&mut material, &zoned_json, false, 7.0).expect("installs");
        assert_eq!(material.zoning, Some(zoned.clone()));
        assert_eq!(material.absorption_unit, AbsorptionUnit::PerMm);
        assert_eq!(material.absorption, zoned.base.tensor);
    }

    #[test]
    fn a_relative_install_scales_to_the_width_and_zero_means_the_default() {
        let pattern = solved(TemplateId::Watermelon);
        let relative = pattern.to_zoned().expect("zones").expect("zoned");
        assert!(pattern.relative_to_stone);
        let zoned_json = encode_zoned(&relative).expect("encodes");
        let mut at_default = GemMaterial::diamond();
        install_zoning(&mut at_default, &zoned_json, true, 0.0).expect("installs at the default");
        let mut at_seven = GemMaterial::diamond();
        install_zoning(&mut at_seven, &zoned_json, true, 7.0).expect("installs at 7 mm");
        assert_eq!(at_default.zoning, at_seven.zoning);
        let expected = resolve_relative(&relative, 7.0).expect("scales");
        assert_eq!(at_seven.zoning, Some(expected));
        let mut at_ten = GemMaterial::diamond();
        install_zoning(&mut at_ten, &zoned_json, true, 10.0).expect("installs at 10 mm");
        assert_eq!(at_ten.zoning, resolve_relative(&relative, 10.0));
    }

    #[test]
    fn decoded_zones_install_as_the_stored_text_does() {
        let zones = solved(TemplateId::Watermelon)
            .to_zoned()
            .expect("zones")
            .expect("zoned");
        let mut melon = GemMaterial::diamond();
        melon.name = "Melon".to_owned();
        let text = encode_zoned(&zones).expect("encodes");
        for (relative, width) in [(false, 13.0), (true, 13.0), (true, 0.0), (true, f64::NAN)] {
            let mut from_text = melon.clone();
            let mut from_zones = melon.clone();
            install_zoning(&mut from_text, &text, relative, width).expect("installs");
            install_decoded_zoning(&mut from_zones, &zones, relative, width).expect("installs");
            assert_eq!(from_text, from_zones, "{relative} {width}");
            if relative && (width.is_nan() || width <= 0.0) {
                assert_eq!(from_zones.zoning, resolve_relative(&zones, 7.0));
            }
        }

        let mut soft = zones;
        soft.boundary_softness_mm = 100.0;
        let soft_text = encode_zoned(&soft).expect("valid as stored");
        let refusal = Err("The zones of 'Melon' cannot be scaled to a stone 13 mm wide".to_owned());
        let mut material = melon.clone();
        assert_eq!(install_zoning(&mut material, &soft_text, true, 13.0), refusal);
        assert_eq!(material, melon);
        assert_eq!(install_decoded_zoning(&mut material, &soft, true, 13.0), refusal);
        assert_eq!(material, melon);

        let error = install_zoning(&mut material, "not zones", false, 13.0).unwrap_err();
        assert!(
            error.starts_with("The zones of 'Melon' cannot be used: "),
            "{error}"
        );
    }

    #[test]
    fn unusable_zones_are_refused_and_leave_the_material_unchanged() {
        let mut material = GemMaterial::diamond();
        let before = material.clone();
        let error = install_zoning(&mut material, "not json", false, 7.0).unwrap_err();
        assert!(
            error.starts_with("The zones of 'Diamond' cannot be used: "),
            "{error}"
        );
        assert_eq!(material, before);
    }
}
