//! The storage API of the color variants a cutter saved for a material ("My Variants").
//!
//! Every function takes the vault [`Database`] (callers hold the `Mutex` guard) and returns an
//! `anyhow::Result`; "nothing stored" is an empty collection or `false`, never an error, and a
//! stored row that cannot be used is an `Err` with a sentence the UI can show.
//!
//! # What is stored
//!
//! One `material_color_variants` row per variant: the key (`user.<uuid v4>`), the material name,
//! the label, the format version and `variant_json`, the JSON of the private `StoredVariant`:
//!
//! ```json
//! { "unit": "per_mm", "reference_path_mm": 7.0,
//!   "absorption": { "o_ray": [...], "e_ray": [...], "pleochroic": true } }
//! ```
//!
//! The tensor is [`VariantTensorRows`] (explicit band shape per row, exact round trip).
//! `reference_path_mm` is the stone width in millimetres the numbers are calibrated for, never a
//! light path: every swatch of a saved variant is evaluated at
//! `variants::face_up_swatch_path(unit, reference_path_mm)`. Built-in variants live in the shipped
//! data file and are never stored here; a variant read from the vault always has
//! [`VariantProvenance::User`].
//!
//! A label is unique per material (ASCII case ignored): saving or renaming to a label another
//! saved variant of the same material already has is refused with a sentence.
//!
//! # Function index
//!
//! | area | functions |
//! |---|---|
//! | read | [`user_color_variants`], [`load_user_color_variant`], [`decode_color_variant`] |
//! | write | [`save_user_color_variant`], [`delete_user_color_variant`] |
//!
//! Every write goes through one function: one checked transaction of the library file, or the
//! only connection of an in-memory library.

use anyhow::{Context, Result, anyhow, bail};
use pleochroma::render_setup::find_material;
use pleochroma::optics::{
    absorption::AbsorptionTensor,
    materials::{
        AbsorptionUnit, GemMaterial,
        variants::{
            ColorVariant, MATERIAL_DEFAULT_LABEL, MAX_VARIANT_BANDS, VariantProvenance,
            VariantTensorRows, built_in_variants,
        },
    },
};
use pleochroma_editor::material::BODY_COLOR_CUSTOM_LABEL;
use pleochroma_vault::{
    db::sqlite::{ColorVariantRows, Database},
    model::{material::material_name_key, zoning::MaterialColorVariantRow},
};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex, PoisonError},
};
use tracing::warn;

use super::crystal_optics::gem_material_from_row;
use crate::gui::{
    editor::fresh_design_uuid,
    vault_write::{VaultWriter, check_table},
};

mod saved_lists;

#[cfg(feature = "ui-harness")]
pub use saved_lists::saved_variant_reads;
#[cfg(test)]
pub(in crate::gui) use saved_lists::{hold_saved_variants, no_list_is_held};
pub use saved_lists::{SavedVariants, saved_variants};
pub(in crate::gui) use saved_lists::{on_saved_variants_change, saved_variants_changed};

/// The format version of `variant_json` this build writes and reads. A stored row with a newer
/// version is refused with a sentence ([`decode_color_variant`]).
pub const COLOR_VARIANT_FORMAT_VERSION: u32 = 1;

/// The key prefix of a saved variant (`user.<uuid v4>`).
pub const USER_KEY_PREFIX: &str = "user.";

/// The sentence for a variant that is saved without a name.
pub const BLANK_NAME: &str = "Give the variant a name before saving it";

/// The unit of a stored variant, as the JSON spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredUnit {
    /// [`AbsorptionUnit::PerMm`].
    PerMm,
    /// [`AbsorptionUnit::ModelUnit`].
    ModelUnit,
}

impl StoredUnit {
    /// The stored spelling of a unit.
    const fn of(unit: AbsorptionUnit) -> Self {
        match unit {
            AbsorptionUnit::PerMm => Self::PerMm,
            AbsorptionUnit::ModelUnit => Self::ModelUnit,
        }
    }

    /// The unit this spelling stands for.
    const fn unit(self) -> AbsorptionUnit {
        match self {
            Self::PerMm => AbsorptionUnit::PerMm,
            Self::ModelUnit => AbsorptionUnit::ModelUnit,
        }
    }
}

