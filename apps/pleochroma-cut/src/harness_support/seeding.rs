//! Seeds of the design library database for the harness: `.asc` designs, Color Pattern
//! presets and a patterned custom material, written while the app is shut down. A preset can
//! also be removed while the app runs, as a second program would.

use super::database_path;
use crate::harness_effects::seed_source::SeedSource;

/// Stores `.asc` files in the design library database ([`database_path`]).
///
/// It does what the app's own import does (`local::import_asc_bytes`, then the measured
/// proportions, then `save_design`); `source` decides the address and the vault source. `files`
/// are `(file name, raw bytes)`. Returns how many were stored.
///
/// The database file is created when it does not exist yet. Call it while the app is shut down,
/// so no other connection is writing.
///
/// # Errors
///
/// The first failure (open, parse or save), naming the file.
pub fn seed_library_asc(files: &[(&str, &[u8])], source: SeedSource) -> Result<usize, String> {
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    for (name, bytes) in files {
        let mut imported = pleochroma_vault::local::import_asc_bytes(name, bytes, None)
            .map_err(|e| format!("{name}: {e}"))?;
        crate::gui::harness_apply_measured_metadata(&mut imported.detail);
        if let Some(url) = source.address(name) {
            imported.entry.url = url;
        }
        db.save_design(&imported.entry, &imported.detail, source.source_id())
            .map_err(|e| format!("{name}: cannot save: {e:#}"))?;
    }
    Ok(files.len())
}

/// Stores `.psdd` design files in the design library database ([`database_path`]), as the app's
/// own import does. `files` are `(file name, text)`. Returns how many were stored.
///
/// Call it while the app is shut down, so no other connection is writing.
///
/// # Errors
///
/// The first failure (open, parse or save), naming the file.
pub fn seed_library_native(files: &[(&str, &str)]) -> Result<usize, String> {
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    for (name, design) in files {
        let mut imported = pleochroma_vault::local::import_native_design(name, design.as_bytes())
            .map_err(|e| format!("{name}: {e}"))?;
        crate::gui::harness_apply_measured_metadata(&mut imported.detail);
        db.save_design(
            &imported.entry,
            &imported.detail,
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .map_err(|e| format!("{name}: cannot save: {e:#}"))?;
    }
    Ok(files.len())
}

/// Stores the custom material `name` with band colors and a stored color pattern in the design
/// library database ([`database_path`]).
///
/// Call it while the app is shut down, so no other connection is writing.
///
/// # Errors
///
/// The database cannot be opened, or the material or its pattern cannot be stored.
pub fn seed_patterned_material(name: &str) -> Result<(), String> {
    use pleochroma_cut_core::material::pattern::{
        PatternAxis, TemplateId, encode_pattern, template,
    };
    use pleochroma_vault::{db::sqlite::CustomMaterialParams, model::zoning::MaterialPatternRow};
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.55,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: Some("[[550.0,40.0,0.5]]"),
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .map_err(|e| format!("{name}: cannot save: {e:#}"))?;
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        pattern.set_color_bands(at, vec![[600.0, 40.0, 0.5]]);
    }
    db.save_material_pattern(&MaterialPatternRow {
        material_name: name.to_owned(),
        pattern_json: encode_pattern(&pattern).map_err(|e| format!("{name}: {e}"))?,
        version: pattern.format_version(),
    })
    .map_err(|e| format!("{name}: cannot save its pattern: {e:#}"))
}

/// [`seed_patterned_material`] with the zones of its pattern stored beside it, scaling with the
/// stone.
///
/// Call it while the app is shut down, so no other connection is writing.
///
/// # Errors
///
/// The database cannot be opened, or the material, its pattern or its zones cannot be stored.
pub fn seed_relative_zoned_material(name: &str) -> Result<(), String> {
    use pleochroma_cut_core::{
        material::pattern::decode_pattern,
        rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
    };
    use pleochroma_vault::model::zoning::MaterialZoningRow;
    seed_patterned_material(name)?;
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    let row = db
        .load_material_pattern(name)
        .map_err(|e| format!("{name}: {e:#}"))?
        .ok_or_else(|| format!("{name} has no pattern"))?;
    let zones = decode_pattern(&row.pattern_json)
        .map_err(|e| format!("{name}: {e}"))?
        .to_stored_zoned()
        .map_err(|e| format!("{name}: {e}"))?
        .ok_or_else(|| format!("the pattern of {name} has no zones"))?;
    db.save_material_zoning(&MaterialZoningRow {
        material_name: name.to_owned(),
        zoned_json: encode_zoned(&zones).map_err(|e| format!("{name}: {e}"))?,
        relative_to_stone: true,
        version: ZONING_FORMAT_VERSION,
    })
    .map_err(|e| format!("{name}: cannot save its zones: {e:#}"))
}

/// The stored band rows and pattern text of the custom material `name`, to compare before and
/// after an action that must not write.
///
/// # Errors
///
/// The database cannot be opened or the material cannot be read.
pub fn stored_pattern_record(name: &str) -> Result<String, String> {
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    let bands = db
        .get_custom_material(name)
        .map_err(|e| format!("{name}: {e:#}"))?
        .ok_or_else(|| format!("{name} is not stored"))?
        .absorption_bands_json;
    let pattern = db
        .load_material_pattern(name)
        .map_err(|e| format!("{name}: {e:#}"))?
        .map(|row| row.pattern_json);
    Ok(format!("{bands:?} {pattern:?}"))
}

/// Removes the Color Pattern preset `name` from the design library database.
///
/// The database is that of [`database_path`]. The row is removed over a connection of its own, as
/// another running program would while the app is open. Returns how many rows were removed.
///
/// # Errors
///
/// The database cannot be opened or the row cannot be removed.
pub fn delete_color_pattern_preset(name: &str) -> Result<usize, String> {
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    db.delete_color_pattern_preset(name)
        .map_err(|e| format!("{name}: cannot delete: {e:#}"))
}

/// Stores two Color Pattern presets this build cannot use in the design library database.
///
/// The database is [`database_path`]: "Broken" (its pattern text is not JSON) and "Future" (written by a
/// format version far newer than this build's).
///
/// Call it while the app is shut down, so no other connection is writing.
///
/// # Errors
///
/// The database cannot be opened or a row cannot be stored.
pub fn seed_color_pattern_presets() -> Result<(), String> {
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let path = database_path();
    let text = path.to_string_lossy().into_owned();
    let db = pleochroma_vault::db::sqlite::Database::new(Some(&text))
        .map_err(|e| format!("cannot open {text}: {e:#}"))?;
    for (name, pattern_json, version) in [("Broken", "{ not json", 1), ("Future", "{}", 99)] {
        db.save_color_pattern_preset(&ColorPatternPresetRow {
            name: name.to_owned(),
            pattern_json: pattern_json.to_owned(),
            version,
        })
        .map_err(|e| format!("{name}: cannot save: {e:#}"))?;
    }
    Ok(())
}
