//! The user's custom materials (`custom_gem_materials`).
//!
//! # One material per name, whatever its letter case
//!
//! A material is found by its name without regard to letter case (ASCII, SQLite's `NOCASE`):
//! the pattern, zoning and color-variant tables key the name that way, and the app decides
//! "this save overwrites that material" that way. The table's own `UNIQUE` on `name` is
//! case-sensitive, so [`Database::save_custom_material`] and
//! [`Database::delete_custom_material`] look the row up with `NOCASE` themselves, and the
//! unique index of [`Database::migrate_custom_material_name_nocase`] makes the database refuse
//! a second row.

use super::{Database, preview_axis::is_unreadable_row};
use crate::model::material::CustomMaterialRow;
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use tracing::warn;

/// The columns of a material read, in the order [`material_of_row`] reads them.
const MATERIAL_COLUMNS: &str = "name, refractive_index, dispersion, birefringence, absorption_r, \
     absorption_g, absorption_b, crystal_system, optical_character, biaxial_delta_beta_alpha, \
     per_axis_dispersion_json, specific_gravity, color_recipe_json, dispersion_model_json, \
     absorption_bands_json, c_axis_tilt_deg, c_axis_azimuth_deg, c_axis_second_azimuth_deg, \
     inclusion_families_json, structure_json, gem_data_json";

/// The unique index on a custom material's name with letter case ignored.
const NAME_NOCASE_INDEX: &str = "idx_custom_gem_materials_name_nocase";

/// Rewrites the row whose name equals `?1` with letter case ignored: the new spelling and all
/// twenty values. The parameters are those of [`INSERT_MATERIAL_SQL`], in the same order.
const UPDATE_MATERIAL_SQL: &str = "
    UPDATE custom_gem_materials SET
        name = ?1, refractive_index = ?2, dispersion = ?3, birefringence = ?4,
        absorption_r = ?5, absorption_g = ?6, absorption_b = ?7,
        crystal_system = ?8, optical_character = ?9, biaxial_delta_beta_alpha = ?10,
        per_axis_dispersion_json = ?11, specific_gravity = ?12, color_recipe_json = ?13,
        dispersion_model_json = ?14, absorption_bands_json = ?15, c_axis_tilt_deg = ?16,
        c_axis_azimuth_deg = ?17, c_axis_second_azimuth_deg = ?18,
        inclusion_families_json = ?19, structure_json = ?20, gem_data_json = ?21
    WHERE id = (
        SELECT id FROM custom_gem_materials
        WHERE name = ?1 COLLATE NOCASE
        ORDER BY id DESC LIMIT 1
    )";

/// Adds a material row.
const INSERT_MATERIAL_SQL: &str = "
    INSERT INTO custom_gem_materials (
        name, refractive_index, dispersion, birefringence,
        absorption_r, absorption_g, absorption_b,
        crystal_system, optical_character, biaxial_delta_beta_alpha,
        per_axis_dispersion_json, specific_gravity, color_recipe_json,
        dispersion_model_json, absorption_bands_json, c_axis_tilt_deg,
        c_axis_azimuth_deg, c_axis_second_azimuth_deg,
        inclusion_families_json, structure_json, gem_data_json
    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
              ?19, ?20, ?21)";

/// A stored custom-material value (SQLite REAL, `f64`) as the `f32` the material model holds.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the material model is f32; stored refractive indices and absorptions are small values in the normal float range"
)]
const fn to_f32(value: f64) -> f32 {
    value as f32
}

