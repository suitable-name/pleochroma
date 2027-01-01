//! The storage API of Color Patterns.
//!
//! Every function takes the vault [`Database`] (callers hold the `Mutex` guard) and returns an
//! `anyhow::Result`; "nothing stored" is `Ok(None)` / `Ok(false)` / an empty collection, never an
//! error, and a stored text that no longer parses is an `Err` with a sentence the UI can show.
//!
//! # What a save writes
//!
//! One transaction ([`Database::save_material_pattern_with_zoning`]): the material row (its
//! band column is the BASE zone's band rows, so a build that knows no zones shows the base color),
//! the `material_pattern` row, and the `material_zoning` row (the resolved zones; it is deleted
//! only for a pattern with neither shaped zones nor a Two- or Three-Color base, because the base
//! zone's directional colors live in that row). The zone geometry is stored as the pattern holds it: unit-wide
//! when the pattern is relative to the stone, millimeters otherwise.
//!
//! # Function index
//!
//! | area | functions |
//! |---|---|
//! | material pattern | `save_pattern` (tests), [`load_pattern`], `remove_pattern` (tests) |
//! | presets | [`save_preset`], [`replace_preset`], [`preset_lists`], [`delete_preset`], [`delete_and_reload`] |

use anyhow::{Context, Result, anyhow, bail};
use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, PATTERN_FORMAT_VERSION, PatternCodecError, decode_pattern, encode_pattern,
    zone_rank_fit,
};
use pleochroma_editor::color_pattern::{
    form::rank_text,
    presets::{PresetState, newer_preset_sentence},
    records::{PatternRows, pattern_rows},
};
#[cfg(test)]
use pleochroma_vault::db::sqlite::CustomMaterialParams;
use pleochroma_vault::{
    db::sqlite::Database,
    model::zoning::{ColorPatternPresetRow, MaterialPatternRow, MaterialZoningRow},
};
use tracing::warn;

/// Stores `pattern` as the pattern of the saved custom material `material_name`.
///
/// The material row is rebuilt from its CURRENT row (like `stage_adoption`) with the base zone's band
/// rows; a color recipe or legacy triple would take precedence over those bands, so both are
/// cleared. `stone_width_mm` is the width a relative pattern must resolve at (not positive: not
/// checked).
///
/// # Errors
///
/// A color is not solved yet, the pattern cannot become zones, the material is not saved in the
/// vault, a relative pattern does not resolve at `stone_width_mm`, or the vault write fails (the
/// transaction is then rolled back and nothing changed).
#[cfg(test)]
pub fn save_pattern(
    db: &Database,
    material_name: &str,
    pattern: &ColorPattern,
    stone_width_mm: f64,
) -> Result<()> {
    let Some(row) = db.get_custom_material(material_name)? else {
        bail!("Save the material '{material_name}' before giving it a color pattern");
    };
    let name = row.name.as_str();
    let PatternRecords {
        pattern: pattern_row,
        zoning: zoning_row,
        bands_json,
    } = pattern_records(name, pattern, stone_width_mm)?;
    db.save_material_pattern_with_zoning(
        &CustomMaterialParams {
            name,
            refractive_index: row.refractive_index,
            dispersion: row.dispersion,
            birefringence: row.birefringence,
            absorption_rgb: [0.0; 3],
            crystal_system: row.crystal_system.as_deref(),
            optical_character: row.optical_character.as_deref(),
            biaxial_delta_beta_alpha: row.biaxial_delta_beta_alpha,
            per_axis_dispersion_json: row.per_axis_dispersion_json.as_deref(),
            specific_gravity: row.specific_gravity,
            color_recipe_json: None,
            dispersion_model_json: row.dispersion_model_json.as_deref(),
            absorption_bands_json: bands_json.as_deref(),
            c_axis_tilt_deg: row.c_axis_tilt_deg,
            c_axis_azimuth_deg: row.c_axis_azimuth_deg,
            c_axis_second_azimuth_deg: row.c_axis_second_azimuth_deg,
            inclusion_families_json: row.inclusion_families_json.as_deref(),
            structure_json: row.structure_json.as_deref(),
            gem_data_json: row.gem_data_json.as_deref(),
        },
        &pattern_row,
        zoning_row.as_ref(),
    )
    .with_context(|| format!("The color pattern of '{name}' could not be saved"))
}

