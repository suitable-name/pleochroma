//! Crystal-classification <-> persistence conversions for the custom-material editor.
//!
//! The editor sets `crystal_system`, `optical_character` and `biaxial_delta_beta_alpha`
//! explicitly. Without explicit values, `GemMaterial::new_custom` infers them from the
//! birefringence.
//!
//! `pleochroma-vault`'s `CustomMaterialRow` does not depend on `pleochroma`, so it stores
//! `crystal_system` and `optical_character` as plain `Option<String>`: a `pleochroma` enum
//! variant's `Debug` name, e.g. `"Trigonal"`. This module holds the Slint combo-index <-> enum
//! conversions. The string <-> enum ones and the library row -> `GemMaterial` build live in
//! `pleochroma_cut_core::material`, shared with the command line. No Slint dependency: pure
//! data, exercised directly by the unit tests.

use pleochroma::optics::{
    chromophore::ChromophoreCatalogue,
    fluorescence::Fluorescence,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};
// The stored spelling of a crystal system and an optical character (the variant's `Debug`
// name, e.g. "Trigonal") lives in `pleochroma-cut-core`, next to the code the command line
// shares: `crystal_system_name` / `crystal_system_from_name` and the two for the optical
// character. A name nobody knows reads back as `None`, which a caller treats exactly like an
// absent row field.
use pleochroma_cut_core::material::{
    ColorMode, LibraryMaterial, crystal_system_name, optical_character_name,
};
use pleochroma_editor::material_reference::CustomGemData;
use pleochroma_formats::native::CustomGemDataTable;
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::material::CustomMaterialRow,
};
use std::sync::Arc;

/// `CrystalSystem`'s 7 variants, in the exact order `material_editor_dialog.slint`'s
/// crystal-system `ComboBox` lists them -- a combo index round-trips through this
/// order and [`crystal_system_from_index`]/[`crystal_system_to_index`] below.
const CRYSTAL_SYSTEMS: [CrystalSystem; 7] = [
    CrystalSystem::Cubic,
    CrystalSystem::Tetragonal,
    CrystalSystem::Hexagonal,
    CrystalSystem::Trigonal,
    CrystalSystem::Orthorhombic,
    CrystalSystem::Monoclinic,
    CrystalSystem::Triclinic,
];

/// `OpticalCharacter`'s 5 variants, in the exact order
/// `material_editor_dialog.slint`'s optical-character `ComboBox` lists them.
const OPTICAL_CHARACTERS: [OpticalCharacter; 5] = [
    OpticalCharacter::Isotropic,
    OpticalCharacter::UniaxialPositive,
    OpticalCharacter::UniaxialNegative,
    OpticalCharacter::BiaxialPositive,
    OpticalCharacter::BiaxialNegative,
];

/// `material_editor_dialog.slint`'s crystal-system `ComboBox` current-index -> enum.
/// `None` for an out-of-range index (defensive only -- the combo itself can never
/// produce one).
#[must_use]
pub fn crystal_system_from_index(idx: i32) -> Option<CrystalSystem> {
    usize::try_from(idx)
        .ok()
        .and_then(|idx| CRYSTAL_SYSTEMS.get(idx).copied())
}

/// `material_editor_dialog.slint`'s optical-character `ComboBox` current-index ->
/// enum. `None` for an out-of-range index (defensive only).
#[must_use]
pub fn optical_character_from_index(idx: i32) -> Option<OpticalCharacter> {
    usize::try_from(idx)
        .ok()
        .and_then(|idx| OPTICAL_CHARACTERS.get(idx).copied())
}

/// Inverse of [`crystal_system_from_index`] -- the material-editor pre-fill needs to
/// go the other way, from a saved row's real [`CrystalSystem`] back to the combo
/// index that selects it. `CRYSTAL_SYSTEMS` covers every variant, so this always
/// finds a match.
#[must_use]
pub fn crystal_system_to_index(cs: CrystalSystem) -> i32 {
    CRYSTAL_SYSTEMS
        .iter()
        .position(|&candidate| candidate == cs)
        .and_then(|idx| i32::try_from(idx).ok())
        .unwrap_or(0)
}

