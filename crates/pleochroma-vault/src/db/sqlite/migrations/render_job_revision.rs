//! The migration that gives a `render_jobs` table from before edit revisions its `revision`
//! column.

use super::super::Database;
use anyhow::{Context, Result};
use tracing::info;

impl Database {
    /// Adds `render_jobs.revision` (`INTEGER NOT NULL DEFAULT 0`) to a table that predates it.
    ///
    /// The column counts the edits of a job: a writer that read a row compares it before it
    /// writes, so the second of two edits seeded from the same row is told apart from the first.
    /// `0` is the right value for every existing job: none has been edited since the count began.
    ///
    /// Idempotent: gated on whether the column exists, and a no-op when the table does not exist
    /// yet (`migrate_render_jobs_table` creates it with the column). A table without the column
    /// gets it appended after `snapshot`, which is where [`super::schema::RENDER_JOBS_TABLE_SQL`]
    /// declares it for a fresh table.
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
}