/// Reads the columns of [`MATERIAL_COLUMNS`] from `row`.
fn material_of_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CustomMaterialRow> {
    let optional_f32 = |index: usize| -> rusqlite::Result<Option<f32>> {
        Ok(row.get::<_, Option<f64>>(index)?.map(to_f32))
    };
    Ok(CustomMaterialRow {
        name: row.get(0)?,
        refractive_index: to_f32(row.get(1)?),
        dispersion: to_f32(row.get(2)?),
        birefringence: to_f32(row.get(3)?),
        absorption_rgb: [
            to_f32(row.get(4)?),
            to_f32(row.get(5)?),
            to_f32(row.get(6)?),
        ],
        crystal_system: row.get(7)?,
        optical_character: row.get(8)?,
        biaxial_delta_beta_alpha: optional_f32(9)?,
        per_axis_dispersion_json: row.get(10)?,
        specific_gravity: optional_f32(11)?,
        color_recipe_json: row.get(12)?,
        dispersion_model_json: row.get(13)?,
        absorption_bands_json: row.get(14)?,
        c_axis_tilt_deg: optional_f32(15)?,
        c_axis_azimuth_deg: optional_f32(16)?,
        c_axis_second_azimuth_deg: optional_f32(17)?,
        inclusion_families_json: row.get(18)?,
        structure_json: row.get(19)?,
        gem_data_json: row.get(20)?,
    })
}

