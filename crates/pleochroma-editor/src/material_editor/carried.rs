//! What the material editor opens on for a material a design file carries.
//!
//! It is a copy under the material's own name, or a free one, with everything the file holds.
//! It is never an edit of a library record, because the library holds none of that data.

use pleochroma::cast::f64_to_f32;
use pleochroma_cut_core::{
    material::{
        LibraryMaterial, RayBandRows, absorption_bands_to_json, absorption_ray_bands_to_json,
        pattern::decode_pattern, per_axis_dispersion_of_material, per_axis_dispersion_to_json,
    },
    native::{
        CustomMaterialSnapshot, SnapshotColor, dispersion_model_from_dto, dispersion_model_to_json,
        snapshot_color, try_gem_material_from_custom_snapshot,
    },
};

use crate::{
    color_pattern::records::pattern_save_records, material::custom_material_name_problem,
    material_editor::LibraryMaterialRecord,
};

/// Everything a library stores for a copy of a material that a design file carries.
#[derive(Debug, Clone, PartialEq)]
pub struct CarriedMaterial {
    /// The material record.
    pub record: LibraryMaterialRecord,
    /// The pattern text and its format version.
    pub pattern: Option<(String, u32)>,
    /// The zones: text, relative to the stone, format version.
    pub zoning: Option<(String, bool, u32)>,
}

/// All records of the data `snapshot` a file carries, under `name`, for a stone
/// `stone_width_mm` wide.
///
/// A color pattern brings its zones, and its base zone's color goes into the record's band
/// column.
///
/// # Errors
///
/// The sentence for a pattern that this version cannot read or cannot turn into records.
pub fn carried_material(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
    stone_width_mm: f64,
) -> Result<CarriedMaterial, String> {
    let record = carried_record(name, snapshot);
    let Some(text) = snapshot.pattern.as_deref() else {
        return Ok(CarriedMaterial {
            record,
            pattern: None,
            zoning: None,
        });
    };
    let refused = |error: String| {
        format!("The color pattern of '{name}' cannot be copied by this version: {error}")
    };
    let pattern = decode_pattern(text).map_err(|error| refused(error.to_string()))?;
    let saved = pattern_save_records(&record, &pattern, stone_width_mm).map_err(refused)?;
    Ok(CarriedMaterial {
        record: saved.record,
        pattern: Some((saved.pattern_json, saved.pattern_version)),
        zoning: saved.zoning,
    })
}

/// The name a copy of the carried material `native_name` opens under: that name, or the first
/// "name 2", "name 3" that is neither a built-in's nor `taken` in the library.
#[must_use]
pub fn carried_copy_name(native_name: &str, taken: impl Fn(&str) -> bool) -> String {
    let free = |name: &str| custom_material_name_problem(name).is_none() && !taken(name);
    if free(native_name) {
        return native_name.to_owned();
    }
    let mut number = 2_u32;
    loop {
        let name = format!("{native_name} {number}");
        if free(&name) {
            return name;
        }
        number += 1;
    }
}

