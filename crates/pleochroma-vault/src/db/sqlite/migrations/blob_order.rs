//! The migration that rebuilds the blob-heavy tables so every BLOB column sits last,
//! and the `PRAGMA table_info` probe it relies on.

use super::{
    super::{Database, base_schema::DIAGRAM_DETAILS_REORDERED_TABLE_SQL},
    schema::{
        TILT_FIGURE_MODEL_TRIGGER, TILT_FIGURE_MODEL_TRIGGER_SQL,
        diagram_tilt_curves_reordered_table_sql,
    },
    sql_identifier,
};
use crate::model::performance::{all_global_extreme_columns, global_extreme_column_name};
use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction};
use std::collections::HashSet;
use tracing::{debug, info, warn};

#[cfg(doc)]
use super::schema::diagram_tilt_curves_table_sql;

/// One row of `PRAGMA foreign_key_check`: the child table, the child row's rowid (`None` for a
/// `WITHOUT ROWID` table), the parent table, and the index of the violated constraint.
type ForeignKeyViolation = (String, Option<i64>, String, i64);

impl Database {
    /// Rebuilds `diagram_details` and `diagram_tilt_curves` so every BLOB column sits after
    /// every other column (see [`diagram_tilt_curves_table_sql`] and `DIAGRAM_DETAILS_TABLE_SQL`).
    /// SQLite reads a row's columns in storage order and must
    /// skip every earlier column's bytes, including a multi-KB image BLOB, to reach a later one.
    /// A text search over `diagram_details` was about 2.5x slower with the image blob early.
    ///
    /// SQLite has no `ALTER TABLE ... MODIFY COLUMN`/column-reorder statement, so this
    /// uses the standard rebuild procedure from SQLite's own documentation ("Making
    /// Other Kinds Of Table Schema Changes"): `PRAGMA foreign_keys = OFF` OUTSIDE any
    /// transaction (SQLite refuses to change this pragma mid-transaction), then inside
    /// ONE transaction: for each table that needs it, `CREATE TABLE
    /// <name>__reordered` with the final column order, `INSERT INTO ... (columns...)
    /// SELECT columns... FROM <name>` naming every column explicitly (so the OLD
    /// table's physical column order never matters), `DROP TABLE <name>`, and `ALTER
    /// TABLE <name>__reordered RENAME TO <name>` -- then one `PRAGMA foreign_key_check`
    /// before committing, and `PRAGMA foreign_keys = ON` restored afterward regardless
    /// of outcome.
    ///
    /// `foreign_keys = OFF` is not optional here: `diagram_details` is the `FOREIGN KEY` parent
    /// of `angle_settings` and `attached_files` (`ON DELETE CASCADE`). With `foreign_keys = ON`,
    /// the plain `DROP TABLE diagram_details` would delete every child row before the rebuilt
    /// table is filled. SQLite ignores the pragma inside a transaction without saying so, so the
    /// rebuild reads it back before its first `DROP`, and it compares the number of
    /// `angle_settings` and `attached_files` rows before and after (a closing
    /// `foreign_key_check` reports orphans, not rows that vanished).
    ///
    /// The closing `foreign_key_check` fails only for violations that were not there when the
    /// migration began: a library that already holds an orphan row (made by a tool that ran with
    /// foreign keys off) is migrated like any other, and the orphan stays as it was. A
    /// `diagram_details` with a column that this build's table definition does not have is not
    /// rebuilt (the rebuild would drop the column's data); the migration logs a warning and
    /// leaves that table as it is.
    ///
    /// Idempotent per table, detected from the column order (`PRAGMA table_info`) rather than a
    /// version flag: a table needs the rebuild when a BLOB column sits before any other column.
    /// `diagram_tilt_curves` is rebuilt too when it has no `figure_model` column (an `ALTER
    /// TABLE` could only append it behind the BLOBs); a stamp that is there is copied as it is
    /// and a row without one gets `NULL`. The indexes and triggers on that table are put back,
    /// and the trigger of [`TILT_FIGURE_MODEL_TRIGGER_SQL`] is installed here, on every library,
    /// in the same transaction as a rebuild.
    ///
    /// A fresh database already gets both tables in the final shape from
    /// `create_tables_if_not_exist`, so only the trigger is installed there.
    /// `diagram_previews` has no rebuild of its own here: every `diagram_previews` that could
    /// sit in the old order lacks `params_fingerprint` or the material provenance pair, and the
    /// migrations that add those (`migrate_diagram_previews_table`,
    /// `migrate_preview_material_provenance`) rebuild it into the final order.
    ///
    /// # Errors
    ///
    /// Returns an error if checking a table's column order, toggling `foreign_keys`,
    /// starting/committing the rebuild transaction, any `CREATE`/`INSERT`/`DROP`/
    /// `RENAME` statement, or the closing checks fails (a new `foreign_key_check` violation, or
    /// a child row that did not survive -- this function refuses to commit rather than silently
    /// losing it).
    pub(in crate::db::sqlite) fn migrate_blob_columns_last(&self) -> Result<()> {
        let details_needs_rebuild = Self::blobs_precede_other_columns(
            &self.conn,
            "diagram_details",
            &["diagram_image_data"],
        )? && Self::has_only_known_details_columns(&self.conn)?;
        let tilt_curves_needs_rebuild =
            !Self::column_exists(&self.conn, "diagram_tilt_curves", "figure_model")?
                || Self::blobs_precede_other_columns(
                    &self.conn,
                    "diagram_tilt_curves",
                    &["curves", "curve_image"],
                )?;

        if !details_needs_rebuild && !tilt_curves_needs_rebuild {
            debug!("Blob-columns-last migration already applied to every table; skipping.");
            return self.add_missing_tilt_figure_model_trigger();
        }

        info!("Rebuilding blob-heavy tables with blob columns last...");
        // Whatever violations the file already holds are not this migration's to refuse.
        let violations_before = Self::foreign_key_violations(&self.conn)?;
        // See this function's own doc comment: PRAGMA foreign_keys can only be toggled
        // outside a transaction, and must be OFF while diagram_details (the FK parent
        // of angle_settings/attached_files) is dropped and recreated below.
        self.conn
            .execute_batch("PRAGMA foreign_keys = OFF;")
            .context("Failed to disable foreign_keys for the blob-columns-last rebuild")?;

        let result = (|| -> Result<()> {
            let tx = self
                .conn
                .unchecked_transaction()
                .context("Failed to start the blob-columns-last rebuild transaction")?;
            let children_before = Self::child_row_counts(&tx)?;

            if details_needs_rebuild {
                Self::rebuild_diagram_details_blob_last(&tx)?;
            }
            if tilt_curves_needs_rebuild {
                Self::rebuild_diagram_tilt_curves_blob_last(&tx)?;
            }
            Self::install_tilt_figure_model_trigger(&tx)?;

            Self::check_no_new_foreign_key_violations(&tx, &violations_before)?;
            Self::require_same_child_row_counts(children_before, Self::child_row_counts(&tx)?)?;
            tx.commit()
                .context("Failed to commit the blob-columns-last rebuild transaction")?;
            Ok(())
        })();

        // Restored unconditionally, even on failure: leaving this connection running
        // with foreign-key enforcement off for the rest of its lifetime would be a far
        // worse outcome than this rebuild itself failing.
        self.conn
            .execute_batch("PRAGMA foreign_keys = ON;")
            .context("Failed to re-enable foreign_keys after the blob-columns-last rebuild")?;

        result?;
        info!("Blob-columns-last rebuild complete.");
        Ok(())
    }