/// The JSON document of `variant_json` (format version 1).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredVariant {
    /// What the tensor's numbers are measured per.
    unit: StoredUnit,
    /// The stone width the tensor is calibrated for, millimetres (a width, never a light path).
    reference_path_mm: f32,
    /// The per-axis tensor as explicit band rows.
    absorption: VariantTensorRows,
}

/// A fresh key for a saved variant: `user.<uuid v4>` (the id is the design identity's
/// `fresh_design_uuid`: unique, not unguessable).
pub(super) fn fresh_key() -> String {
    format!("{USER_KEY_PREFIX}{}", fresh_design_uuid())
}

/// The material named `name` (ASCII case ignored): a custom material of the vault first, else a
/// built-in. `None` when the name is unknown.
///
/// # Errors
///
/// The vault read fails.
fn host_material(db: &Database, name: &str) -> Result<Option<GemMaterial>> {
    let row = db
        .get_custom_material(name)
        .context("The custom materials could not be read")?;
    if let Some(row) = row {
        return Ok(Some(gem_material_from_row(&row)));
    }
    Ok(find_material(&[], name).cloned())
}

/// Whether every number of the tensor and the reference path is finite (JSON cannot hold a
/// NaN or an infinity, so a variant with one is never stored, whether or not its material is
/// known).
fn all_finite(variant: &ColorVariant) -> bool {
    let tensor: &AbsorptionTensor = &variant.absorption;
    let sets = [
        Some(&tensor.o_ray),
        Some(&tensor.e_ray),
        tensor.beta_ray.as_ref(),
    ];
    variant.reference_path_mm.is_finite()
        && sets.into_iter().flatten().flatten().all(|band| {
            band.center_nm.is_finite() && band.width_nm.is_finite() && band.peak.is_finite()
        })
}

/// The `variant_json` text of a variant (format version [`COLOR_VARIANT_FORMAT_VERSION`]).
fn encode_variant(variant: &ColorVariant) -> Result<String> {
    let stored = StoredVariant {
        unit: StoredUnit::of(variant.unit),
        reference_path_mm: variant.reference_path_mm,
        absorption: VariantTensorRows::from_tensor(&variant.absorption),
    };
    serde_json::to_string(&stored).context("The variant could not be written as text")
}

/// The variant a vault row holds, with [`VariantProvenance::User`].
///
/// # Errors
///
/// The sentence to show the cutter: the row was written by a newer version of the program, or its
/// text does not parse.
pub fn decode_color_variant(row: &MaterialColorVariantRow) -> Result<ColorVariant> {
    if row.version == 0 {
        bail!(
            "The saved variant '{}' has an unsupported format version",
            row.label
        );
    }
    if row.version > COLOR_VARIANT_FORMAT_VERSION {
        bail!(
            "The variant '{}' was saved by a newer version of the program and cannot be used here",
            row.label
        );
    }
    let stored: StoredVariant = serde_json::from_str(&row.variant_json)
        .with_context(|| format!("The saved variant '{}' cannot be read", row.label))?;
    if !super::custom_materials::known_material_keys(
        &row.variant_json,
        &serde_json::to_string(&stored)?,
    ) {
        bail!(
            "The saved variant '{}' contains data this version cannot edit",
            row.label
        );
    }
    // The renderer's material buffer holds `MAX_VARIANT_BANDS` per ray and drops the rest, so a
    // longer (hand-edited) row would render differently on the CPU and the GPU.
    let rows = &stored.absorption;
    let longest = [Some(&rows.o_ray), Some(&rows.e_ray), rows.beta_ray.as_ref()]
        .into_iter()
        .flatten()
        .map(Vec::len)
        .max()
        .unwrap_or(0);
    if longest > MAX_VARIANT_BANDS {
        bail!(
            "The saved variant '{}' has {longest} bands in one direction, at most {MAX_VARIANT_BANDS} are allowed",
            row.label
        );
    }
    let variant = ColorVariant {
        key: row.key.clone(),
        label: row.label.clone(),
        material: row.material_name.clone(),
        absorption: stored.absorption.to_tensor(),
        unit: stored.unit.unit(),
        reference_path_mm: stored.reference_path_mm,
        provenance: VariantProvenance::User,
    };
    if !all_finite(&variant) || variant.reference_path_mm <= 0.0 {
        bail!("The saved variant '{}' has invalid color data", row.label);
    }
    Ok(variant)
}

