//! Storage for the color variants a cutter saved for a material.
//!
//! A side table with the same rules as the ones in `pattern_store`: created by
//! `CREATE TABLE IF NOT EXISTS` in the same migrate step, no foreign keys (an older build never
//! reads or deletes it). The rows of a deleted custom material are removed by the caller with
//! [`Database::delete_color_variants_of_material`]; the start-up prune of the other side tables
//! does not touch this table, so no other code removes the rows of a deleted material. A
//! read-only database of a file this build has not opened answers "nothing stored".
//!
//! The one table, `material_color_variants`, is keyed by `key` (`user.<uuid>`) and holds the
//! material name, the label, the variant JSON, its format version and two UTC timestamps.
//!
//! The vault never parses the JSON: `pleochroma-cut` owns the format (a tensor of band rows and
//! its unit). A variant of a built-in material is stored too, under the built-in's name.
//!
//! The table is named `material_color_variants`, not `variants`: `design_variants` already holds
//! the design-history variants.

use super::{
    Database,
    preview_axis::{is_unreadable_row, tolerate_missing_table, u32_col},
    store_clock::NOW_UTC,
};
use crate::model::zoning::MaterialColorVariantRow;
use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};
use tracing::warn;

/// The index of the color variant table by material.
const COLOR_VARIANT_INDEX_SQL: &str = "
    CREATE INDEX IF NOT EXISTS material_color_variants_by_material
        ON material_color_variants(material_name);
";

/// The columns every reader selects, in the order [`color_variant_of`] reads them.
const COLUMNS: &str = "key, material_name, label, version, variant_json, created_utc, updated_utc";

/// Reads the [`COLUMNS`] of one row.
fn color_variant_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<MaterialColorVariantRow> {
    Ok(MaterialColorVariantRow {
        key: row.get(0)?,
        material_name: row.get(1)?,
        label: row.get(2)?,
        version: u32_col(row, 3)?,
        variant_json: row.get(4)?,
        created_utc: row.get(5)?,
        updated_utc: row.get(6)?,
    })
}

/// The variants of a material, and how many of its rows hold values that cannot be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ColorVariantListing {
    /// The readable rows, ordered by label (ASCII case-insensitive), then key.
    pub rows: Vec<MaterialColorVariantRow>,
    /// How many rows of the material hold a value of the wrong type or out of range.
    pub damaged: usize,
}

/// The color variant table seen through one connection or transaction.
#[derive(Debug, Clone, Copy)]
pub struct ColorVariantRows<'c>(&'c Connection);

impl<'c> ColorVariantRows<'c> {
    /// The name of the table.
    pub const NAME: &'static str = "material_color_variants";

    /// The `CREATE TABLE` statement of the table (text columns last, no BLOBs).
    pub const TABLE_SQL: &'static str = "
    CREATE TABLE IF NOT EXISTS material_color_variants (
        key TEXT PRIMARY KEY,
        material_name TEXT NOT NULL COLLATE NOCASE,
        label TEXT NOT NULL,
        version INTEGER NOT NULL,
        variant_json TEXT NOT NULL,
        created_utc TEXT NOT NULL,
        updated_utc TEXT NOT NULL
    )";

    /// The rows as `conn` sees them.
    #[must_use]
    pub const fn new(conn: &'c Connection) -> Self {
        Self(conn)
    }

    /// Stores (inserts or replaces) the variant `row.key`.
    ///
    /// A new row gets both timestamps set to now; replacing keeps `created_utc` and sets
    /// `updated_utc` to now (the timestamps of `row` itself are ignored).
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails (a read-only database refuses it).
    pub fn save(&self, row: &MaterialColorVariantRow) -> Result<()> {
        self.0
            .execute(
                &format!(
                    "INSERT INTO material_color_variants
                        (key, material_name, label, version, variant_json, created_utc, updated_utc)
                     VALUES (?1, ?2, ?3, ?4, ?5, {NOW_UTC}, {NOW_UTC})
                     ON CONFLICT(key) DO UPDATE SET
                        material_name = excluded.material_name,
                        label = excluded.label,
                        version = excluded.version,
                        variant_json = excluded.variant_json,
                        updated_utc = excluded.updated_utc"
                ),
                params![
                    row.key,
                    row.material_name,
                    row.label,
                    i64::from(row.version),
                    row.variant_json
                ],
            )
            .with_context(|| format!("Failed to store the color variant '{}'", row.key))?;
        Ok(())
    }

