//! Storage for rough color and color zoning.
//!
//! Six side tables and the `Database` methods that read and write them.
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
//! deletes a material's zones in the same revision-guarded transaction that deletes the
//! material, and a save writes (or clears) the zones next to the material row, so no zones
//! outlive their material or reach a new one of the same name (`custom_materials::save` in
//! `pleochroma-cut`).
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
//! | `best_color_plan` | `plan_id` | the plan's Stone Orientation is Best Color |
//! | `material_zoning` | `material_name` | zoned absorption JSON, relative flag, version, `adopted` mark (Use Color made it) |
//! | `render_job_zoning` | `job_id` | zoned absorption JSON, format version |
//!
//! `render_job_zoning` holds rows that older builds wrote. This build reads and deletes them and
//! writes none.
//!
//! `material_zoning` is keyed by the custom material's NAME, the key the material table itself is
//! unique on (`custom_gem_materials.name`), and `stone_pose_choice` carries a `layout_index`
//! because a saved plan holds up to ten result layouts.

use super::{
    Database,
    preview_axis::{collect_skipping_damaged, tolerate_missing_table, u32_col},
};
use crate::model::zoning::{MaterialZoningRow, RoughColourPhotoRow, RoughColourRow};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

mod guarded;
mod guarded_material;
mod plan_images;

/// The full `CREATE TABLE IF NOT EXISTS` text of the six zoning side tables.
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

    CREATE TABLE IF NOT EXISTS best_color_plan (plan_id INTEGER PRIMARY KEY);

    CREATE TABLE IF NOT EXISTS material_zoning (
        material_name TEXT PRIMARY KEY COLLATE NOCASE,
        relative_to_stone INTEGER NOT NULL DEFAULT 0,
        version INTEGER NOT NULL,
        zoned_json TEXT NOT NULL,
        adopted INTEGER NOT NULL DEFAULT 0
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

/// `ALTER TABLE` that adds the provenance mark `adopted` to a `material_zoning` table that lacks
/// it. Existing rows count as not adopted (0): a library from before the mark loads, and none of
/// its materials is ever taken for one that Use Color made.
const MATERIAL_ADOPTED_COLUMN_SQL: &str =
    "ALTER TABLE material_zoning ADD COLUMN adopted INTEGER NOT NULL DEFAULT 0";

/// The most bytes of one JSON text (`zoned_json`, `fit_json`) a rough color row may hold: the
/// limit the reader of those texts applies (16 MiB).
const MAX_ROUGH_COLOUR_JSON_BYTES: usize = 16 * 1024 * 1024;

/// The most bytes one cached working-resolution photo may hold (64 MiB).
const MAX_ROUGH_COLOUR_PHOTO_BYTES: usize = 64 * 1024 * 1024;

/// Refuses `text` longer than [`MAX_ROUGH_COLOUR_JSON_BYTES`].
fn check_json_size(text: &str, what: &str, plan_id: i64) -> Result<()> {
    anyhow::ensure!(
        text.len() <= MAX_ROUGH_COLOUR_JSON_BYTES,
        "The {what} of plan {plan_id} is {} bytes; at most {} are stored",
        text.len(),
        MAX_ROUGH_COLOUR_JSON_BYTES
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
        if !Self::column_exists(&self.conn, "render_job_zoning", "version")? {
            add_render_job_version_column(&self.conn)?;
        }
        if !Self::column_exists(&self.conn, "material_zoning", "adopted")? {
            add_material_adopted_column(&self.conn)?;
        }
        self.migrate_stone_choice_columns()?;
        Ok(())
    }

    // ---- rough color --------------------------------------------------------------------

    /// The rough color of plan `plan_id`, or `None` when it has none (or the tables do not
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

    /// The rough color of plan `plan_id` without its fit report (`fit_json` is empty), for a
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
        self.bump_materials_revision();
        Ok(())
    }

    /// Whether the zones of `material_name` were written by Use Color (the provenance mark). A
    /// material without zones, and any row of a file from before the mark, is not adopted.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    pub fn material_zoning_adopted(&self, material_name: &str) -> Result<bool> {
        let marked = self
            .conn
            .query_row(
                "SELECT adopted FROM material_zoning WHERE material_name = ?1 COLLATE NOCASE",
                params![material_name],
                |row| row.get::<_, i64>(0),
            )
            .optional();
        let marked = match marked {
            // A read-only file an older build wrote has no such column yet: nothing is adopted.
            // SQLite knows the offset of a missing column in the statement, so
            // rusqlite reports it as an input error with that message, not a plain failure.
            Err(
                rusqlite::Error::SqliteFailure(_, Some(message))
                | rusqlite::Error::SqlInputError { msg: message, .. },
            ) if message.starts_with("no such column: adopted") => Ok(None),
            other => tolerate_missing_table(other, None),
        };
        Ok(marked
            .with_context(|| format!("Failed to read the provenance of '{material_name}'"))?
            .is_some_and(|value| value != 0))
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
        let removed = tolerate_missing_table(
            self.conn.execute(
                "DELETE FROM material_zoning WHERE material_name = ?1 COLLATE NOCASE",
                params![material_name],
            ),
            0,
        )
        .with_context(|| format!("Failed to delete the zones of '{material_name}'"))?;
        if removed > 0 {
            self.bump_materials_revision();
        }
        Ok(removed)
    }

    // ---- render_job_zoning --------------------------------------------------------------

    /// Stores (inserts or replaces) the zones of queued render job `job_id`, tagged with the
    /// zoning format `version` they were written in.
    ///
    /// A test fixture: it creates the rows an older build wrote, which the job queue still
    /// reads. No application build has it, because a job file now carries its own zones.
    ///
    /// # Errors
    ///
    /// Returns an error if the upsert fails.
    #[cfg(any(test, feature = "test-legacy-rows"))]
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
        // The query runs directly, with no look at the table's columns first. Only when it
        // fails is the table's layout asked (a schema read, never the wording of the
        // error): a table without `version` is read in the second form, which reads its rows as
        // version 1, and any other failure stays what it is. A table that does not exist fails
        // with "no such table", which reads as nothing stored.
        let found =
            match read("SELECT version, zoned_json FROM render_job_zoning WHERE job_id = ?1") {
                Err(_) if self.render_job_zoning_lacks_version() => {
                    read("SELECT 1, zoned_json FROM render_job_zoning WHERE job_id = ?1")
                }
                other => other,
            };
        tolerate_missing_table(found, None)
            .with_context(|| format!("Failed to read the zones of render job {job_id}"))
    }

    /// Whether `render_job_zoning` exists with its job and zones columns but without `version`:
    /// the layout an older build wrote. Read from the schema; a table that does not exist, or a
    /// schema that cannot be read, is not that layout.
    fn render_job_zoning_lacks_version(&self) -> bool {
        Self::column_names(&self.conn, "render_job_zoning").is_ok_and(|columns| {
            let has = |name: &str| columns.iter().any(|column| column == name);
            has("job_id") && has("zoned_json") && !has("version")
        })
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
    /// That is the color, photos, pose choices and stone orientation of a deleted saved plan,
    /// the zones of a deleted custom material, and the zones of a deleted render job. Returns
    /// how many rows were removed.
    ///
    /// Needed because these tables carry no foreign keys (see the module doc).
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails (nothing is then removed: the six deletes run in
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
                "best_color_plan",
                "DELETE FROM best_color_plan
                 WHERE plan_id NOT IN (SELECT plan_id FROM saved_rough_plans)",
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
        removed += Self::prune_material_orphans(&transaction)?;
        transaction
            .commit()
            .context("Failed to commit the zoning prune")?;
        Ok(removed)
    }
}