/// Refuses a pattern whose colors the host material cannot show: a cubic host with a
/// dichroic or trichroic base, a uniaxial host with three colors, a variant that fails the
/// host's rules. Nothing is written; the sentence names the host and the zone. `allowed` is the
/// highest rank the host takes (`allowed_rank`).
///
/// # Errors
///
/// A zone color does not fit the host.
pub fn ensure_host_accepts(
    name: &str,
    pattern: &ColorPattern,
    host: &GemMaterial,
    allowed: TensorRank,
) -> Result<()> {
    for zone in std::iter::once(&pattern.base).chain(&pattern.zones) {
        if !zone_rank_fit(&zone.color, host, allowed).is_usable() {
            bail!(
                "The color of the zone '{}' does not fit the material '{}' ({}). The pattern of '{name}' was not saved.",
                zone.name,
                host.name,
                rank_text(allowed),
            );
        }
    }
    Ok(())
}

pub(super) struct PatternRecords {
    pub(super) pattern: MaterialPatternRow,
    pub(super) zoning: Option<MaterialZoningRow>,
    pub(super) bands_json: Option<String>,
}

/// The vault rows of the shared pattern-to-record conversion ([`pattern_rows`]).
pub(super) fn pattern_records(
    name: &str,
    pattern: &ColorPattern,
    stone_width_mm: f64,
) -> Result<PatternRecords> {
    let PatternRows {
        pattern_json,
        pattern_version,
        zoning,
        bands_json,
    } = pattern_rows(name, pattern, stone_width_mm).map_err(|sentence| anyhow!(sentence))?;
    Ok(PatternRecords {
        pattern: MaterialPatternRow {
            material_name: name.to_string(),
            pattern_json,
            version: pattern_version,
        },
        zoning: zoning.map(
            |(zoned_json, relative_to_stone, version)| MaterialZoningRow {
                material_name: name.to_string(),
                zoned_json,
                relative_to_stone,
                version,
            },
        ),
        bands_json,
    })
}

/// The pattern stored for custom material `material_name`, or `None` when it has none.
///
/// # Errors
///
/// The vault read fails, or the stored text was written by a newer build or does not parse.
pub fn load_pattern(db: &Database, material_name: &str) -> Result<Option<ColorPattern>> {
    let Some(row) = db.load_material_pattern(material_name)? else {
        return Ok(None);
    };
    decode_pattern(&row.pattern_json)
        .map(Some)
        .with_context(|| format!("The color pattern of '{material_name}' cannot be used"))
}

/// Removes the pattern AND the zones of `material_name`; the material row keeps its base color.
/// Nothing stored is a no-op that succeeds.
///
/// # Errors
///
/// The vault write fails.
#[cfg(test)]
pub fn remove_pattern(db: &Database, material_name: &str) -> Result<()> {
    db.delete_material_pattern_and_zoning(material_name)
}

// ---- presets ---------------------------------------------------------------------------------

/// The stored preset a save under `name` would replace (trimmed; ASCII case is ignored), over
/// every stored row: a row a newer build wrote, or a damaged one, counts too.
///
/// # Errors
///
/// The vault read fails.
pub fn preset_conflict(db: &Database, name: &str) -> Result<Option<ColorPatternPresetRow>> {
    let name = name.trim();
    Ok(db
        .load_color_pattern_presets()?
        .into_iter()
        .find(|row| row.name.eq_ignore_ascii_case(name)))
}

/// Stores the new preset called `name` (trimmed). A name that is taken (ASCII case is ignored)
/// is refused: [`replace_preset`] is the explicit replacement.
///
/// # Errors
///
/// The name is blank or taken, the pattern cannot be stored, or the vault write fails.
pub fn save_preset(db: &Database, name: &str, pattern: &ColorPattern) -> Result<()> {
    if let Some(taken) = preset_conflict(db, name)? {
        bail!(
            "A preset called '{}' exists already. Replace it explicitly.",
            taken.name
        );
    }
    store_preset(db, name, pattern)
}