/// The library record of the data `snapshot` a file carries, under `name`.
///
/// The color pattern
/// is not part of a record: a library stores `snapshot.pattern` beside it. A caller that saves
/// the copy uses [`carried_material`].
#[must_use]
pub fn carried_record(name: &str, snapshot: &CustomMaterialSnapshot) -> LibraryMaterialRecord {
    let named = |text: &str| (!text.is_empty()).then(|| text.to_owned());
    let (tilt, azimuth, second) = snapshot.default_orientation();
    let recipe = match snapshot_color(snapshot) {
        // An older build edited the color: the edited color is the material's.
        SnapshotColor::EditedElsewhere(_) => None,
        SnapshotColor::Fantasy | SnapshotColor::Physics(_) => snapshot
            .color_recipe
            .as_ref()
            .map(|dto| dto.recipe_json.clone()),
    };
    let bands = snapshot
        .absorption_ray_bands_per_mm
        .as_ref()
        .and_then(RayBandRows::from_table)
        .and_then(|rays| absorption_ray_bands_to_json(&rays))
        .or_else(|| {
            snapshot
                .absorption_bands()
                .and_then(|rows| absorption_bands_to_json(&rows))
        });
    LibraryMaterialRecord {
        name: name.to_owned(),
        refractive_index: f64_to_f32(snapshot.mean_ri),
        dispersion: f64_to_f32(snapshot.dispersion_delta),
        birefringence: f64_to_f32(snapshot.birefringence_delta),
        absorption_rgb: snapshot.body_color().unwrap_or([0.0; 3]),
        crystal_system: named(&snapshot.crystal_system),
        optical_character: named(&snapshot.optical_character),
        biaxial_delta_beta_alpha: snapshot.biaxial_delta_beta_alpha.map(f64_to_f32),
        per_axis_dispersion_json: try_gem_material_from_custom_snapshot(name, snapshot)
            .ok()
            .and_then(|material| per_axis_dispersion_of_material(&material))
            .and_then(|curves| per_axis_dispersion_to_json(&curves)),
        specific_gravity: snapshot.specific_gravity.map(f64_to_f32),
        color_recipe_json: recipe,
        dispersion_model_json: snapshot
            .dispersion_model
            .as_ref()
            .and_then(dispersion_model_from_dto)
            .map(|model| dispersion_model_to_json(&model)),
        absorption_bands_json: bands,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        c_axis_second_azimuth_deg: second,
        inclusion_families_json: snapshot.inclusions.clone(),
        structure_json: snapshot.structure.clone(),
        gem_data_json: snapshot
            .gem_data
            .as_ref()
            .and_then(LibraryMaterial::encode_gem_data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{
        material::pattern::{ColorPattern, PatternAxis, TemplateId, encode_pattern, template},
        rough_plan::zoned_plan::decode_zoned,
    };

    /// A template with every color solved.
    fn solved(id: TemplateId) -> ColorPattern {
        let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
        for (n, at) in pattern.unsolved_colors().into_iter().enumerate() {
            let centre = 40.0_f32.mul_add(f32::from(u8::try_from(n).unwrap_or(u8::MAX)), 450.0);
            assert!(pattern.set_color_bands(at, vec![[centre, 30.0, 0.5]]));
        }
        pattern
    }

    fn trigonal(pattern: Option<String>) -> CustomMaterialSnapshot {
        let mut snapshot = CustomMaterialSnapshot::new(
            1.7,
            0.02,
            -0.008,
            Some(3.1),
            "Trigonal",
            "UniaxialNegative",
        );
        snapshot.pattern = pattern;
        snapshot
    }

    /// Fails if a carried pattern loses its zones or its base color, or a pattern that cannot
    /// be copied whole is copied in part.
    #[test]
    fn a_carried_pattern_comes_with_its_zones() {
        let plain = trigonal(None);
        let made = carried_material("Zorbium", &plain, 7.0).expect("copies");
        assert_eq!(made.record, carried_record("Zorbium", &plain));
        assert_eq!((made.pattern, made.zoning), (None, None));

        for relative in [false, true] {
            let mut pattern = solved(TemplateId::Bicolor);
            pattern.relative_to_stone = relative;
            let text = encode_pattern(&pattern).expect("encodes");
            let made = carried_material("Zorbium", &trigonal(Some(text.clone())), 7.0)
                .expect("copies");
            assert_eq!(made.pattern, Some((text, pattern.format_version())));
            let (zoned, stored_relative, _) = made.zoning.expect("zoned");
            assert_eq!(stored_relative, relative);
            assert_eq!(
                decode_zoned(&zoned).expect("zones"),
                pattern.to_stored_zoned().expect("zones").expect("zones")
            );
            assert!(made.record.absorption_bands_json.is_some());
        }

        let uniform = encode_pattern(&solved(TemplateId::Uniform)).expect("encodes");
        let made = carried_material("Zorbium", &trigonal(Some(uniform)), 7.0).expect("copies");
        assert!(made.pattern.is_some());
        assert_eq!(made.zoning, None);

        let unsolved = encode_pattern(&template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL))
            .expect("encodes");
        for text in [r#"{"version":99}"#.to_owned(), unsolved] {
            let error = carried_material("Zorbium", &trigonal(Some(text)), 7.0).unwrap_err();
            assert!(
                error.starts_with(
                    "The color pattern of 'Zorbium' cannot be copied by this version: "
                ),
                "{error}"
            );
        }
    }

    /// Fails if a copy takes a name the library or a built-in holds.
    #[test]
    fn a_copy_takes_the_first_free_name() {
        assert_eq!(carried_copy_name("Zorbium", |_| false), "Zorbium");
        let held = |name: &str| name == "Zorbium" || name == "Zorbium 2";
        assert_eq!(carried_copy_name("Zorbium", held), "Zorbium 3");
        assert_eq!(carried_copy_name("Diamond", |_| false), "Diamond 2");
    }

    /// Fails if the record loses the file's numbers, names or pattern-free data.
    #[test]
    fn the_record_holds_the_files_data() {
        let snapshot = CustomMaterialSnapshot::new(
            1.7,
            0.02,
            -0.008,
            Some(3.1),
            "Trigonal",
            "UniaxialNegative",
        );
        let record = carried_record("Zorbium", &snapshot);
        assert_eq!(record.name, "Zorbium");
        assert!((record.refractive_index - 1.7).abs() < 1e-6);
        assert_eq!(record.crystal_system.as_deref(), Some("Trigonal"));
        assert_eq!(record.specific_gravity, Some(3.1));
    }
}
