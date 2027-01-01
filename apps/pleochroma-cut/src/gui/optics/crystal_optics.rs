//! Crystal-classification <-> persistence conversions for the custom-material editor.
//!
//! The editor sets `crystal_system`, `optical_character` and `biaxial_delta_beta_alpha`
//! explicitly. Without explicit values, `GemMaterial::new_custom` infers them from the
//! birefringence.
//!
//! `pleochroma-vault`'s `CustomMaterialRow` does not depend on `pleochroma`, so it stores
//! `crystal_system` and `optical_character` as plain `Option<String>`: a `pleochroma` enum
//! variant's `Debug` name, e.g. `"Trigonal"`. The string <-> enum conversions and the library
//! row -> `GemMaterial` build live in `pleochroma_cut_core::material`, shared with the command
//! line; the dialog's combo-index <-> enum ones in
//! `pleochroma_editor::material_editor::form`, shared with the browser. No Slint dependency:
//! pure data, exercised directly by the unit tests.

use anyhow::Context as _;
use pleochroma::optics::{
    fluorescence::Fluorescence,
    materials::{CrystalSystem, GemMaterial},
};
// The stored spelling of a crystal system and an optical character (the variant's `Debug`
// name, e.g. "Trigonal") lives in `pleochroma-cut-core`, next to the code the command line
// shares: `crystal_system_name` / `crystal_system_from_name` and the two for the optical
// character. A name nobody knows reads back as `None`, which a caller treats exactly like an
// absent row field.
use pleochroma_cut_core::material::{
    ColorMode, LibraryMaterial, crystal_system_from_name, crystal_system_name,
    optical_character_name,
};
use pleochroma_editor::{material_editor::recipe_fluorescence, material_reference::CustomGemData};
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::material::CustomMaterialRow,
};
use std::sync::Arc;

/// Builds a `GemMaterial` from a persisted `CustomMaterialRow`.
///
/// A crystal-optics field the row stores as `NULL` (the columns added by
/// `Database::migrate_crystal_optics_columns`) keeps what `GemMaterial::new_custom` infers from
/// `birefringence`, so an older row renders unchanged.
///
/// A row whose `dispersion_model_json` holds a usable Sellmeier or Cauchy model builds its curve
/// with `GemMaterial::new_custom_with_dispersion`. Without one, or when the model fails
/// `DispersionModel::validate`, the curve is `new_custom`'s fit of `refractive_index` and
/// `dispersion`.
///
/// The work is `pleochroma_cut_core::material::LibraryMaterial::gem_material`, shared with the
/// command line; this function only copies the row's fields into it.
#[must_use]
pub fn gem_material_from_row(row: &CustomMaterialRow) -> GemMaterial {
    library_material(row).gem_material()
}

/// The fields of `row` as the plain values `pleochroma-cut-core` builds a material and a
/// file snapshot from (the vault crate cannot name that type, so the copy is made here).
#[must_use]
pub fn library_material(row: &CustomMaterialRow) -> LibraryMaterial<'_> {
    LibraryMaterial {
        name: &row.name,
        refractive_index: row.refractive_index,
        dispersion: row.dispersion,
        birefringence: row.birefringence,
        absorption_rgb: row.absorption_rgb,
        crystal_system: row.crystal_system.as_deref(),
        optical_character: row.optical_character.as_deref(),
        biaxial_delta_beta_alpha: row.biaxial_delta_beta_alpha,
        specific_gravity: row.specific_gravity,
        color_recipe_json: row.color_recipe_json.as_deref(),
        dispersion_model_json: row.dispersion_model_json.as_deref(),
        absorption_bands_json: row.absorption_bands_json.as_deref(),
        c_axis_tilt_deg: row.c_axis_tilt_deg,
        c_axis_azimuth_deg: row.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: row.c_axis_second_azimuth_deg,
        per_axis_dispersion_json: row.per_axis_dispersion_json.as_deref(),
        inclusion_families_json: row.inclusion_families_json.as_deref(),
        structure_json: row.structure_json.as_deref(),
        gem_data_json: row.gem_data_json.as_deref(),
    }
}