/// Inverse of [`optical_character_from_index`] -- see [`crystal_system_to_index`]'s
/// own doc comment for why the pre-fill needs this direction too.
#[must_use]
pub fn optical_character_to_index(oc: OpticalCharacter) -> i32 {
    OPTICAL_CHARACTERS
        .iter()
        .position(|&candidate| candidate == oc)
        .and_then(|idx| i32::try_from(idx).ok())
        .unwrap_or(0)
}

/// Whether `optical_character` is one of the two biaxial variants -- the only case
/// `biaxial_delta_beta_alpha` means anything (see that field's own doc comment on
/// `GemMaterial`) and the only case the dialog's delta-beta-alpha control is enabled
/// for.
#[must_use]
pub const fn is_biaxial(oc: OpticalCharacter) -> bool {
    matches!(
        oc,
        OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
    )
}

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

/// The stored default crystal orientation of the custom material called `name` (the match is
/// case-insensitive, as the catalogue lookup is), straight from its library row: `Some` only
/// when its tilt and azimuth are both stored, so a "Set, tilt 0" default is told apart from a
/// plain material. `None` for a built-in or unknown material. The cutting sheet and Cutting
/// Mode pass it on, since the axes baked into the material cannot show it.
#[must_use]
pub fn stored_default_orientation(
    rows: &[CustomMaterialRow],
    name: &str,
) -> Option<pleochroma_cut_core::CrystalOrientation> {
    rows.iter()
        .find(|row| row.name.eq_ignore_ascii_case(name))
        .and_then(|row| library_material(row).default_orientation())
}

/// [`stored_default_orientation`] read from the library, for the design's own material; `None`
/// when the design names none or the library cannot be read.
#[must_use]
pub fn stored_default_orientation_of(
    db: &std::sync::Mutex<Database>,
    design: &pleochroma_cut_core::Design,
) -> Option<pleochroma_cut_core::CrystalOrientation> {
    let name = design.material.name.as_deref()?;
    let row = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_custom_material(name)
        .ok()
        .flatten()?;
    library_material(&row).default_orientation()
}

/// Test-only form of [`save_gem_material_fields`] without a dispersion model or render-physics
/// columns.
///
/// Saves `material`'s name and crystal-optics fields via [`Database::save_custom_material`],
/// with `crystal_system` and `optical_character` as their stored names.
/// `biaxial_delta_beta_alpha` is stored as given (`None` for every non-biaxial material).
///
/// `ri`, `dispersion`, `birefringence` and `absorption_rgb` are passed loose because
/// `GemMaterial::new_custom` expands each into a curve or tensor that cannot be inverted. The
/// edit-buffer values are persisted as typed, so a later load rebuilds the identical material
/// through the same constructor.
///
/// # Errors
///
/// Returns whatever [`Database::save_custom_material`] returns.
#[cfg(test)]
#[expect(
    clippy::too_many_arguments,
    reason = "mirrors the vault row's columns; a params struct would only move the list"
)]
pub fn save_gem_material(
    db: &Database,
    material: &GemMaterial,
    ri: f32,
    dispersion: f32,
    birefringence: f32,
    absorption_rgb: [f32; 3],
    specific_gravity: Option<f32>,
    color_recipe_json: Option<&str>,
) -> anyhow::Result<()> {
    save_gem_material_fields(
        db,
        material,
        &MaterialSaveFields {
            ri,
            dispersion,
            birefringence,
            absorption_rgb,
            specific_gravity,
            color_recipe_json,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            per_axis_dispersion_json: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        },
    )
}

/// The editor values [`save_gem_material_fields`] stores next to a material's crystal
/// optics: the loose scalars [`save_gem_material`] documents, plus the dispersion model.
#[derive(Debug, Clone, Copy)]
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
    /// The body colour bands as the JSON `absorption_bands_to_json` writes; `None` means no bands,
    /// and the triple colours the material.
    pub absorption_bands_json: Option<&'a str>,
    /// The default crystal-axis tilt in degrees, or `None` for the material's built-in axis.
    pub c_axis_tilt_deg: Option<f32>,
    /// The default crystal-axis azimuth in degrees, or `None`.
    pub c_axis_azimuth_deg: Option<f32>,
    /// The default Second Axis turn in degrees of a biaxial material, or `None`.
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// The per-axis dispersion curves as the JSON `per_axis_dispersion_to_json` writes. `None`
    /// keeps what the library row already holds (a save that does not author the curves must
    /// not erase them); blank text clears them.
    pub per_axis_dispersion_json: Option<&'a str>,
    /// The oriented inclusion families as the JSON `inclusion_families_to_json` writes; `None`
    /// keeps the stored value, blank text clears it, as for the curves.
    pub inclusion_families_json: Option<&'a str>,
    /// The play-of-color choice as the JSON `structure_spec_to_json` writes; same rules as the
    /// inclusion families.
    pub structure_json: Option<&'a str>,
    /// The gem data the user entered as the JSON of a [`CustomGemDataTable`]. `None` keeps the
    /// stored value (a save that does not author gem data must not erase it); blank text clears
    /// it.
    pub gem_data_json: Option<&'a str>,
}