/// Bundled parameters for [`Database::save_custom_material`].
///
/// Follows the `RayMaterialContext` pattern in
/// `crates/pleochroma/src/optics/raytracer/refraction/context.rs`. Borrows its strings rather
/// than reusing [`crate::model::material::CustomMaterialRow`], which owns them (a read returns
/// it): a caller about to save usually already holds `&str`s, and allocating just to call this
/// would cost more than the extra parameters.
pub struct CustomMaterialParams<'a> {
    /// Material name.
    pub name: &'a str,
    /// Refractive index.
    pub refractive_index: f32,
    /// Dispersion value.
    pub dispersion: f32,
    /// Birefringence value.
    pub birefringence: f32,
    /// Per-channel absorption coefficients.
    pub absorption_rgb: [f32; 3],
    /// Crystal system of the material.
    pub crystal_system: Option<&'a str>,
    /// Optical character of the material.
    pub optical_character: Option<&'a str>,
    /// Biaxial beta-alpha offset, if any.
    pub biaxial_delta_beta_alpha: Option<f32>,
    /// See `crate::model::material::CustomMaterialRow::per_axis_dispersion_json`'s doc
    /// comment. Borrowed (`&str`) for the same reason every other field here is, per
    /// this struct's own doc comment.
    pub per_axis_dispersion_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::specific_gravity`'s doc
    /// comment.
    pub specific_gravity: Option<f32>,
    /// Optional serialized `ColorRecipe` (as JSON) for physically based chromophore colors.
    pub color_recipe_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::dispersion_model_json`'s doc
    /// comment. `None` clears the column (the plain refractive-index path).
    pub dispersion_model_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::absorption_bands_json`'s doc
    /// comment. `None` clears the column (the legacy triple colours the material).
    pub absorption_bands_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::c_axis_tilt_deg`'s doc comment.
    /// `None` clears the column (the material's built-in axis).
    pub c_axis_tilt_deg: Option<f32>,
    /// See `crate::model::material::CustomMaterialRow::c_axis_azimuth_deg`'s doc comment.
    pub c_axis_azimuth_deg: Option<f32>,
    /// See `crate::model::material::CustomMaterialRow::c_axis_second_azimuth_deg`'s doc
    /// comment.
    pub c_axis_second_azimuth_deg: Option<f32>,
    /// See `crate::model::material::CustomMaterialRow::inclusion_families_json`'s doc comment.
    /// `None` clears the column (no inclusions).
    pub inclusion_families_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::structure_json`'s doc comment. `None`
    /// clears the column (no structure).
    pub structure_json: Option<&'a str>,
    /// See `crate::model::material::CustomMaterialRow::gem_data_json`'s doc comment. `None`
    /// clears the column (gem data not recorded).
    pub gem_data_json: Option<&'a str>,
}

impl Database {
    /// Makes a custom material's name unique with letter case ignored (see the module docs).
    ///
    /// An earlier build added a second row when a material was saved under a retyped name
    /// (`melon` over `Melon`). Of rows that differ only in letter case this keeps the one
    /// stored last (the highest `id`) and removes the others, then adds the unique index. The
    /// rows of the pattern, zoning and color-variant tables are keyed without regard to case,
    /// were shared by such rows, and stay.
    ///
    /// # Errors
    ///
    /// Returns an error if looking for the index, removing the rows or creating the index
    /// fails; nothing is committed in that case.
    pub(super) fn migrate_custom_material_name_nocase(&self) -> Result<()> {
        let present: bool = self
            .conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
                params![NAME_NOCASE_INDEX],
                |row| row.get(0),
            )
            .context("Failed to look for the custom-material name index")?;
        if present {
            return Ok(());
        }

        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the custom-material name migration")?;
        let removed = tx
            .execute(
                "DELETE FROM custom_gem_materials
                 WHERE id NOT IN (
                     SELECT MAX(id) FROM custom_gem_materials GROUP BY name COLLATE NOCASE
                 )",
                [],
            )
            .context("Failed to merge custom materials whose names differ only in letter case")?;
        tx.execute_batch(&format!(
            "CREATE UNIQUE INDEX {NAME_NOCASE_INDEX}
             ON custom_gem_materials (name COLLATE NOCASE);"
        ))
        .context("Failed to create the custom-material name index")?;
        tx.commit()
            .context("Failed to commit the custom-material name migration")?;
        if removed > 0 {
            warn!(
                "removed {removed} custom material row(s) whose name differed from another \
                 row's only in letter case; of each such group the row stored last was kept"
            );
        }
        Ok(())
    }

    /// Retrieves all user-defined custom gemstone materials
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or running the underlying `SELECT` query fails, or a step
    /// of it fails (busy, I/O, corruption): a shortened list is never returned as if it were
    /// the whole one. A row whose values cannot be decoded is skipped and logged at warn, so
    /// one damaged row does not hide the other materials.
    pub fn get_custom_materials(&self) -> Result<Vec<CustomMaterialRow>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {MATERIAL_COLUMNS} FROM custom_gem_materials ORDER BY name ASC"
        ))?;
        let rows = stmt.query_map([], material_of_row)?;
        let mut materials = Vec::new();
        for row in rows {
            match row {
                Ok(material) => materials.push(material),
                Err(err) if is_unreadable_row(&err) => {
                    warn!("a custom material row could not be decoded and is skipped: {err}");
                }
                Err(err) => return Err(err).context("Failed to read the custom materials"),
            }
        }
        Ok(materials)
    }

    /// The custom material called `name` (found with letter case ignored, see the module
    /// docs), or `None` when there is none. One row instead of the whole table.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails, or the row cannot be decoded.
    pub fn get_custom_material(&self, name: &str) -> Result<Option<CustomMaterialRow>> {
        self.conn
            .prepare_cached(&format!(
                "SELECT {MATERIAL_COLUMNS} FROM custom_gem_materials
                 WHERE name = ?1 COLLATE NOCASE ORDER BY id DESC LIMIT 1"
            ))
            .and_then(|mut stmt| stmt.query_row(params![name], material_of_row).optional())
            .with_context(|| format!("Failed to read the custom material '{name}'"))
    }

    /// Saves or updates a custom gemstone material.
    ///
    /// `crystal_system`/`optical_character` are a `pleochroma` enum variant name (e.g.
    /// `"Trigonal"`) or `None`; `biaxial_delta_beta_alpha` is `None` for every
    /// isotropic/uniaxial material; `per_axis_dispersion_json` is `None` unless
    /// the caller authored genuine per-axis dispersion data (and
    /// `inclusion_families_json`/`structure_json` unless it authored inclusions or a
    /// play-of-color structure, and `gem_data_json` unless it entered gem data). All of them round-trip
    /// through [`Self::get_custom_materials`] as the matching `Option` fields on
    /// `CustomMaterialRow` -- see that struct's doc comments for why plain text/`f32`/
    /// JSON rather than the `pleochroma` enums (this crate must not depend on `pleochroma`)
    /// and for what `None` means to a caller that does (fall back to whatever
    /// `GemMaterial::new_custom` infers).
    ///
    /// A material whose name equals `material.name` with letter case ignored is the same
    /// material: its row is rewritten and takes the spelling given here (see the module docs).
    /// Only a name no row has adds a row.
    ///
    /// The two statements run on the caller's transaction when it holds one
    /// (`save_custom_material_with_zoning`), else each on its own.
    ///
    /// # Errors
    ///
    /// Returns an error if the refractive index is not a finite number above zero, the
    /// dispersion is not a finite number of at least zero, or any other number of the material
    /// is not finite (a stored `NaN` would read back as a missing value, an infinity as an
    /// index no tracer can use); nothing is written then. Also returns an error if
    /// preparing or executing the update or the insert fails.
    pub fn save_custom_material(&self, material: &CustomMaterialParams<'_>) -> Result<()> {
        check_material_values(material)?;
        let refractive_index = f64::from(material.refractive_index);
        let dispersion = f64::from(material.dispersion);
        let birefringence = f64::from(material.birefringence);
        let [absorption_r, absorption_g, absorption_b] = material.absorption_rgb.map(f64::from);
        let biaxial_delta_beta_alpha = material.biaxial_delta_beta_alpha.map(f64::from);
        let specific_gravity = material.specific_gravity.map(f64::from);
        let c_axis_tilt_deg = material.c_axis_tilt_deg.map(f64::from);
        let c_axis_azimuth_deg = material.c_axis_azimuth_deg.map(f64::from);
        let c_axis_second_azimuth_deg = material.c_axis_second_azimuth_deg.map(f64::from);
        let values = params![
            material.name,
            refractive_index,
            dispersion,
            birefringence,
            absorption_r,
            absorption_g,
            absorption_b,
            material.crystal_system,
            material.optical_character,
            biaxial_delta_beta_alpha,
            material.per_axis_dispersion_json,
            specific_gravity,
            material.color_recipe_json,
            material.dispersion_model_json,
            material.absorption_bands_json,
            c_axis_tilt_deg,
            c_axis_azimuth_deg,
            c_axis_second_azimuth_deg,
            material.inclusion_families_json,
            material.structure_json,
            material.gem_data_json,
        ];

        let rewritten = self.conn.prepare(UPDATE_MATERIAL_SQL)?.execute(values)?;
        if rewritten == 0 {
            self.conn.prepare(INSERT_MATERIAL_SQL)?.execute(values)?;
        }
        Ok(())
    }

    /// Deletes a user-defined custom gemstone material, found by its name with letter case
    /// ignored (see the module docs).
    ///
    /// Returns how many rows were deleted: 0 when no material has that name.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing or executing the underlying `DELETE` statement
    /// fails. Deleting a `name` that doesn't exist is not an error -- it simply
    /// affects zero rows.
    pub fn delete_custom_material(&self, name: &str) -> Result<usize> {
        let mut stmt = self
            .conn
            .prepare("DELETE FROM custom_gem_materials WHERE name = ?1 COLLATE NOCASE")?;
        Ok(stmt.execute(params![name])?)
    }
}

/// Refuses the values of `material` that no stored material may hold: see
/// [`Database::save_custom_material`].
fn check_material_values(material: &CustomMaterialParams<'_>) -> Result<()> {
    let name = material.name;
    if !(material.refractive_index.is_finite() && material.refractive_index > 0.0) {
        anyhow::bail!(
            "the refractive index of '{name}' must be a finite number above zero, not {}",
            material.refractive_index
        );
    }
    if !(material.dispersion.is_finite() && material.dispersion >= 0.0) {
        anyhow::bail!(
            "the dispersion of '{name}' must be a finite number of at least zero, not {}",
            material.dispersion
        );
    }
    let others = [
        ("birefringence", Some(material.birefringence)),
        ("absorption (red)", Some(material.absorption_rgb[0])),
        ("absorption (green)", Some(material.absorption_rgb[1])),
        ("absorption (blue)", Some(material.absorption_rgb[2])),
        ("biaxial delta", material.biaxial_delta_beta_alpha),
        ("specific gravity", material.specific_gravity),
        ("crystal axis tilt", material.c_axis_tilt_deg),
        ("crystal axis azimuth", material.c_axis_azimuth_deg),
        (
            "second crystal axis azimuth",
            material.c_axis_second_azimuth_deg,
        ),
    ];
    for (what, value) in others {
        if let Some(value) = value
            && !value.is_finite()
        {
            anyhow::bail!("the {what} of '{name}' must be a finite number, not {value}");
        }
    }
    Ok(())
}