/// The warning to show after the library's custom materials are loaded: the first material
/// whose stored color zones could not be used (`zone_problem`: its name and the reason) and
/// the first whose per-axis curves are not used. `None` when there is neither.
#[must_use]
pub fn library_load_warning(
    zone_problem: Option<&(String, String)>,
    rows: &[CustomMaterialRow],
) -> Option<String> {
    let zones = zone_problem.map(|(name, sentence)| {
        if name.is_empty() {
            sentence.clone()
        } else {
            format!(
                "The zones of '{name}' could not be used; it renders in its base color. \
                 ({sentence})"
            )
        }
    });
    let curves = rows
        .iter()
        .find_map(|row| library_material(row).unused_curves_sentence());
    let sentences: Vec<String> = zones.into_iter().chain(curves).collect();
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The stored default crystal orientation of the design's own custom material, straight from its
/// library row: `Some` only when its tilt and azimuth are both stored, so a "Set, tilt 0"
/// default is told apart from a plain material. The cutting sheet and Cutting Mode pass it on,
/// since the axes baked into the material cannot show it.
///
/// `Ok(None)` means that no default is stored, also for a built-in or unknown material and for
/// a design that names none. A caller must not go on after an error: only this row says that a
/// default of tilt 0 was set.
///
/// # Errors
///
/// Returns an error when the library cannot be read.
pub fn stored_default_orientation_of(
    db: &std::sync::Mutex<Database>,
    design: &pleochroma_cut_core::Design,
) -> anyhow::Result<Option<pleochroma_cut_core::CrystalOrientation>> {
    let Some(name) = design.material.name.as_deref() else {
        return Ok(None);
    };
    let row = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_custom_material(name)
        .with_context(|| {
            format!("The stored crystal orientation of '{name}' could not be read")
        })?;
    Ok(row.and_then(|row| library_material(&row).default_orientation()))
}

/// Saves `material` with `fields` as the editor's save writes them. Test only.
///
/// # Errors
///
/// Returns whatever [`Database::save_custom_material`] returns.
#[cfg(test)]
pub fn save_gem_material(
    db: &Database,
    material: &GemMaterial,
    fields: &MaterialSaveFields<'_>,
) -> anyhow::Result<()> {
    db.save_custom_material(&material_params(
        material,
        fields,
        Some(material.crystal_system),
    ))
}

/// The editor values a save stores next to a material's crystal optics.
///
/// `ri`, `dispersion`, `birefringence` and `absorption_rgb` are passed loose because
/// `GemMaterial::new_custom` expands each into a curve or tensor that cannot be inverted. The
/// edit-buffer values are persisted as typed, so a later load rebuilds the identical material
/// through the same constructor.
#[derive(Debug, Clone, Copy, Default)]
pub struct MaterialSaveFields<'a> {
    /// The refractive index (`n_d` of the model when `dispersion_model_json` is set).
    pub ri: f32,
    /// The Fraunhofer `n_F - n_C` figure (the model's own when `dispersion_model_json` is
    /// set).
    pub dispersion: f32,
    /// The birefringence.
    pub birefringence: f32,
    /// The absorption triple an older build reads as the color.
    pub absorption_rgb: [f32; 3],
    /// The specific gravity, `None` for "not recorded".
    pub specific_gravity: Option<f32>,
    /// The serialized `ColorMode`, stored exactly as given.
    pub color_recipe_json: Option<&'a str>,
    /// The dispersion model as the JSON `dispersion_model_to_json` writes, or `None` for
    /// the plain refractive-index-and-dispersion path.
    pub dispersion_model_json: Option<&'a str>,
    /// The body color bands as the JSON `absorption_bands_to_json` writes; `None` means no bands,
    /// and the triple colors the material.
    pub absorption_bands_json: Option<&'a str>,
    /// The default crystal-axis tilt in degrees, or `None` for the material's built-in axis.
    pub c_axis_tilt_deg: Option<f32>,
    /// The default crystal-axis azimuth in degrees, or `None`.
    pub c_axis_azimuth_deg: Option<f32>,
    /// The default Second Axis turn in degrees of a biaxial material, or `None`.
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// The per-axis dispersion curves as the JSON `per_axis_dispersion_to_json` writes. `None`
    /// or blank text clears the column. A caller that wants to keep a stored value passes it.
    pub per_axis_dispersion_json: Option<&'a str>,
    /// The oriented inclusion families as the JSON `inclusion_families_to_json` writes. `None`
    /// or blank text clears the column. A caller that wants to keep a stored value passes it.
    pub inclusion_families_json: Option<&'a str>,
    /// The play-of-color choice as the JSON `structure_spec_to_json` writes. `None` or blank
    /// text clears the column. A caller that wants to keep a stored value passes it.
    pub structure_json: Option<&'a str>,
    /// The entered gem data as JSON. `None` or blank text clears the column. A caller that
    /// wants to keep a stored value passes it.
    pub gem_data_json: Option<&'a str>,
}