/// The text a save writes for one of the render-physics columns: `new` when it holds text, `None`
/// when it is blank (an explicit clear), and the `stored` value when the save says nothing.
fn carried<'a>(new: Option<&'a str>, stored: Option<&'a str>) -> Option<&'a str> {
    match new {
        Some(text) if text.trim().is_empty() => None,
        Some(text) => Some(text),
        None => stored,
    }
}

/// Saves `material` with the editor's values ([`MaterialSaveFields`]), including the dispersion
/// model and the render-physics columns.
///
/// # Errors
///
/// Returns whatever [`Database::save_custom_material`] returns.
pub fn save_gem_material_fields(
    db: &Database,
    material: &GemMaterial,
    fields: &MaterialSaveFields<'_>,
) -> anyhow::Result<()> {
    // The row being replaced, for the columns this save may leave alone. A read that fails
    // behaves like a row that is not there. Found without regard to letter case, as the vault
    // finds the row this save rewrites.
    let stored = db.get_custom_material(&material.name).ok().flatten();
    db.save_custom_material(&CustomMaterialParams {
        name: &material.name,
        refractive_index: fields.ri,
        dispersion: fields.dispersion,
        birefringence: fields.birefringence,
        absorption_rgb: fields.absorption_rgb,
        crystal_system: Some(crystal_system_name(material.crystal_system)),
        optical_character: Some(optical_character_name(material.optical_character)),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha,
        // The dialog authors these only once its curve, inclusion and structure sections exist;
        // until then a save keeps what the row holds (see `MaterialSaveFields`).
        per_axis_dispersion_json: carried(
            fields.per_axis_dispersion_json,
            stored
                .as_ref()
                .and_then(|row| row.per_axis_dispersion_json.as_deref()),
        ),
        specific_gravity: fields.specific_gravity,
        color_recipe_json: fields.color_recipe_json,
        dispersion_model_json: fields.dispersion_model_json,
        absorption_bands_json: fields.absorption_bands_json,
        c_axis_tilt_deg: fields.c_axis_tilt_deg,
        c_axis_azimuth_deg: fields.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: fields.c_axis_second_azimuth_deg,
        inclusion_families_json: carried(
            fields.inclusion_families_json,
            stored
                .as_ref()
                .and_then(|row| row.inclusion_families_json.as_deref()),
        ),
        structure_json: carried(
            fields.structure_json,
            stored
                .as_ref()
                .and_then(|row| row.structure_json.as_deref()),
        ),
        gem_data_json: carried(
            fields.gem_data_json,
            stored.as_ref().and_then(|row| row.gem_data_json.as_deref()),
        ),
    })
}

/// `text` without surrounding blanks, `None` when nothing is left.
fn non_blank(text: Option<&String>) -> Option<String> {
    text.map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
}