    /// Whether the trigger of [`TILT_FIGURE_MODEL_TRIGGER_SQL`] is in the database.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    fn has_tilt_figure_model_trigger(conn: &Connection) -> Result<bool> {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'trigger' AND name = ?1)",
            [TILT_FIGURE_MODEL_TRIGGER],
            |row| row.get(0),
        )
        .context("Failed to look for the tilt-curve figure-model trigger")
    }

    /// Creates the trigger of [`TILT_FIGURE_MODEL_TRIGGER_SQL`] in the transaction of `conn`
    /// unless it is there.
    ///
    /// # Errors
    ///
    /// Returns an error if looking for it or creating it fails.
    fn install_tilt_figure_model_trigger(conn: &Connection) -> Result<()> {
        if !Self::has_tilt_figure_model_trigger(conn)? {
            conn.execute_batch(TILT_FIGURE_MODEL_TRIGGER_SQL)
                .context("Failed to create the tilt-curve figure-model trigger")?;
        }
        Ok(())
    }

    /// The trigger install of a library with no table to rebuild: a library that has the
    /// trigger is not written to.
    ///
    /// # Errors
    ///
    /// Returns an error if looking for it, creating it or committing fails.
    fn add_missing_tilt_figure_model_trigger(&self) -> Result<()> {
        if Self::has_tilt_figure_model_trigger(&self.conn)? {
            return Ok(());
        }
        // Looked for again inside the write transaction: another opener may have added it.
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the figure-model trigger transaction")?;
        Self::install_tilt_figure_model_trigger(&tx)?;
        tx.commit()
            .context("Failed to commit the figure-model trigger")
    }

    /// The `CREATE` texts of the indexes and triggers on `table`, which a `DROP TABLE` removes
    /// with it.
    ///
    /// # Errors
    ///
    /// Returns an error if the query fails.
    fn indexes_and_triggers_of(conn: &Connection, table: &str) -> Result<Vec<String>> {
        let mut stmt = conn
            .prepare(
                "SELECT sql FROM sqlite_master
                 WHERE tbl_name = ?1 AND type IN ('index', 'trigger') AND sql IS NOT NULL",
            )
            .context("Failed to prepare the index and trigger query")?;
        stmt.query_map([table], |row| row.get(0))
            .with_context(|| format!("Failed to read the indexes and triggers of {table}"))?
            .collect::<rusqlite::Result<Vec<String>>>()
            .with_context(|| format!("Failed to read an index or trigger of {table}"))
    }

    /// Whether some column of `table` that is not one of `blob_columns` sits AFTER the first of
    /// them in physical column order (`PRAGMA table_info`'s `cid`) -- true means the table is
    /// not in its final shape, with every BLOB behind every other column, and needs
    /// [`Self::migrate_blob_columns_last`] to rebuild it. A column added later by `ALTER TABLE
    /// ... ADD COLUMN` lands behind the BLOB and counts the same as a table that never had its
    /// BLOB moved. `false` covers both "already rebuilt" and "table doesn't exist yet" (a blob
    /// column missing) -- a fresh database's `create_tables_if_not_exist` already creates
    /// every one of these tables in the final shape, so there is nothing to rebuild until a
    /// real pre-fix database is opened.
    ///
    /// # Errors
    ///
    /// Returns an error if `table` is not a valid SQL identifier, or the underlying `PRAGMA
    /// table_info` query fails.
    fn blobs_precede_other_columns(
        conn: &Connection,
        table: &str,
        blob_columns: &[&str],
    ) -> Result<bool> {
        let table = sql_identifier(table)?;
        let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let mut rows = stmt.query([])?;
        let mut blobs_found = 0;
        let mut first_blob: Option<i64> = None;
        let mut last_other: Option<i64> = None;
        while let Some(row) = rows.next()? {
            let name: String = row.get("name")?;
            let cid: i64 = row.get("cid")?;
            if blob_columns.contains(&name.as_str()) {
                blobs_found += 1;
                first_blob = Some(first_blob.map_or(cid, |first| first.min(cid)));
            } else {
                last_other = Some(last_other.map_or(cid, |last| last.max(cid)));
            }
        }
        Ok(blobs_found == blob_columns.len()
            && matches!((first_blob, last_other), (Some(blob), Some(other)) if blob < other))
    }

    /// Whether every column of `diagram_details` in `conn` is one this build's table definition
    /// has. The rebuild copies only the columns of the definition, so a column it does not know
    /// (written by a build that is not this one) would be lost; a table that has one is left as
    /// it is, with a warning, and the rebuild is skipped.
    ///
    /// # Errors
    ///
    /// Returns an error if either column list cannot be read.
    fn has_only_known_details_columns(conn: &Connection) -> Result<bool> {
        let scratch = Connection::open_in_memory()
            .context("Failed to open a scratch database for the diagram_details definition")?;
        scratch
            .execute_batch(DIAGRAM_DETAILS_REORDERED_TABLE_SQL)
            .context("Failed to create the diagram_details definition in a scratch database")?;
        let known = Self::column_names(&scratch, "diagram_details__reordered")?;
        let unknown: Vec<String> = Self::column_names(conn, "diagram_details")?
            .into_iter()
            .filter(|column| !known.contains(column))
            .collect();
        if unknown.is_empty() {
            return Ok(true);
        }
        warn!(
            "diagram_details has columns this version does not know ({}); it is not rebuilt, so \
             that they are kept",
            unknown.join(", ")
        );
        Ok(false)
    }

    /// Every row `PRAGMA foreign_key_check` reports on `conn`, whichever way `foreign_keys` is
    /// set. Empty for a database whose references all hold.
    ///
    /// # Errors
    ///
    /// Returns an error if the `PRAGMA` fails to run or a row cannot be read.
    fn foreign_key_violations(conn: &Connection) -> Result<HashSet<ForeignKeyViolation>> {
        let mut stmt = conn
            .prepare("PRAGMA foreign_key_check;")
            .context("Failed to prepare PRAGMA foreign_key_check")?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .context("Failed to run PRAGMA foreign_key_check")?;
        rows.collect::<rusqlite::Result<HashSet<_>>>()
            .context("Failed to read a PRAGMA foreign_key_check row")
    }

    /// Fails unless `PRAGMA foreign_keys` reads `0` on the connection of `tx`. SQLite turns the
    /// pragma into a silent no-op inside a transaction, and a `DROP TABLE diagram_details`
    /// with the pragma on would cascade away every angle row and attachment.
    ///
    /// # Errors
    ///
    /// Returns an error if the pragma cannot be read or reads anything but `0`.
    fn require_foreign_keys_off(tx: &Transaction<'_>) -> Result<()> {
        let enabled: i64 = tx
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))
            .context("Failed to read PRAGMA foreign_keys")?;
        anyhow::ensure!(
            enabled == 0,
            "PRAGMA foreign_keys is still on: refusing to rebuild a parent table, which would \
             delete its child rows"
        );
        Ok(())
    }

    /// The number of `angle_settings` and `attached_files` rows, the children of
    /// `diagram_details`.
    ///
    /// # Errors
    ///
    /// Returns an error if either count fails.
    fn child_row_counts(tx: &Transaction<'_>) -> Result<(i64, i64)> {
        let count = |table: &str| -> Result<i64> {
            tx.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .with_context(|| format!("Failed to count the rows of {table}"))
        };
        Ok((count("angle_settings")?, count("attached_files")?))
    }

    /// Fails unless the child row counts (see [`Self::child_row_counts`]) taken after the rebuild
    /// equal those taken before it. A closing `foreign_key_check` reports orphans, not rows
    /// that vanished, so this is the check that refuses to commit a rebuild that lost children.
    ///
    /// # Errors
    ///
    /// Returns an error naming both counts when they differ.
    pub(in crate::db::sqlite) fn require_same_child_row_counts(
        before: (i64, i64),
        after: (i64, i64),
    ) -> Result<()> {
        anyhow::ensure!(
            after == before,
            "the blob-columns-last rebuild changed the child row counts \
             (angle_settings, attached_files) from {before:?} to {after:?} -- refusing to commit"
        );
        Ok(())
    }

    /// Rebuilds `diagram_details` with `diagram_image_data` moved to the last column --
    /// see [`Self::migrate_blob_columns_last`]'s doc comment for the rebuild procedure
    /// and why `foreign_keys` must already be `OFF` by the time this runs.
    ///
    /// # Errors
    ///
    /// Returns an error if any `CREATE`/`INSERT`/`DROP`/`RENAME` statement fails.
    pub(in crate::db::sqlite) fn rebuild_diagram_details_blob_last(
        tx: &Transaction<'_>,
    ) -> Result<()> {
        // `DROP TABLE` also drops the table's AUTOINCREMENT sequence; it is read first and
        // put back on the rebuilt table, so an id that was handed out and deleted before
        // the rebuild is never handed out again.
        let sequence: i64 = tx
            .query_row(
                "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'diagram_details'), 0)",
                [],
                |row| row.get(0),
            )
            .context("Failed to read the diagram_details AUTOINCREMENT sequence")?;
        // The parent table is dropped below; with `foreign_keys` on, that would delete every
        // angle row and attachment. The check is made here, right before the `DROP`, because
        // SQLite ignores the pragma inside a transaction without an error.
        Self::require_foreign_keys_off(tx)?;
        // Guards against a fossil staging table left behind by a previous run of this
        // migration that started but never finished (e.g. the process was killed
        // mid-rebuild) -- harmless on the far more common case where it never existed.
        tx.execute_batch("DROP TABLE IF EXISTS diagram_details__reordered;")
            .context("Failed to clear a stale diagram_details__reordered")?;
        tx.execute_batch(DIAGRAM_DETAILS_REORDERED_TABLE_SQL)
            .context("Failed to create diagram_details__reordered")?;

        // The columns the old table has, in the staging table's order: the column list is
        // the table definition's own, so it cannot drift from it, and the old table's
        // physical order never matters.
        let old_columns = Self::column_names(tx, "diagram_details")?;
        let column_list = Self::column_names(tx, "diagram_details__reordered")?
            .into_iter()
            .filter(|column| old_columns.contains(column))
            .map(|column| sql_identifier(&column).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        tx.execute_batch(&format!(
            "INSERT INTO diagram_details__reordered ({column_list})
             SELECT {column_list} FROM diagram_details;
             DROP TABLE diagram_details;
             ALTER TABLE diagram_details__reordered RENAME TO diagram_details;"
        ))
        .context("Failed to rebuild diagram_details with diagram_image_data last")?;
        // The copy of the rows seeds the new sequence with their largest id (or leaves no
        // row at all when the table was empty); the old sequence wins when it was higher.
        tx.execute(
            "INSERT INTO sqlite_sequence (name, seq)
             SELECT 'diagram_details', ?1
             WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'diagram_details')",
            [sequence],
        )
        .context("Failed to seed the diagram_details AUTOINCREMENT sequence")?;
        tx.execute(
            "UPDATE sqlite_sequence SET seq = MAX(seq, ?1) WHERE name = 'diagram_details'",
            [sequence],
        )
        .context("Failed to restore the diagram_details AUTOINCREMENT sequence")?;
        Ok(())
    }

    /// Rebuilds `diagram_tilt_curves` with `generated_at`, `params_fingerprint`, `figure_model`
    /// and the 6 derived `perf_*` columns before the `curves`/`curve_image` blobs, and puts its
    /// indexes and triggers back -- see
    /// [`Self::migrate_blob_columns_last`]'s doc comment for the rebuild procedure. The
    /// column list is built from [`all_global_extreme_columns`]/
    /// [`global_extreme_column_name`], the same single source of truth
    /// [`diagram_tilt_curves_table_sql`] uses, so it can never drift from the table
    /// this rebuilds.
    ///
    /// # Errors
    ///
    /// Returns an error if any `CREATE`/`INSERT`/`DROP`/`RENAME` statement fails.
    fn rebuild_diagram_tilt_curves_blob_last(tx: &Transaction<'_>) -> Result<()> {
        let dependents = Self::indexes_and_triggers_of(tx, "diagram_tilt_curves")?;
        // Read inside the transaction. A stamp that is there is copied as it is; a row without
        // one is of an older model, and nothing is inferred from its values or its time.
        let stamp = if Self::column_exists(tx, "diagram_tilt_curves", "figure_model")? {
            "figure_model"
        } else {
            "NULL"
        };
        tx.execute_batch("DROP TABLE IF EXISTS diagram_tilt_curves__reordered;")
            .context("Failed to clear a stale diagram_tilt_curves__reordered")?;
        tx.execute_batch(&diagram_tilt_curves_reordered_table_sql())
            .context("Failed to create diagram_tilt_curves__reordered")?;

        let mut columns = vec![
            "entry_id".to_string(),
            "generated_at".to_string(),
            "params_fingerprint".to_string(),
        ];
        for (metric, extreme) in all_global_extreme_columns() {
            columns.push(global_extreme_column_name(metric, extreme));
        }
        columns.push("curves".to_string());
        columns.push("curve_image".to_string());
        let column_list = columns.join(", ");

        tx.execute_batch(&format!(
            "INSERT INTO diagram_tilt_curves__reordered ({column_list}, figure_model)
             SELECT {column_list}, {stamp} FROM diagram_tilt_curves;
             DROP TABLE diagram_tilt_curves;
             ALTER TABLE diagram_tilt_curves__reordered RENAME TO diagram_tilt_curves;"
        ))
        .context("Failed to rebuild diagram_tilt_curves with blob columns last")?;
        for sql in dependents {
            tx.execute_batch(&sql)
                .context("Failed to put back an index or trigger of diagram_tilt_curves")?;
        }
        Ok(())
    }

    /// Runs `PRAGMA foreign_key_check` and turns the first violation that is not in `before`
    /// (the violations the file held when the migration began) into an error -- the guard
    /// that makes [`Self::migrate_blob_columns_last`]'s rebuild refuse to commit if it made
    /// a child row lose its parent, instead of silently persisting a broken database.
    ///
    /// # Errors
    ///
    /// Returns an error if the `PRAGMA` itself fails to run, or if it reports a violation
    /// that is not in `before`.
    fn check_no_new_foreign_key_violations(
        tx: &Transaction<'_>,
        before: &HashSet<ForeignKeyViolation>,
    ) -> Result<()> {
        let after = Self::foreign_key_violations(tx)?;
        if let Some((table, rowid, parent, _)) = after.difference(before).next() {
            anyhow::bail!(
                "PRAGMA foreign_key_check found a violation after the blob-columns-last \
                 rebuild: table {table} row {rowid:?} references missing {parent} row -- \
                 refusing to commit"
            );
        }
        Ok(())
    }
}