/// `text` as a column stores it: `None` when it is blank.
fn filled(text: Option<&str>) -> Option<&str> {
    text.filter(|t| !t.trim().is_empty())
}

pub(super) fn material_params<'a>(
    material: &'a GemMaterial,
    fields: &'a MaterialSaveFields<'a>,
    recorded_system: Option<CrystalSystem>,
) -> CustomMaterialParams<'a> {
    CustomMaterialParams {
        name: &material.name,
        refractive_index: fields.ri,
        dispersion: fields.dispersion,
        birefringence: fields.birefringence,
        absorption_rgb: fields.absorption_rgb,
        crystal_system: recorded_system.map(crystal_system_name),
        optical_character: Some(optical_character_name(material.optical_character)),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha,
        per_axis_dispersion_json: filled(fields.per_axis_dispersion_json),
        specific_gravity: fields.specific_gravity,
        color_recipe_json: fields.color_recipe_json,
        dispersion_model_json: fields.dispersion_model_json,
        absorption_bands_json: fields.absorption_bands_json,
        c_axis_tilt_deg: fields.c_axis_tilt_deg,
        c_axis_azimuth_deg: fields.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: fields.c_axis_second_azimuth_deg,
        inclusion_families_json: filled(fields.inclusion_families_json),
        structure_json: filled(fields.structure_json),
        gem_data_json: filled(fields.gem_data_json),
    }
}