    /// Inserts `row` with its own two times, for a copy of a material.
    ///
    /// # Errors
    ///
    /// Returns an error if the key is taken or the `INSERT` fails.
    pub fn insert_as_is(&self, row: &MaterialColorVariantRow) -> Result<()> {
        self.0
            .execute(
                "INSERT INTO material_color_variants
                    (key, material_name, label, version, variant_json, created_utc, updated_utc)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    row.key,
                    row.material_name,
                    row.label,
                    i64::from(row.version),
                    row.variant_json,
                    row.created_utc,
                    row.updated_utc
                ],
            )
            .with_context(|| format!("Failed to store the color variant '{}'", row.key))?;
        Ok(())
    }

    /// Sets the label of variant `key`. Returns how many rows changed (`0` when the key does
    /// not exist).
    ///
    /// # Errors
    ///
    /// Returns an error if the update fails.
    pub fn rename(&self, key: &str, label: &str) -> Result<usize> {
        tolerate_missing_table(
            self.0.execute(
                &format!(
                    "UPDATE material_color_variants
                     SET label = ?2, updated_utc = {NOW_UTC} WHERE key = ?1"
                ),
                params![key, label],
            ),
            0,
        )
        .with_context(|| format!("Failed to rename the color variant '{key}'"))
    }

    /// Removes variant `key`. Returns how many rows were removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete(&self, key: &str) -> Result<usize> {
        tolerate_missing_table(
            self.0.execute(
                "DELETE FROM material_color_variants WHERE key = ?1",
                params![key],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the color variant '{key}'"))
    }

    /// Removes every variant of `material_name` (ASCII case-insensitive). Returns how many rows
    /// were removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_of_material(&self, material_name: &str) -> Result<usize> {
        tolerate_missing_table(
            self.0.execute(
                "DELETE FROM material_color_variants WHERE material_name = ?1 COLLATE NOCASE",
                params![material_name],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the color variants of '{material_name}'"))
    }

    /// The variant stored under `key`, or `None`.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored version is out of range.
    pub fn load(&self, key: &str) -> Result<Option<MaterialColorVariantRow>> {
        tolerate_missing_table(
            self.0
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM material_color_variants WHERE key = ?1"
                ))
                .and_then(|mut stmt| stmt.query_row(params![key], color_variant_of).optional()),
            None,
        )
        .with_context(|| format!("Failed to read the color variant '{key}'"))
    }

    /// The readable variants of `material_name` (ASCII case-insensitive), ordered by label
    /// (ASCII case-insensitive), then key, and the count of the rows that cannot be read.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails for another reason than a damaged value.
    pub fn listing(&self, material_name: &str) -> Result<ColorVariantListing> {
        tolerate_missing_table(
            self.0
                .prepare_cached(&format!(
                    "SELECT {COLUMNS} FROM material_color_variants
                     WHERE material_name = ?1 COLLATE NOCASE
                     ORDER BY label COLLATE NOCASE, key"
                ))
                .and_then(|mut stmt| {
                    let mut found = ColorVariantListing::default();
                    for row in stmt.query_map(params![material_name], color_variant_of)? {
                        match row {
                            Ok(row) => found.rows.push(row),
                            Err(error) if is_unreadable_row(&error) => {
                                warn!("A color variant of '{material_name}' is damaged: {error}");
                                found.damaged += 1;
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Ok(found)
                }),
            ColorVariantListing::default(),
        )
        .with_context(|| format!("Failed to read the color variants of '{material_name}'"))
    }

    /// Every variant of `material_name` (ASCII case-insensitive), ordered by label (ASCII
    /// case-insensitive), then key. Empty when nothing is stored.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a row of the material is damaged.
    pub fn of_material(&self, material_name: &str) -> Result<Vec<MaterialColorVariantRow>> {
        let found = self.listing(material_name)?;
        if found.damaged > 0 {
            return Err(anyhow!(
                "Failed to read the color variants of '{material_name}'"
            ));
        }
        Ok(found.rows)
    }
}

impl Database {
    /// The color variant table of this library.
    #[must_use]
    pub const fn color_variants(&self) -> ColorVariantRows<'_> {
        ColorVariantRows::new(&self.conn)
    }

    /// Creates the color variant table and its index when they are missing.
    ///
    /// Naturally idempotent; called by [`Database::new`].
    ///
    /// # Errors
    ///
    /// Returns an error if creating the table or the index fails.
    pub(in crate::db::sqlite) fn migrate_color_variant_tables(&self) -> Result<()> {
        self.conn
            .execute_batch(ColorVariantRows::TABLE_SQL)
            .and_then(|()| self.conn.execute_batch(COLOR_VARIANT_INDEX_SQL))
            .context("Failed to create the color variant table")
    }

    // ---- writers ------------------------------------------------------------------------

    /// Stores (inserts or replaces) the variant `row.key`.
    ///
    /// A new row gets both timestamps set to now; replacing keeps `created_utc` and sets
    /// `updated_utc` to now (the timestamps of `row` itself are ignored).
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails (a read-only database refuses it).
    pub fn save_color_variant(&self, row: &MaterialColorVariantRow) -> Result<()> {
        self.color_variants().save(row)
    }

    /// Sets the label of variant `key`. Returns how many rows changed (`0` when the key does
    /// not exist).
    ///
    /// # Errors
    ///
    /// Returns an error if the update fails.
    pub fn rename_color_variant_label(&self, key: &str, label: &str) -> Result<usize> {
        self.color_variants().rename(key, label)
    }

    /// Removes variant `key`. Returns how many rows were removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_color_variant(&self, key: &str) -> Result<usize> {
        self.color_variants().delete(key)
    }

    /// Removes every variant of `material_name` (ASCII case-insensitive). Returns how many rows
    /// were removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_color_variants_of_material(&self, material_name: &str) -> Result<usize> {
        self.color_variants().delete_of_material(material_name)
    }

    // ---- readers ------------------------------------------------------------------------

    /// The variant stored under `key`, or `None`.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored version is out of range.
    pub fn load_color_variant(&self, key: &str) -> Result<Option<MaterialColorVariantRow>> {
        self.color_variants().load(key)
    }

    /// Every variant of `material_name` (ASCII case-insensitive), ordered by label (ASCII
    /// case-insensitive), then key. Empty when nothing is stored.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored version is out of range.
    pub fn load_color_variants_of_material(
        &self,
        material_name: &str,
    ) -> Result<Vec<MaterialColorVariantRow>> {
        self.color_variants().of_material(material_name)
    }
}
