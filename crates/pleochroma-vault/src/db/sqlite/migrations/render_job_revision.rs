//! The migrations that give a `render_jobs` table from before edit revisions its `revision`
//! column, and that keep that column in front of the large `snapshot` column.

use super::{super::Database, schema::RENDER_JOBS_TABLE_SQL, sql_identifier};
use anyhow::{Context, Result};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use tracing::{info, warn};

/// The table a rebuild of `render_jobs` moves the old rows out of.
const OLD_RENDER_JOBS_TABLE: &str = "render_jobs__old";

impl Database {
    /// Adds `render_jobs.revision` (`INTEGER NOT NULL DEFAULT 0`) to a table that predates it.
    ///
    /// The column counts the edits of a job: a writer that read a row compares it before it
    /// writes, so the second of two edits seeded from the same row is told apart from the first.
    /// `0` is the right value for every existing job: none has been edited since the count began.
    ///
    /// Idempotent: gated on whether the column exists, and a no-op when the table does not exist
    /// yet (`migrate_render_jobs_table` creates it with the column). `ALTER TABLE ... ADD
    /// COLUMN` appends the column after `snapshot`; [`Self::move_render_job_revision_before_snapshot`]
    /// then rebuilds the table so a list, which reads `revision`, does not have to walk the
    /// snapshot's overflow pages.
    ///
    /// # Errors
    ///
    /// Returns an error if probing the column or adding it fails.
    pub(in crate::db::sqlite) fn add_render_job_revision(&self) -> Result<()> {
        if !Self::table_exists(&self.conn, "render_jobs")?
            || Self::column_exists(&self.conn, "render_jobs", "revision")?
        {
            return Ok(());
        }

        info!("Adding render_jobs.revision column...");
        self.conn
            .execute_batch(
                "ALTER TABLE render_jobs ADD COLUMN revision INTEGER NOT NULL DEFAULT 0;",
            )
            .context("Failed to add render_jobs.revision column")?;
        info!("render_jobs.revision column migration complete.");
        Ok(())
    }