/// `text` without surrounding blanks, `None` when nothing is left.
fn non_blank(text: Option<&String>) -> Option<String> {
    text.map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// Read both independently stored columns. A missing or unreadable gem table cannot hide
/// a recorded crystal system, and an unknown system cannot erase the cutter's notes.
pub(super) fn custom_gem_data_from_columns(
    json: Option<&str>,
    system: Option<&str>,
) -> Option<CustomGemData> {
    let table = json
        .and_then(LibraryMaterial::decode_gem_data)
        .unwrap_or_default();
    let rank = LibraryMaterial::toughness_from_rank;
    let data = CustomGemData {
        crystal_system: system.and_then(crystal_system_from_name),
        mohs: table.mohs_range(),
        toughness: table
            .toughness_ranks()
            .and_then(|(from, to)| Some((rank(from)?, rank(to)?))),
        cleavage: non_blank(table.cleavage.as_ref()),
        fracture: non_blank(table.fracture.as_ref()),
        care: non_blank(table.care.as_ref()),
        source: non_blank(table.source.as_ref()),
    };
    (data != CustomGemData::default()).then_some(data)
}

/// The startup gem data for every row with usable gem facts or a recorded crystal system.
#[must_use]
pub fn custom_material_gem_data_from_rows(
    rows: &[CustomMaterialRow],
) -> Vec<(String, CustomGemData)> {
    rows.iter()
        .filter_map(|row| {
            let data = custom_gem_data_from_columns(
                row.gem_data_json.as_deref(),
                row.crystal_system.as_deref(),
            )?;
            Some((row.name.clone(), data))
        })
        .collect()
}

/// The names of the custom materials in `rows` whose stored color mode is Physics: the value
/// of `RenderContext::custom_material_physics`, so the render, export and remote scene paths
/// know which materials take the 7 mm default stone width.
#[must_use]
pub fn custom_material_physics_from_rows(rows: &[CustomMaterialRow]) -> Vec<String> {
    rows.iter()
        .filter(|row| {
            row.color_recipe_json
                .as_deref()
                .and_then(ColorMode::from_json)
                .is_some_and(|m| m.is_physics())
        })
        .map(|row| row.name.clone())
        .collect()
}

/// The own light sources of the custom materials in `rows` whose stored color mode is Physics,
/// resolved from their recipes: the value of `RenderContext::custom_material_fluorescence`.
/// Materials without an emitter are left out.
#[must_use]
pub fn custom_material_fluorescence_from_rows(
    rows: &[CustomMaterialRow],
) -> Vec<(String, Arc<Fluorescence>)> {
    rows.iter()
        .filter_map(|row| {
            let glow = recipe_fluorescence(row.color_recipe_json.as_deref())?;
            Some((row.name.clone(), Arc::new(glow)))
        })
        .collect()
}

/// The entries of `RenderContext::custom_material_specific_gravity` from custom-material rows:
/// every row with a recorded [`CustomMaterialRow::specific_gravity`], paired with its name.
///
/// Specific gravity is a side channel beside [`GemMaterial`], read by the carat-weight estimate.
/// It is rebuilt from the rows on every save, delete and startup load, so it never drifts from
/// the library.
#[must_use]
pub fn custom_material_specific_gravity_from_rows(
    rows: &[CustomMaterialRow],
) -> Vec<(String, f64)> {
    rows.iter()
        .filter_map(|row| {
            row.specific_gravity
                .map(|sg| (row.name.clone(), f64::from(sg)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::optics::materials::OpticalCharacter;
    use pleochroma_cut_core::{
        material::optical_character_from_name, native::dispersion_model_from_json,
    };
    use pleochroma_editor::material_editor::form::{
        crystal_system_from_index, optical_character_from_index,
    };
    use std::collections::BTreeSet;

    #[test]
    fn crystal_system_str_round_trips_all_seven_variants() {
        let systems: Vec<_> = (0..7).filter_map(crystal_system_from_index).collect();
        assert_eq!(systems.len(), 7);
        let mut names = BTreeSet::new();
        for cs in systems {
            let s = crystal_system_name(cs);
            assert_eq!(crystal_system_from_name(s), Some(cs), "variant={cs:?}");
            names.insert(s);
        }
        assert_eq!(names.len(), 7, "{names:?}");
    }

    #[test]
    fn optical_character_str_round_trips_all_five_variants() {
        let characters: Vec<_> = (0..5).filter_map(optical_character_from_index).collect();
        assert_eq!(characters.len(), 5);
        let mut names = BTreeSet::new();
        for oc in characters {
            let s = optical_character_name(oc);
            assert_eq!(optical_character_from_name(s), Some(oc), "variant={oc:?}");
            names.insert(s);
        }
        assert_eq!(names.len(), 5, "{names:?}");
    }

    #[test]
    fn unrecognized_strings_and_out_of_range_indices_return_none() {
        assert_eq!(crystal_system_from_name("Amorphous"), None);
        assert_eq!(optical_character_from_name(""), None);
        assert_eq!(crystal_system_from_index(-1), None);
        assert_eq!(crystal_system_from_index(99), None);
        assert_eq!(optical_character_from_index(-1), None);
        assert_eq!(optical_character_from_index(99), None);
    }

    /// A row whose three crystal-optics fields are `None` must produce the same `GemMaterial`
    /// as calling `new_custom` directly, so its appearance does not change.
    #[test]
    fn row_with_no_stored_crystal_optics_falls_back_to_new_custom_inference() {
        let row = CustomMaterialRow {
            name: "Legacy Custom Sapphire".to_string(),
            refractive_index: 1.768,
            dispersion: 0.018,
            birefringence: -0.008,
            absorption_rgb: [2.8, 1.2, 0.1],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        };
        let from_row = gem_material_from_row(&row);
        let inferred = GemMaterial::new_custom(
            &row.name,
            row.refractive_index,
            row.dispersion,
            row.birefringence,
            row.absorption_rgb,
        );
        assert_eq!(from_row.crystal_system, inferred.crystal_system);
        assert_eq!(from_row.optical_character, inferred.optical_character);
        assert_eq!(
            from_row.biaxial_delta_beta_alpha,
            inferred.biaxial_delta_beta_alpha
        );
        // Sanity: this row's negative birefringence must have inferred
        // Trigonal/UniaxialNegative, not silently fallen back to isotropic Cubic.
        assert_eq!(from_row.crystal_system, CrystalSystem::Trigonal);
        assert_eq!(
            from_row.optical_character,
            OpticalCharacter::UniaxialNegative
        );
    }

    /// Stored crystal-optics fields override `new_custom`'s inference, including a
    /// `BiaxialPositive` with `Some(delta)`, which `new_custom` never produces on its own.
    ///
    /// The final assertion: a biaxial character alone does not decline the GPU path (only band
    /// count and zoning do, see `gpu_material_decline`).
    #[test]
    fn row_with_stored_crystal_optics_overrides_new_custom_inference() {
        let row = CustomMaterialRow {
            name: "Custom Tanzanite".to_string(),
            refractive_index: 1.691,
            dispersion: 0.030,
            birefringence: 0.0130,
            absorption_rgb: [1.8, 1.6, 0.2],
            crystal_system: Some("Orthorhombic".to_string()),
            optical_character: Some("BiaxialPositive".to_string()),
            biaxial_delta_beta_alpha: Some(0.0070),
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        };
        let material = gem_material_from_row(&row);
        assert_eq!(material.crystal_system, CrystalSystem::Orthorhombic);
        assert_eq!(
            material.optical_character,
            OpticalCharacter::BiaxialPositive
        );
        assert_eq!(material.biaxial_delta_beta_alpha, Some(0.0070));
        assert!(material.gpu_supported());
    }

    // --- custom_material_specific_gravity_from_rows ---

    fn row_named(name: &str, specific_gravity: Option<f32>) -> CustomMaterialRow {
        CustomMaterialRow {
            name: name.to_string(),
            refractive_index: 1.7,
            dispersion: 0.02,
            birefringence: 0.0,
            absorption_rgb: [0.0, 0.0, 0.0],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        }
    }

    /// Only rows with a recorded SG contribute an entry: a row with `None` (no gravity typed)
    /// is skipped rather than shown as a spurious `Some(0.0)`.
    #[test]
    fn only_rows_with_a_recorded_sg_produce_an_entry() {
        let rows = [
            row_named("My Garnet", Some(3.90)),
            row_named("Custom Diamond", None),
        ];
        let entries = custom_material_specific_gravity_from_rows(&rows);
        // Exact `f32` -> `f64` widening (no arithmetic in between), but still not
        // literal-equal to a directly-typed `f64` -- see the `f32`/`f64` binary
        // representations of 3.90 -- so this compares by name and by tolerance
        // rather than a brittle `assert_eq!` against a `vec![...]` literal.
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].0, "My Garnet");
        assert!((entries[0].1 - 3.90_f64).abs() < 1e-6);
    }

    #[test]
    fn an_empty_row_set_produces_no_entries() {
        assert_eq!(
            custom_material_specific_gravity_from_rows(&[]),
            Vec::<(String, f64)>::new()
        );
    }

    /// `f32` -> `f64` widening must not distort the stored value beyond ordinary
    /// float-widening precision.
    #[test]
    fn widens_the_stored_f32_without_meaningful_precision_loss() {
        let rows = [row_named("My Garnet", Some(3.9))];
        let entries = custom_material_specific_gravity_from_rows(&rows);
        assert!((entries[0].1 - 3.9_f64).abs() < 1e-6);
    }

    #[test]
    fn a_library_that_cannot_be_read_is_not_a_material_without_a_default() {
        let named = |name: Option<&str>| {
            let mut design = pleochroma_cut_core::Design::concave_fixture();
            design.material.name = name.map(str::to_owned);
            design
        };
        let good = test_libraries::Library::with_two_materials();
        let ask = |name: Option<&str>| {
            stored_default_orientation_of(&good.db, &named(name)).expect("read")
        };
        assert_eq!(
            ask(Some("blue fan")),
            Some(pleochroma_cut_core::CrystalOrientation::from_angles(
                0.0, 0.0, None
            ))
        );
        assert_eq!(ask(Some("Plain")), None);
        assert_eq!(ask(Some("Sapphire")), None);
        assert_eq!(ask(None), None);

        let broken = test_libraries::Library::unreadable();
        let error = stored_default_orientation_of(&broken.db, &named(Some("Blue Fan")))
            .expect_err("the table is gone");
        assert!(
            format!("{error:#}")
                .starts_with("The stored crystal orientation of 'Blue Fan' could not be read"),
            "{error:#}"
        );
        let unnamed = stored_default_orientation_of(&broken.db, &named(None)).expect("no read");
        assert_eq!(unnamed, None);
    }

    #[test]
    fn blank_text_is_no_text() {
        assert_eq!(filled(None), None);
        assert_eq!(filled(Some(" \n")), None);
        assert_eq!(filled(Some(" x ")), Some(" x "));
    }

    // --- dispersion model column ---

    const BK7_JSON: &str = r#"{"kind":"sellmeier3","b":[1.0396122,0.23179235,1.0104694],"c":[0.006000699,0.020017914,103.56065]}"#;

    fn row_with_model(json: Option<&str>) -> CustomMaterialRow {
        CustomMaterialRow {
            refractive_index: 1.5168,
            dispersion: 0.008,
            dispersion_model_json: json.map(str::to_string),
            ..row_named("My Glass", None)
        }
    }

    /// A row without a model is the `new_custom` Cauchy fit of its two scalars, curve
    /// included: nothing saved before the column existed changes.
    #[test]
    fn a_row_without_a_model_keeps_the_plain_cauchy_fit() {
        let row = row_with_model(None);
        let material = gem_material_from_row(&row);
        let plain = GemMaterial::new_custom(
            &row.name,
            row.refractive_index,
            row.dispersion,
            row.birefringence,
            row.absorption_rgb,
        );
        assert_eq!(material.dispersion, plain.dispersion);
        assert_eq!(material, plain);
    }

    /// A row with a model renders with that model, not the flat fit of its scalars.
    #[test]
    fn a_row_with_a_model_builds_that_curve() {
        let row = row_with_model(Some(BK7_JSON));
        let material = gem_material_from_row(&row);
        let model = dispersion_model_from_json(BK7_JSON).expect("the fixture is a valid model");
        assert_eq!(material.dispersion, model);
        assert!(matches!(
            material.dispersion,
            pleochroma::optics::dispersion::DispersionModel::Sellmeier3 { .. }
        ));
        assert!((material.dispersion.n_d() - 1.5168).abs() < 0.002);
        // Crystal optics still come from the same rules as the plain path.
        assert_eq!(material.crystal_system, CrystalSystem::Cubic);
        assert_eq!(material.optical_character, OpticalCharacter::Isotropic);
    }

    /// A stored model that cannot render (a resonance at 600 nm, text that is not a
    /// model) is ignored, and the row takes the plain path instead of drawing a clear block.
    #[test]
    fn an_unusable_stored_model_falls_back_to_the_plain_path() {
        let plain = gem_material_from_row(&row_with_model(None));
        for json in [
            r#"{"kind":"sellmeier1","b1":1.0,"c1":0.36}"#,
            r#"{"kind":"cauchy","a":0.5,"b":0.0,"c":0.0}"#,
            "not json",
            "",
        ] {
            let material = gem_material_from_row(&row_with_model(Some(json)));
            assert_eq!(material, plain, "{json}");
        }
    }

    /// The model written by the save path comes back from the vault as the same curve, and
    /// saving without one clears the column.
    #[test]
    fn the_vault_round_trips_the_dispersion_model() {
        let db = Database::new(Some(":memory:")).expect("in-memory database");
        let model = dispersion_model_from_json(BK7_JSON).expect("valid model");
        let material = GemMaterial::new_custom_with_dispersion("My Glass", model, 0.0, [0.0; 3]);
        let json = pleochroma_cut_core::native::dispersion_model_to_json(&model);
        let fields = MaterialSaveFields {
            ri: model.n_d(),
            dispersion: model.delta_f_c(),
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: Some(&json),
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            per_axis_dispersion_json: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        };
        save_gem_material(&db, &material, &fields).expect("save");
        let rows = db.get_custom_materials().expect("read");
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].dispersion_model_json.as_deref(),
            Some(json.as_str())
        );
        assert_eq!(gem_material_from_row(&rows[0]).dispersion, model);

        // The stored scalars are the model's own n_d and n_F - n_C.
        assert!((rows[0].refractive_index - model.n_d()).abs() < 1e-6);
        assert!((rows[0].dispersion - model.delta_f_c()).abs() < 1e-6);

        // Back to the plain path: the plain save writes no model.
        save_gem_material(
            &db,
            &material,
            &MaterialSaveFields {
                ri: 1.5168,
                dispersion: 0.008,
                ..MaterialSaveFields::default()
            },
        )
        .expect("save plain");
        let rows = db.get_custom_materials().expect("read again");
        assert_eq!(rows[0].dispersion_model_json, None);
    }
}

#[cfg(test)]
mod physics_tests;
#[cfg(test)]
pub mod test_libraries;