/// The color variants saved for `material_name` (ASCII case ignored), ordered by label.
///
/// A row that cannot be used (written by a newer version, or damaged, also with a value out of
/// range) is left out and logged, so one bad row does not hide the others;
/// [`load_user_color_variant`] reports it with its sentence.
///
/// # Errors
///
/// The vault read fails.
pub fn user_color_variants(db: &Database, material_name: &str) -> Result<Vec<ColorVariant>> {
    let rows = db.color_variants().listing(material_name)?.rows;
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let host = resolved_host(db, material_name)?;
    Ok(rows
        .iter()
        .filter_map(|row| match decode_checked(row, &host) {
            Ok(variant) => Some(variant),
            Err(error) => {
                warn!("Color variant '{}' is not listed: {error:#}", row.key);
                None
            }
        })
        .collect())
}

/// The saved variant stored under `key`, or `None` when there is none.
///
/// # Errors
///
/// The vault read fails, or the row cannot be used ([`decode_color_variant`]).
pub fn load_user_color_variant(db: &Database, key: &str) -> Result<Option<ColorVariant>> {
    let Some(row) = db.load_color_variant(key)? else {
        return Ok(None);
    };
    let host = resolved_host(db, &row.material_name)?;
    decode_checked(&row, &host).map(Some)
}

fn resolved_host(db: &Database, name: &str) -> Result<GemMaterial> {
    host_material(db, name)?.with_context(|| format!("The material '{name}' is not available"))
}

fn validate_variant(variant: &ColorVariant, host: &GemMaterial) -> Result<()> {
    variant.validate_for(host).map_err(|error| {
        anyhow!(
            "The variant '{}' does not fit {}: {error}",
            variant.label,
            host.name
        )
    })
}

pub(super) fn decode_checked(
    row: &MaterialColorVariantRow,
    host: &GemMaterial,
) -> Result<ColorVariant> {
    let variant = decode_color_variant(row)?;
    validate_variant(&variant, host)?;
    Ok(variant)
}

/// Saves `variant` for its material and returns the key it is stored under.
///
/// An empty `variant.key` gets a new key `user.<uuid v4>`; a key that is already stored is
/// replaced (an edit). Its `provenance` is ignored: what the vault holds is always a user
/// variant. The vault keeps the label as given after trimming.
///
/// When the material is known (a custom material of the vault, else a built-in) the variant is
/// checked with [`ColorVariant::validate_for`] first, against the saved form (rank rule of a
/// user variant), and the problem is returned as the error sentence. A label that another saved
/// variant of the same material already has (ASCII case ignored) is refused; saving a variant
/// again under its own key and label is an edit and passes.
///
/// # Errors
///
/// The sentence to show the cutter: a blank label or material, a key that does not start with
/// `user.`, a number that is not finite, a `VariantProblem` for the material, a label the
/// material already lists, or a vault failure.
pub fn save_user_color_variant(db: &Database, variant: &ColorVariant) -> Result<String> {
    let label = variant.label.trim();
    if label.is_empty() {
        bail!(BLANK_NAME);
    }
    let material = variant.material.trim();
    if material.is_empty() {
        bail!("A variant needs a material to belong to");
    }
    if !variant.key.is_empty() && !variant.key.starts_with(USER_KEY_PREFIX) {
        bail!(
            "'{}' is not the key of a saved variant (it must start with '{USER_KEY_PREFIX}')",
            variant.key
        );
    }
    if !all_finite(variant) {
        bail!("The variant '{label}' has a value that is not a number");
    }
    let saved = ColorVariant {
        provenance: VariantProvenance::User,
        ..variant.clone()
    };
    let key = if variant.key.is_empty() {
        fresh_key()
    } else {
        variant.key.clone()
    };
    let row = MaterialColorVariantRow {
        key: key.clone(),
        material_name: material.to_string(),
        label: label.to_string(),
        version: COLOR_VARIANT_FORMAT_VERSION,
        variant_json: encode_variant(&saved)?,
        created_utc: String::new(),
        updated_utc: String::new(),
    };
    on_table(db, |rows| {
        check_variant_for_save(db, rows, &row)?;
        rows.save(&row)
    })?;
    forget_last_read(material);
    Ok(key)
}