/// Adds the `version` column to `render_job_zoning`, reading "duplicate column name" as done.
///
/// A second process opening the same old file at the same moment may have added the column
/// between the caller's check and this statement: that is the state wanted, not a failure.
pub(in crate::db::sqlite) fn add_render_job_version_column(
    conn: &rusqlite::Connection,
) -> Result<()> {
    if let Err(error) = conn.execute(RENDER_JOB_VERSION_COLUMN_SQL, [])
        && !error.to_string().contains("duplicate column name")
    {
        return Err(error).context("Failed to add the version column to render_job_zoning");
    }
    Ok(())
}

/// Adds the `adopted` column to `material_zoning`, reading "duplicate column name" as done (a
/// second process may have added it between the caller's check and this statement).
pub(in crate::db::sqlite) fn add_material_adopted_column(
    conn: &rusqlite::Connection,
) -> Result<()> {
    if let Err(error) = conn.execute(MATERIAL_ADOPTED_COLUMN_SQL, [])
        && !error.to_string().contains("duplicate column name")
    {
        return Err(error).context("Failed to add the adopted column to material_zoning");
    }
    Ok(())
}

/// The upsert behind [`Database::replace_rough_colour_if_unchanged`].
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

/// The photo upsert behind [`Database::replace_rough_colour_if_unchanged`].
fn upsert_photo(conn: &rusqlite::Connection, row: &RoughColourPhotoRow) -> Result<()> {
    anyhow::ensure!(
        row.data.len() <= MAX_ROUGH_COLOUR_PHOTO_BYTES,
        "The {} image of view {} of plan {} is {} bytes; at most {} are stored",
        row.kind,
        row.view,
        row.plan_id,
        row.data.len(),
        MAX_ROUGH_COLOUR_PHOTO_BYTES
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