/// The gem data of `table` in the form the Stone tab card and the Material Reference show. A
/// Mohs figure off the scale and a toughness word nobody knows read as not recorded, as the
/// file's own checked views do. `None` when no field holds a value.
#[must_use]
pub fn custom_gem_data_from_table(table: &CustomGemDataTable) -> Option<CustomGemData> {
    let rank = LibraryMaterial::toughness_from_rank;
    let data = CustomGemData {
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

/// The gem data stored as `json` (a [`CustomGemDataTable`]); `None` for text that does not
/// parse and for a table with no usable value.
#[must_use]
pub fn custom_gem_data_from_json(json: &str) -> Option<CustomGemData> {
    LibraryMaterial::decode_gem_data(json).and_then(|table| custom_gem_data_from_table(&table))
}

/// The entries of `RenderContext::custom_material_gem_data` from custom-material rows: every row
/// whose [`CustomMaterialRow::gem_data_json`] holds at least one usable value, paired with its
/// name.
///
/// Like the specific gravity, the gem data is a side channel beside [`GemMaterial`]. It is
/// rebuilt from the rows on every save, delete and startup load, so it never drifts from the
/// library.
#[must_use]
pub fn custom_material_gem_data_from_rows(
    rows: &[CustomMaterialRow],
) -> Vec<(String, CustomGemData)> {
    rows.iter()
        .filter_map(|row| {
            let data = custom_gem_data_from_json(row.gem_data_json.as_deref()?)?;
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

/// The fluorescence of the custom materials in `rows` whose stored color mode is Physics,
/// resolved from their recipes: the value of `RenderContext::custom_material_fluorescence`.
/// Materials without an emitter are left out.
#[must_use]
pub fn custom_material_fluorescence_from_rows(
    rows: &[CustomMaterialRow],
) -> Vec<(String, Arc<Fluorescence>)> {
    let catalogue = ChromophoreCatalogue::global();
    rows.iter()
        .filter_map(|row| {
            let mode = ColorMode::from_json(row.color_recipe_json.as_deref()?)?;
            let glow = mode.fluorescence(catalogue);
            (!glow.is_empty()).then(|| (row.name.clone(), Arc::new(glow)))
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
    use pleochroma_cut_core::{
        material::{crystal_system_from_name, optical_character_from_name},
        native::dispersion_model_from_json,
    };

    #[test]
    fn crystal_system_str_round_trips_all_seven_variants() {
        for cs in CRYSTAL_SYSTEMS {
            let s = crystal_system_name(cs);
            assert_eq!(crystal_system_from_name(s), Some(cs), "variant={cs:?}");
        }
    }

    #[test]
    fn optical_character_str_round_trips_all_five_variants() {
        for oc in OPTICAL_CHARACTERS {
            let s = optical_character_name(oc);
            assert_eq!(optical_character_from_name(s), Some(oc), "variant={oc:?}");
        }
    }

    #[test]
    fn crystal_system_index_matches_the_declared_enum_order() {
        // `material_editor_dialog.slint`'s crystal-system `ComboBox` lists the seven
        // options in exactly this order -- pins the mapping so a reordering of either
        // side is caught here rather than silently mis-mapping a saved index.
        for (idx, cs) in CRYSTAL_SYSTEMS.iter().enumerate() {
            assert_eq!(
                crystal_system_from_index(i32::try_from(idx).unwrap()),
                Some(*cs),
                "idx={idx}"
            );
        }
    }

    #[test]
    fn optical_character_index_matches_the_declared_enum_order() {
        for (idx, oc) in OPTICAL_CHARACTERS.iter().enumerate() {
            assert_eq!(
                optical_character_from_index(i32::try_from(idx).unwrap()),
                Some(*oc),
                "idx={idx}"
            );
        }
    }

    #[test]
    fn crystal_system_to_index_round_trips_through_from_index_for_every_variant() {
        for cs in CRYSTAL_SYSTEMS {
            let idx = crystal_system_to_index(cs);
            assert_eq!(crystal_system_from_index(idx), Some(cs), "variant={cs:?}");
        }
    }

    #[test]
    fn optical_character_to_index_round_trips_through_from_index_for_every_variant() {
        for oc in OPTICAL_CHARACTERS {
            let idx = optical_character_to_index(oc);
            assert_eq!(
                optical_character_from_index(idx),
                Some(oc),
                "variant={oc:?}"
            );
        }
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

    #[test]
    fn is_biaxial_is_true_only_for_the_two_biaxial_variants() {
        assert!(is_biaxial(OpticalCharacter::BiaxialPositive));
        assert!(is_biaxial(OpticalCharacter::BiaxialNegative));
        assert!(!is_biaxial(OpticalCharacter::Isotropic));
        assert!(!is_biaxial(OpticalCharacter::UniaxialPositive));
        assert!(!is_biaxial(OpticalCharacter::UniaxialNegative));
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
        save_gem_material_fields(&db, &material, &fields).expect("save");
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
        save_gem_material(&db, &material, 1.5168, 0.008, 0.0, [0.0; 3], None, None)
            .expect("save plain");
        let rows = db.get_custom_materials().expect("read again");
        assert_eq!(rows[0].dispersion_model_json, None);
    }
}

#[cfg(test)]
mod physics_tests;