    /// Rebuilds `render_jobs` when its `revision` column sits after `snapshot`, so that the
    /// table has the column order of [`RENDER_JOBS_TABLE_SQL`] (every column a list reads in
    /// front of the large `snapshot`).
    ///
    /// SQLite stores a row's columns in order, and a column behind a text that overflows its
    /// page is reached only through the overflow pages. The `revision` of a job is part of what
    /// a list reads, so it must not trail the snapshot. A table that went through
    /// [`Self::add_render_job_revision`] has it there, because `ADD COLUMN` appends.
    ///
    /// The rebuild is the one of `migrate_blob_columns_last`, in one `BEGIN IMMEDIATE`
    /// transaction (a second process that opens the same file waits, finds the new order and
    /// does nothing): the old table is renamed, the table is created from its definition, the
    /// rows are copied by column name, the old table is dropped and the `AUTOINCREMENT`
    /// sequence is put back, so a job id that was handed out and deleted is never handed out
    /// again. Nothing references `render_jobs` by a foreign key. A table with a column this
    /// build does not know is left as it is, with a warning, so no data is lost.
    ///
    /// Idempotent, and a no-op when the table does not exist or has no `revision` yet.
    ///
    /// # Errors
    ///
    /// Returns an error if a statement of the rebuild fails; the transaction is then rolled back.
    pub(in crate::db::sqlite) fn move_render_job_revision_before_snapshot(&self) -> Result<()> {
        if !Self::render_job_revision_trails_snapshot(&self.conn)? {
            return Ok(());
        }
        if !Self::has_only_known_render_job_columns(&self.conn)? {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .context("Failed to start the render_jobs rebuild")?;
        // Another connection may have rebuilt the table while this one waited for the lock.
        if !Self::render_job_revision_trails_snapshot(&tx)? {
            return Ok(());
        }
        info!("Moving render_jobs.revision in front of the snapshot...");
        Self::rebuild_render_jobs(&tx)?;
        tx.commit()
            .context("Failed to commit the render_jobs rebuild")?;
        info!("render_jobs.revision move complete.");
        Ok(())
    }

    /// Whether `render_jobs` has both `revision` and `snapshot` and the first is behind the
    /// second in physical order.
    fn render_job_revision_trails_snapshot(conn: &Connection) -> Result<bool> {
        if !Self::table_exists(conn, "render_jobs")? {
            return Ok(false);
        }
        let names = Self::column_names(conn, "render_jobs")?;
        let at = |name: &str| names.iter().position(|column| column == name);
        Ok(
            matches!((at("revision"), at("snapshot")), (Some(revision), Some(snapshot)) if revision > snapshot),
        )
    }

    /// Whether every column of `render_jobs` in `conn` is one of [`RENDER_JOBS_TABLE_SQL`]; a
    /// table with another column is not rebuilt (the copy would drop it), and a warning says so.
    fn has_only_known_render_job_columns(conn: &Connection) -> Result<bool> {
        let scratch = Connection::open_in_memory()
            .context("Failed to open a scratch database for the render_jobs definition")?;
        scratch
            .execute_batch(RENDER_JOBS_TABLE_SQL)
            .context("Failed to create the render_jobs definition in a scratch database")?;
        let known = Self::column_names(&scratch, "render_jobs")?;
        let unknown: Vec<String> = Self::column_names(conn, "render_jobs")?
            .into_iter()
            .filter(|column| !known.contains(column))
            .collect();
        if unknown.is_empty() {
            return Ok(true);
        }
        warn!(
            "render_jobs has columns this version does not know ({}); it is not rebuilt, so that \
             they are kept",
            unknown.join(", ")
        );
        Ok(false)
    }

    /// The rebuild itself, inside the transaction of
    /// [`Self::move_render_job_revision_before_snapshot`].
    fn rebuild_render_jobs(tx: &Transaction<'_>) -> Result<()> {
        // `DROP TABLE` takes the AUTOINCREMENT sequence with it; it is read first.
        let sequence: i64 = tx
            .query_row(
                "SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'render_jobs'), 0)",
                [],
                |row| row.get(0),
            )
            .context("Failed to read the render_jobs AUTOINCREMENT sequence")?;
        tx.execute_batch(&format!(
            "DROP TABLE IF EXISTS {OLD_RENDER_JOBS_TABLE};
             ALTER TABLE render_jobs RENAME TO {OLD_RENDER_JOBS_TABLE};"
        ))
        .context("Failed to set the old render_jobs aside")?;
        // The queue-order index went with the old table, so this creates the table only.
        tx.execute_batch(RENDER_JOBS_TABLE_SQL)
            .context("Failed to create the new render_jobs table")?;
        let old_columns = Self::column_names(tx, OLD_RENDER_JOBS_TABLE)?;
        let column_list = Self::column_names(tx, "render_jobs")?
            .into_iter()
            .filter(|column| old_columns.contains(column))
            .map(|column| sql_identifier(&column).map(str::to_owned))
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        tx.execute_batch(&format!(
            "INSERT INTO render_jobs ({column_list})
             SELECT {column_list} FROM {OLD_RENDER_JOBS_TABLE};
             DROP TABLE {OLD_RENDER_JOBS_TABLE};"
        ))
        .context("Failed to copy the render_jobs rows")?;
        // The old table is gone, so its index name is free again.
        tx.execute_batch(RENDER_JOBS_TABLE_SQL)
            .context("Failed to create the render_jobs queue-order index")?;
        tx.execute(
            "INSERT INTO sqlite_sequence (name, seq)
             SELECT 'render_jobs', ?1
             WHERE NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'render_jobs')",
            [sequence],
        )
        .context("Failed to seed the render_jobs AUTOINCREMENT sequence")?;
        tx.execute(
            "UPDATE sqlite_sequence SET seq = MAX(seq, ?1) WHERE name = 'render_jobs'",
            [sequence],
        )
        .context("Failed to restore the render_jobs AUTOINCREMENT sequence")?;
        Ok(())
    }
}
