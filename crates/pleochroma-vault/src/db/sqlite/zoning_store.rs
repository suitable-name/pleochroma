//! Storage for rough colour and colour zoning.
//!
//! Five side tables and the `Database` methods that read and write them.
//!
//! # Why side tables
//!
//! Same pattern as `diagram_planner_exclusions`: the saved-plan rows, the material rows and the
//! render-job rows keep their exact columns and bytes, so an older build opens the same
//! file, shows the same plans, materials and jobs, and never reads, writes or deletes anything
//! here. The tables are created by `CREATE TABLE IF NOT EXISTS` in [`Database::new`], and no
//! schema-version constant moves.
//!
//! # No foreign keys, on purpose
//!
//! A foreign key with `ON DELETE CASCADE` would let an older build (which does not know these
//! tables) delete rows here as a side effect of deleting a plan, a material or a job, with
//! `PRAGMA foreign_keys = ON`. The rows are therefore plain keyed rows, and this build removes
//! the ones whose owner is gone with [`Database::prune_zoning_orphans`]. Plan ids and job ids are
//! `AUTOINCREMENT` and never reused, so an orphan of those cannot be mistaken for a new owner's
//! row. A material's zones are keyed by its NAME, which a later material can reuse: the app
//! removes a material with [`Database::delete_custom_material_with_zoning`] and saves one
//! without zones with [`Database::save_custom_material_without_zoning`], so no zones outlive
//! their material or reach a new one of the same name.
//!
//! # Transactions
//!
//! The writers that touch more than one table open their own transaction on the connection
//! ([`rusqlite::Connection::unchecked_transaction`]). They fail with SQLite's "cannot start a
//! transaction within a transaction" when the caller already holds one on this connection.
//!
//! # Read-only databases
//!
//! A database opened with [`Database::open_read_only`] runs no migration. Every reader here
//! answers "nothing stored" when the tables do not exist (a file this build has not opened
//! yet); every writer fails with SQLite's own read-only error, like any other write. The deletes
//! and the prune answer "nothing removed" (`Ok(0)`) when their table does not exist, instead of
//! failing with "no such table".
//!
//! # Tables
//!
//! | table | key | content |
//! |---|---|---|
//! | `rough_colour` | `plan_id` | zoned absorption JSON, fit report JSON, format version, time |
//! | `rough_colour_photo` | `(plan_id, view, kind)` | working-resolution image bytes (BLOB last) |
//! | `stone_pose_choice` | `(plan_id, layout_index, stone_index)` | pose index |
//! | `material_zoning` | `material_name` | zoned absorption JSON, relative flag, version |
//! | `render_job_zoning` | `job_id` | zoned absorption JSON, format version |
//!
//! `material_zoning` is keyed by the custom material's NAME, the key the material table itself is
//! unique on (`custom_gem_materials.name`), and `stone_pose_choice` carries a `layout_index`
//! because a saved plan holds up to ten result layouts.

use super::{
    Database,
    preview_axis::{tolerate_missing_table, u32_col},
};
use crate::model::zoning::{MaterialZoningRow, RoughColourPhotoRow, RoughColourRow};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeSet;

mod plan_images;