/// Runs `edit` on the color variant table: in one checked transaction of the library file, or
/// directly for an in-memory library, whose only connection is `db`.
///
/// `edit` checks first and writes last: an in-memory library has no transaction to roll back.
fn on_table<T>(db: &Database, edit: impl FnOnce(ColorVariantRows<'_>) -> Result<T>) -> Result<T> {
    if db.path().is_none() {
        return edit(db.color_variants());
    }
    VaultWriter::bind(db)?.write(db, |conn| {
        check_table(conn, ColorVariantRows::NAME, ColorVariantRows::TABLE_SQL)?;
        edit(ColorVariantRows::new(conn))
    })
}

fn check_variant_for_save(
    db: &Database,
    rows: ColorVariantRows<'_>,
    row: &MaterialColorVariantRow,
) -> Result<()> {
    let host = resolved_host(db, &row.material_name)?;
    decode_checked(row, &host)?;
    refuse_duplicate_label(rows, &row.material_name, &row.label, &row.key)?;
    if let Some(old) = rows.load(&row.key)? {
        if !old.material_name.eq_ignore_ascii_case(&row.material_name) {
            bail!("This saved variant belongs to a different material");
        }
        decode_checked(&old, &host)?;
    }
    Ok(())
}

/// Refuses `label` when another saved variant of `material` (any key but `own_key`) already has
/// it, ASCII case ignored: two rows of one list must not read the same.
fn refuse_duplicate_label(
    rows: ColorVariantRows<'_>,
    material: &str,
    label: &str,
    own_key: &str,
) -> Result<()> {
    refuse_action_label(material, label)?;
    // A damaged row has no name that could be compared; it keeps its place in the table.
    let taken = rows
        .listing(material)?
        .rows
        .iter()
        .any(|row| row.key != own_key && row.label.trim().eq_ignore_ascii_case(label));
    if taken {
        bail!("A variant named '{label}' already exists for {material}. Choose another name");
    }
    Ok(())
}

fn refuse_action_label(material: &str, label: &str) -> Result<()> {
    const LEGACY_CUSTOM_LABEL: &str = "Custom\u{2026}";
    let reserved = [MATERIAL_DEFAULT_LABEL, BODY_COLOR_CUSTOM_LABEL, LEGACY_CUSTOM_LABEL]
        .iter()
        .any(|reserved| reserved.eq_ignore_ascii_case(label))
        || label
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Legacy:"))
        || built_in_variants(material)
            .iter()
            .any(|variant| variant.label.eq_ignore_ascii_case(label));
    if reserved {
        bail!("'{label}' is already used by the color picker. Choose another name");
    }
    Ok(())
}

/// Renames the saved variant `key` to `label` (trimmed), as the section does.
///
/// # Errors
///
/// The sentence to show the cutter: a blank label, no saved variant of that key, a label another
/// saved variant of the same material already has, or a vault failure.
#[cfg(test)]
pub fn rename_user_color_variant(db: &Database, key: &str, label: &str) -> Result<()> {
    if label.trim().is_empty() {
        bail!("Give the variant a name");
    }
    let Some(row) = db.load_color_variant(key)? else {
        bail!("The saved variant '{key}' no longer exists");
    };
    if !edit_user_color_variant_if_current(db, &row, VariantEdit::Rename(label))? {
        bail!("The saved variant '{key}' no longer exists");
    }
    Ok(())
}

/// Deletes the saved variant `key`. Returns whether a variant was removed (`false`: there was
/// none).
///
/// A design that picked the variant keeps its own snapshot of the tensor and is not affected.
///
/// # Errors
///
/// The vault write fails.
pub fn delete_user_color_variant(db: &Database, key: &str) -> Result<bool> {
    let (material, removed) = on_table(db, |rows| {
        let material = rows.load(key)?.map(|row| row.material_name);
        Ok((material, rows.delete(key)? > 0))
    })?;
    if let Some(material) = material.filter(|_| removed) {
        forget_last_read(&material);
    }
    Ok(removed)
}

/// A delayed action on one saved revision.
#[derive(Clone, Copy)]
pub(super) enum VariantEdit<'a> {
    Rename(&'a str),
    Delete,
}

/// Compares the complete stored row with `expected` and writes a delayed action, in one library
/// write. A missing or changed row returns false without modifying the library.
///
/// A rename needs a row this version can read, not one that fits its material.
pub(super) fn edit_user_color_variant_if_current(
    db: &Database,
    expected: &MaterialColorVariantRow,
    edit: VariantEdit<'_>,
) -> Result<bool> {
    let changed = on_table(db, |rows| {
        if rows.load(&expected.key)?.as_ref() != Some(expected) {
            return Ok(false);
        }
        match edit {
            VariantEdit::Rename(label) => {
                let label = label.trim();
                if label.is_empty() {
                    bail!("Give the variant a name");
                }
                refuse_duplicate_label(rows, &expected.material_name, label, &expected.key)?;
                decode_color_variant(expected)?;
                rows.rename(&expected.key, label)?;
            }
            VariantEdit::Delete => {
                rows.delete(&expected.key)?;
            }
        }
        Ok(true)
    })?;
    if changed {
        forget_last_read(&expected.material_name);
    }
    Ok(changed)
}

/// Removes every saved variant of `material_name` (a deleted custom material). Returns how many
/// were removed; nothing stored is a no-op that succeeds.
///
/// # Errors
///
/// The vault write fails.
#[cfg(test)]
pub fn remove_color_variants(db: &Database, material_name: &str) -> Result<usize> {
    let removed = db.delete_color_variants_of_material(material_name);
    forget_last_read(material_name);
    removed
}

/// How often the variants of each material were written in this process.
static WRITES: LazyLock<Mutex<HashMap<String, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The write count of `material_name`; 0 for a material that was never written.
fn write_count(material_name: &str) -> u64 {
    WRITES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&material_name_key(material_name.trim()))
        .copied()
        .unwrap_or(0)
}