/// Replaces the preset called `name` (trimmed; ASCII case is ignored) by `pattern`, or stores it
/// when there is none. The stored row keeps its own spelling of the name. A stored row this
/// build cannot read (a newer format, or damaged text) is never replaced.
///
/// # Errors
///
/// The name is blank, the stored preset cannot be read by this build, the pattern cannot be
/// stored, or the vault write fails.
pub fn replace_preset(db: &Database, name: &str, pattern: &ColorPattern) -> Result<()> {
    if let Some(taken) = preset_conflict(db, name)?
        && read_preset(&taken).is_err()
    {
        bail!(
            "The preset '{}' was saved by a newer version or is damaged, so it is kept.",
            taken.name
        );
    }
    store_preset(db, name, pattern)
}

fn store_preset(db: &Database, name: &str, pattern: &ColorPattern) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("Give the preset a name");
    }
    db.save_color_pattern_preset(&ColorPatternPresetRow {
        name: name.to_string(),
        pattern_json: encode_pattern(pattern)
            .with_context(|| format!("The preset '{name}' could not be saved"))?,
        version: pattern.format_version(),
    })
}

/// The pattern of a stored preset, or why this build cannot use it. A version column above this
/// build's format counts even when the text still decodes: a newer program may give known fields
/// a new meaning.
pub(super) fn read_preset(row: &ColorPatternPresetRow) -> Result<ColorPattern, PresetState> {
    if row.version > PATTERN_FORMAT_VERSION {
        return Err(PresetState::Newer);
    }
    decode_pattern(&row.pattern_json).map_err(|error| match error {
        PatternCodecError::UnsupportedVersion(_) => PresetState::Newer,
        _ => PresetState::Damaged,
    })
}

/// Deletes the saved preset called `name` (the row stored under exactly that name, byte for
/// byte); returns whether there was one. A row a newer Pleochroma wrote is refused; a damaged
/// row is deleted, which is the only way to remove it.
///
/// # Errors
///
/// The vault read or write fails, or the row was written by a newer Pleochroma.
pub fn delete_preset(db: &Database, name: &str) -> Result<bool> {
    let Some(row) = db
        .load_color_pattern_presets()?
        .into_iter()
        .find(|row| row.name == name)
    else {
        return Ok(false);
    };
    if matches!(read_preset(&row), Err(PresetState::Newer)) {
        bail!("{}", newer_preset_sentence(&row.name));
    }
    Ok(db.delete_color_pattern_preset(&row.name)? > 0)
}

/// The readable presets and the unreadable ones, each by name.
pub type PresetLists = (Vec<(String, ColorPattern)>, Vec<(String, PresetState)>);

/// Deletes the preset `name` (see [`delete_preset`]) and returns whether there was one, with the
/// presets as they are now.
///
/// # Errors
///
/// The vault fails, or the row was written by a newer Pleochroma.
pub fn delete_and_reload(db: &Database, name: &str) -> Result<(bool, PresetLists)> {
    let deleted = delete_preset(db, name)?;
    Ok((deleted, preset_lists(db)?))
}

/// The readable presets and the unreadable ones, each by name, from one pass over the rows. The
/// gallery lists the unreadable ones too, so they can be reached.
///
/// # Errors
///
/// The vault read fails.
pub fn preset_lists(db: &Database) -> Result<PresetLists> {
    let mut readable = Vec::new();
    let mut unreadable = Vec::new();
    for row in db.load_color_pattern_presets()? {
        match read_preset(&row) {
            Ok(pattern) => readable.push((row.name, pattern)),
            Err(state) => {
                warn!(
                    "Color pattern preset '{}' cannot be used: {state:?}",
                    row.name
                );
                unreadable.push((row.name, state));
            }
        }
    }
    Ok((readable, unreadable))
}