/// The full `CREATE TABLE IF NOT EXISTS` text of the five zoning side tables.
///
/// BLOB and other large columns are declared last, per the house convention (see
/// `migrate_blob_columns_last`): a new table created in this order needs no staging rebuild.
pub(in crate::db::sqlite) const ZONING_TABLES_SQL: &str = "
    CREATE TABLE IF NOT EXISTS rough_colour (
        plan_id INTEGER PRIMARY KEY,
        version INTEGER NOT NULL,
        created INTEGER NOT NULL,
        zoned_json TEXT NOT NULL,
        fit_json TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS rough_colour_photo (
        plan_id INTEGER NOT NULL,
        view INTEGER NOT NULL,
        kind TEXT NOT NULL,
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        encoding TEXT NOT NULL,
        data_blob BLOB NOT NULL,
        PRIMARY KEY (plan_id, view, kind)
    );

    CREATE TABLE IF NOT EXISTS stone_pose_choice (
        plan_id INTEGER NOT NULL,
        layout_index INTEGER NOT NULL,
        stone_index INTEGER NOT NULL,
        pose INTEGER NOT NULL,
        PRIMARY KEY (plan_id, layout_index, stone_index)
    );

    CREATE TABLE IF NOT EXISTS material_zoning (
        material_name TEXT PRIMARY KEY COLLATE NOCASE,
        relative_to_stone INTEGER NOT NULL DEFAULT 0,
        version INTEGER NOT NULL,
        zoned_json TEXT NOT NULL
    );

    CREATE TABLE IF NOT EXISTS render_job_zoning (
        job_id INTEGER PRIMARY KEY,
        version INTEGER NOT NULL DEFAULT 1,
        zoned_json TEXT NOT NULL
    );
";

/// `ALTER TABLE` that adds the format `version` to a `render_job_zoning` table that lacks it
/// (`CREATE TABLE IF NOT EXISTS` does not change an existing table). Existing rows count as
/// version 1.
const RENDER_JOB_VERSION_COLUMN_SQL: &str =
    "ALTER TABLE render_job_zoning ADD COLUMN version INTEGER NOT NULL DEFAULT 1";

/// The most bytes of one JSON text (`zoned_json`, `fit_json`) a rough color row may hold: the
/// limit the reader of those texts applies (16 MiB).
const MAX_ROUGH_COLOUR_JSON_BYTES: usize = 16 * 1024 * 1024;

/// The most bytes one cached working-resolution photo may hold (64 MiB).
const MAX_ROUGH_COLOUR_PHOTO_BYTES: usize = 64 * 1024 * 1024;

/// Collects the rows of a listing, leaving out (and logging) a row whose number is out of range
/// and failing on any other error.
///
/// One row with an impossible `version`, `view`, `width` or `pose` is a damaged file, not a
/// reason to lose the whole listing; the search of the tilt curves treats a damaged row the same
/// way.
fn collect_skipping_damaged<T>(
    rows: impl Iterator<Item = rusqlite::Result<T>>,
    what: &str,
) -> rusqlite::Result<Vec<T>> {
    let mut kept = Vec::new();
    for row in rows {
        match row {
            Ok(row) => kept.push(row),
            Err(rusqlite::Error::IntegralValueOutOfRange(column, value)) => {
                tracing::warn!(
                    "skipping a row of the {what} whose column {column} holds {value}, which is \
                     out of range; the library file may be damaged"
                );
            }
            Err(other) => return Err(other),
        }
    }
    Ok(kept)
}

/// Refuses `text` longer than [`MAX_ROUGH_COLOUR_JSON_BYTES`].
fn check_json_size(text: &str, what: &str, plan_id: i64) -> Result<()> {
    anyhow::ensure!(
        text.len() <= MAX_ROUGH_COLOUR_JSON_BYTES,
        "The {what} of plan {plan_id} is {} bytes; at most {MAX_ROUGH_COLOUR_JSON_BYTES} are stored",
        text.len()
    );
    Ok(())
}

impl Database {
    /// Creates the zoning side tables when they are missing.
    ///
    /// Naturally idempotent; called by [`Database::new`].
    ///
    /// # Errors
    ///
    /// Returns an error if creating a table fails.
    pub(in crate::db::sqlite) fn migrate_zoning_tables(&self) -> Result<()> {
        self.conn
            .execute_batch(ZONING_TABLES_SQL)
            .context("Failed to create the zoning side tables")?;
        if !Self::column_exists(&self.conn, "render_job_zoning", "version")?
            && let Err(error) = self.conn.execute(RENDER_JOB_VERSION_COLUMN_SQL, [])
        {
            // A second process opening the same old file at the same moment may have added the
            // column between the check and this statement: that is the state wanted.
            if !error.to_string().contains("duplicate column name") {
                return Err(error).context("Failed to add the version column to render_job_zoning");
            }
        }
        self.migrate_stone_choice_columns()?;
        Ok(())
    }

    // ---- rough_colour -------------------------------------------------------------------

    /// Stores (inserts or replaces) the rough colour of plan `row.plan_id`, with no cached
    /// photos.
    ///
    /// The photos of an earlier colour were made for that colour, so they go with it: this is
    /// [`Self::replace_rough_colour`] with an empty photo list. Pose choices are not touched.
    ///
    /// # Errors
    ///
    /// Returns an error if a text of `row` is longer than 16 MiB, or the write fails (a
    /// read-only database, or no zoning tables), or the caller already holds a transaction on
    /// this connection.
    pub fn save_rough_colour(&self, row: &RoughColourRow) -> Result<()> {
        self.replace_rough_colour(row, &[])
    }

    /// Replaces the rough colour of plan `row.plan_id` AND its cached photos in one transaction.
    ///
    /// The colour row is upserted, every photo row the plan had is deleted, and `photos` are
    /// inserted. Either all of it happens or none of it: a failure midway (a damaged blob, a full
    /// disk) leaves the previous colour with its previous photos, never a new colour with a mix
    /// of old and new views. Views the plan had before and `photos` omits are gone afterwards.
    /// Pose choices are not touched.
    ///
    /// # Errors
    ///
    /// Returns an error if a photo belongs to another plan than `row`, if a JSON text of `row`
    /// is longer than 16 MiB or a photo longer than 64 MiB, if the caller already holds a
    /// transaction on this connection, or if any statement fails (the transaction is then
    /// rolled back).
    pub fn replace_rough_colour(
        &self,
        row: &RoughColourRow,
        photos: &[RoughColourPhotoRow],
    ) -> Result<()> {
        if let Some(stray) = photos.iter().find(|photo| photo.plan_id != row.plan_id) {
            anyhow::bail!(
                "A photo of plan {} cannot be stored with the color of plan {}",
                stray.plan_id,
                row.plan_id
            );
        }
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the rough color replacement")?;
        upsert_rough_colour(&transaction, row)?;
        transaction
            .execute(
                "DELETE FROM rough_colour_photo WHERE plan_id = ?1",
                params![row.plan_id],
            )
            .with_context(|| format!("Failed to clear the old images of plan {}", row.plan_id))?;
        for photo in photos {
            upsert_photo(&transaction, photo)?;
        }
        transaction
            .commit()
            .context("Failed to commit the rough color replacement")
    }

    /// The rough colour of plan `plan_id`, or `None` when it has none (or the tables do not
    /// exist).
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored version is out of range.
    pub fn load_rough_colour(&self, plan_id: i64) -> Result<Option<RoughColourRow>> {
        tolerate_missing_table(
            self.conn
                .query_row(
                    "SELECT version, created, zoned_json, fit_json
                     FROM rough_colour WHERE plan_id = ?1",
                    params![plan_id],
                    |row| {
                        Ok(RoughColourRow {
                            plan_id,
                            version: u32_col(row, 0)?,
                            created: row.get(1)?,
                            zoned_json: row.get(2)?,
                            fit_json: row.get(3)?,
                        })
                    },
                )
                .optional(),
            None,
        )
        .with_context(|| format!("Failed to read the rough color of plan {plan_id}"))
    }

    /// The rough colour of plan `plan_id` without its fit report (`fit_json` is empty), for a
    /// caller that needs the zones only: the fit report is large and is not read.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or a stored version is out of range.
    pub fn load_rough_colour_zones(&self, plan_id: i64) -> Result<Option<RoughColourRow>> {
        tolerate_missing_table(
            self.conn
                .query_row(
                    "SELECT version, created, zoned_json FROM rough_colour WHERE plan_id = ?1",
                    params![plan_id],
                    |row| {
                        Ok(RoughColourRow {
                            plan_id,
                            version: u32_col(row, 0)?,
                            created: row.get(1)?,
                            zoned_json: row.get(2)?,
                            fit_json: String::new(),
                        })
                    },
                )
                .optional(),
            None,
        )
        .with_context(|| format!("Failed to read the rough color zones of plan {plan_id}"))
    }

    /// The ids of every plan that has a rough colour, ascending.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn rough_colour_plan_ids(&self) -> Result<BTreeSet<i64>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached("SELECT plan_id FROM rough_colour ORDER BY plan_id")
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get::<_, i64>(0))?
                        .collect::<rusqlite::Result<BTreeSet<i64>>>()
                }),
            BTreeSet::new(),
        )
        .context("Failed to read the rough color listing")
    }

    /// Removes everything stored for plan `plan_id`.
    ///
    /// That is its colour, its photos and its pose choices, in one transaction. Removing a plan
    /// that has none is a no-op that succeeds.
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails or the caller already holds a transaction on this
    /// connection.
    pub fn delete_rough_colour(&self, plan_id: i64) -> Result<()> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the rough color delete")?;
        for table in ["rough_colour", "rough_colour_photo", "stone_pose_choice"] {
            tolerate_missing_table(
                transaction.execute(
                    &format!("DELETE FROM {table} WHERE plan_id = ?1"),
                    params![plan_id],
                ),
                0,
            )
            .with_context(|| format!("Failed to delete plan {plan_id} from {table}"))?;
        }
        transaction
            .commit()
            .context("Failed to commit the rough color delete")
    }

    // The photos of a plan (`rough_colour_photo`) and its stone pose choices
    // (`stone_pose_choice`) are in `plan_images`.

    // ---- material_zoning ----------------------------------------------------------------

    /// Stores (inserts or replaces) the zones of custom material `row.material_name`.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails.
    pub fn save_material_zoning(&self, row: &MaterialZoningRow) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO material_zoning (material_name, relative_to_stone, version, zoned_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(material_name) DO UPDATE SET
                    relative_to_stone = excluded.relative_to_stone,
                    version = excluded.version,
                    zoned_json = excluded.zoned_json",
                params![
                    row.material_name,
                    i64::from(row.relative_to_stone),
                    i64::from(row.version),
                    row.zoned_json
                ],
            )
            .with_context(|| format!("Failed to store the zones of '{}'", row.material_name))?;
        Ok(())
    }

    /// Stores custom material `material` and its zones `zoning` in ONE transaction: either both
    /// rows are written (replacing existing ones) or neither is, so a failing zoning write never
    /// leaves a plain material row behind.
    ///
    /// `zoning.material_name` must equal `material.name`.
    ///
    /// # Errors
    ///
    /// Returns an error if the names differ, or if either write or the commit fails, or the
    /// caller already holds a transaction on this connection; the transaction is then rolled
    /// back and the vault is unchanged.
    pub fn save_custom_material_with_zoning(
        &self,
        material: &super::CustomMaterialParams<'_>,
        zoning: &MaterialZoningRow,
    ) -> Result<()> {
        if material.name != zoning.material_name {
            anyhow::bail!(
                "The zones of '{}' cannot be stored with the material '{}'",
                zoning.material_name,
                material.name
            );
        }
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the material and zones write")?;
        self.save_custom_material(material)?;
        self.save_material_zoning(zoning)?;
        transaction
            .commit()
            .context("Failed to commit the material and zones write")
    }

    /// Stores custom material `material` as a plain, unzoned material in ONE transaction: any
    /// zones a material of that name (in any letter case) left behind are removed with it, so a
    /// new plain material never renders with the zones of an earlier one.
    ///
    /// The mirror image of [`Self::save_custom_material_with_zoning`].
    ///
    /// # Errors
    ///
    /// Returns an error if either write or the commit fails, or the caller already holds a
    /// transaction on this connection; the transaction is then rolled back and the vault is
    /// unchanged.
    pub fn save_custom_material_without_zoning(
        &self,
        material: &super::CustomMaterialParams<'_>,
    ) -> Result<()> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the material write")?;
        self.save_custom_material(material)?;
        self.delete_material_zoning(material.name)?;
        transaction
            .commit()
            .context("Failed to commit the material write")
    }

    /// Removes custom material `name` (ASCII case-insensitive) AND its zones in ONE
    /// transaction, so the zones are not left for a later material of the same name. Returns how
    /// many material rows were removed (`0` for a name that does not exist, which is not an
    /// error).
    ///
    /// # Errors
    ///
    /// Returns an error if either delete or the commit fails, or the caller already holds a
    /// transaction on this connection; the transaction is then rolled back and the vault is
    /// unchanged.
    pub fn delete_custom_material_with_zoning(&self, name: &str) -> Result<usize> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the material delete")?;
        let removed = self.delete_custom_material(name)?;
        self.delete_material_zoning(name)?;
        transaction
            .commit()
            .context("Failed to commit the material delete")?;
        Ok(removed)
    }

    /// The zones of custom material `material_name` (compared ASCII case-insensitively, like
    /// the material lookup), or `None`.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn load_material_zoning(&self, material_name: &str) -> Result<Option<MaterialZoningRow>> {
        tolerate_missing_table(
            self.conn
                .query_row(
                    "SELECT material_name, relative_to_stone, version, zoned_json
                     FROM material_zoning WHERE material_name = ?1 COLLATE NOCASE",
                    params![material_name],
                    material_zoning_of,
                )
                .optional(),
            None,
        )
        .with_context(|| format!("Failed to read the zones of '{material_name}'"))
    }

    /// Every custom material that has zones, ordered by name. A row whose stored version is out
    /// of range is left out and logged.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn all_material_zonings(&self) -> Result<Vec<MaterialZoningRow>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(
                    "SELECT material_name, relative_to_stone, version, zoned_json
                     FROM material_zoning ORDER BY material_name",
                )
                .and_then(|mut stmt| {
                    let rows = stmt.query_map([], material_zoning_of)?;
                    collect_skipping_damaged(rows, "material zoning listing")
                }),
            Vec::new(),
        )
        .context("Failed to read the material zoning listing")
    }

    /// Removes the zones of `material_name` (ASCII case-insensitive).
    ///
    /// A material without zones is a no-op that succeeds. Returns how many rows were removed.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_material_zoning(&self, material_name: &str) -> Result<usize> {
        tolerate_missing_table(
            self.conn.execute(
                "DELETE FROM material_zoning WHERE material_name = ?1 COLLATE NOCASE",
                params![material_name],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the zones of '{material_name}'"))
    }

    // ---- render_job_zoning --------------------------------------------------------------

    /// Stores (inserts or replaces) the zones of queued render job `job_id`, tagged with the
    /// zoning format `version` they were written in.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails.
    pub fn save_render_job_zoning(
        &self,
        job_id: i64,
        version: u32,
        zoned_json: &str,
    ) -> Result<()> {
        self.conn
            .execute(
                "INSERT INTO render_job_zoning (job_id, version, zoned_json) VALUES (?1, ?2, ?3)
                 ON CONFLICT(job_id) DO UPDATE SET
                    version = excluded.version,
                    zoned_json = excluded.zoned_json",
                params![job_id, i64::from(version), zoned_json],
            )
            .with_context(|| format!("Failed to store the zones of render job {job_id}"))?;
        Ok(())
    }

    /// The `(format version, zones JSON)` of render job `job_id`, or `None`.
    ///
    /// A read-only database whose table lacks the `version` column reads every row as version 1.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails or the stored version is out of range.
    pub fn load_render_job_zoning(&self, job_id: i64) -> Result<Option<(u32, String)>> {
        let read = |sql: &str| {
            self.conn
                .query_row(sql, params![job_id], |row| {
                    Ok((u32_col(row, 0)?, row.get::<_, String>(1)?))
                })
                .optional()
        };
        // The query runs directly, with no look at the table's columns first: a table without
        // `version` fails to prepare, and the second form reads its rows as version 1. A table
        // that does not exist fails with "no such table", which reads as nothing stored.
        let found =
            match read("SELECT version, zoned_json FROM render_job_zoning WHERE job_id = ?1") {
                Err(error) if error.to_string().contains("no such column") => {
                    read("SELECT 1, zoned_json FROM render_job_zoning WHERE job_id = ?1")
                }
                other => other,
            };
        tolerate_missing_table(found, None)
            .with_context(|| format!("Failed to read the zones of render job {job_id}"))
    }

    /// Removes the zones of render job `job_id`.
    ///
    /// # Errors
    ///
    /// Returns an error if the `DELETE` fails.
    pub fn delete_render_job_zoning(&self, job_id: i64) -> Result<usize> {
        tolerate_missing_table(
            self.conn.execute(
                "DELETE FROM render_job_zoning WHERE job_id = ?1",
                params![job_id],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the zones of render job {job_id}"))
    }

    // ---- housekeeping -------------------------------------------------------------------

    /// Removes the rows whose owner no longer exists.
    ///
    /// That is the colour, photos and pose choices of a deleted saved plan, the zones of a
    /// deleted custom material, and the zones of a deleted render job. Returns how many rows
    /// were removed.
    ///
    /// Needed because these tables carry no foreign keys (see the module doc).
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails (nothing is then removed: the five deletes run in
    /// one transaction). A table that does not exist (a file this build has not opened) is
    /// skipped.
    pub fn prune_zoning_orphans(&self) -> Result<usize> {
        let statements = [
            (
                "rough_colour",
                "DELETE FROM rough_colour
                 WHERE plan_id NOT IN (SELECT plan_id FROM saved_rough_plans)",
            ),
            (
                "rough_colour_photo",
                "DELETE FROM rough_colour_photo
                 WHERE plan_id NOT IN (SELECT plan_id FROM saved_rough_plans)",
            ),
            (
                "stone_pose_choice",
                "DELETE FROM stone_pose_choice
                 WHERE plan_id NOT IN (SELECT plan_id FROM saved_rough_plans)",
            ),
            (
                "material_zoning",
                "DELETE FROM material_zoning
                 WHERE material_name NOT IN (SELECT name FROM custom_gem_materials)",
            ),
            (
                "render_job_zoning",
                "DELETE FROM render_job_zoning
                 WHERE job_id NOT IN (SELECT job_id FROM render_jobs)",
            ),
        ];
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the zoning prune")?;
        let mut removed = 0;
        for (table, statement) in statements {
            removed += tolerate_missing_table(transaction.execute(statement, []), 0)
                .with_context(|| format!("Failed to prune {table}"))?;
        }
        removed += Self::prune_pattern_orphans(&transaction)?;
        transaction
            .commit()
            .context("Failed to commit the zoning prune")?;
        Ok(removed)
    }
}

/// The upsert behind [`Database::save_rough_colour`] and [`Database::replace_rough_colour`].
fn upsert_rough_colour(conn: &rusqlite::Connection, row: &RoughColourRow) -> Result<()> {
    check_json_size(&row.zoned_json, "zones", row.plan_id)?;
    check_json_size(&row.fit_json, "fit report", row.plan_id)?;
    conn.execute(
        "INSERT INTO rough_colour (plan_id, version, created, zoned_json, fit_json)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(plan_id) DO UPDATE SET
            version = excluded.version,
            created = excluded.created,
            zoned_json = excluded.zoned_json,
            fit_json = excluded.fit_json",
        params![
            row.plan_id,
            i64::from(row.version),
            row.created,
            row.zoned_json,
            row.fit_json
        ],
    )
    .with_context(|| format!("Failed to store the rough color of plan {}", row.plan_id))?;
    Ok(())
}

/// The upsert behind [`Database::replace_rough_colour`] and the single-photo writer of the tests.
fn upsert_photo(conn: &rusqlite::Connection, row: &RoughColourPhotoRow) -> Result<()> {
    anyhow::ensure!(
        row.data.len() <= MAX_ROUGH_COLOUR_PHOTO_BYTES,
        "The {} image of view {} of plan {} is {} bytes; at most {MAX_ROUGH_COLOUR_PHOTO_BYTES} \
         are stored",
        row.kind,
        row.view,
        row.plan_id,
        row.data.len()
    );
    conn.execute(
        "INSERT INTO rough_colour_photo
            (plan_id, view, kind, width, height, encoding, data_blob)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(plan_id, view, kind) DO UPDATE SET
            width = excluded.width,
            height = excluded.height,
            encoding = excluded.encoding,
            data_blob = excluded.data_blob",
        params![
            row.plan_id,
            i64::from(row.view),
            row.kind,
            i64::from(row.width),
            i64::from(row.height),
            row.encoding,
            row.data
        ],
    )
    .with_context(|| {
        format!(
            "Failed to store the {} image of view {} of plan {}",
            row.kind, row.view, row.plan_id
        )
    })?;
    Ok(())
}

/// Reads `material_name, relative_to_stone, version, zoned_json`.
fn material_zoning_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<MaterialZoningRow> {
    let relative: i64 = row.get(1)?;
    Ok(MaterialZoningRow {
        material_name: row.get(0)?,
        relative_to_stone: relative != 0,
        version: u32_col(row, 2)?,
        zoned_json: row.get(3)?,
    })
}