/// Counts a write to the variants of `material_name`, so a window reads them again.
pub(super) fn forget_last_read(material_name: &str) {
    *WRITES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(material_name_key(material_name.trim()))
        .or_insert(0) += 1;
}

/// The note of an estimated built-in variant: `"Estimated: <first source line>"`, so a tooltip or
/// list names where the numbers come from and says they are not a fit to a measured spectrum.
/// `None` for a measured built-in, a material's own color and a saved variant. (The combo's
/// tooltip builds the same text in `pleochroma_editor::material::color_entry`.)
#[must_use]
pub fn estimated_note(provenance: &VariantProvenance) -> Option<String> {
    let VariantProvenance::BuiltIn {
        sources,
        estimated: true,
        ..
    } = provenance
    else {
        return None;
    };
    let first = sources
        .iter()
        .flat_map(|source| source.lines())
        .map(str::trim)
        .find(|line| !line.is_empty());
    Some(first.map_or_else(
        || "Estimated: no published spectrum.".to_owned(),
        |line| format!("Estimated: {line}"),
    ))
}

/// `base` made unique among `taken` labels (ASCII case ignored): `base`, then `base 2`, `base 3`.
#[must_use]
pub fn unique_label(base: &str, taken: &[String]) -> String {
    let base = base.trim();
    let is_taken = |label: &str| taken.iter().any(|t| t.trim().eq_ignore_ascii_case(label));
    if !is_taken(base) {
        return base.to_owned();
    }
    // `taken.len() + 1` numbered candidates cannot all be taken: the search is bounded.
    (2..=taken.len() + 2)
        .map(|n| format!("{base} {n}"))
        .find(|label| !is_taken(label))
        .unwrap_or_else(|| base.to_owned())
}

/// The name the "Save as Variant" field starts with: the coarse color family of the first
/// direction (`"Blue"`), made unique among the labels the material already lists.
#[must_use]
pub fn suggested_label(families: &[&str], taken: &[String]) -> String {
    let base = families.first().copied().unwrap_or("Custom");
    unique_label(base, taken)
}

// Saved variants are never pruned at startup: one whose material is unknown is kept, so a
// built-in renamed or removed in a later version never takes a cutter's saved colors with it.
// A deleted custom material removes its variants explicitly (`delete_with_draft`, called by
// `apply_custom_material_delete`, deletes them in the same transaction).

#[cfg(test)]
mod tests;
