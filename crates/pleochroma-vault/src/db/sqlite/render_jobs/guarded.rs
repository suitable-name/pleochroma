//! Writes of the render queue that look at the rows they write over, inside one transaction.

use super::{
    super::{Database, preview_axis::tolerate_missing_table},
    ExpectedRow, RenderJobState, UpdatedJob, insert_job, refuse_exhausted_revision, update_job_at,
};
use crate::model::render_job::NewRenderJob;
use anyhow::{Context, Result};
use rusqlite::{Transaction, TransactionBehavior, params};

/// What the end of a run writes into its row.
#[derive(Debug, Clone, Copy)]
pub struct RenderJobEnd<'a> {
    /// The state the run leaves the job in.
    pub state: RenderJobState,
    /// Frames finished when the run ended.
    pub frames_done: u32,
    /// The `error_text`; `None` clears it.
    pub error: Option<&'a str>,
    /// The `result_path`; `None` clears it.
    pub result: Option<&'a str>,
}

impl Database {
    /// Writes the end of a run over the row it was read from.
    ///
    /// The write raises `revision`, stamps `updated_at` with `now` and sets `finished_at` to
    /// `now` for `done`, `failed` and `cancelled` (else `NULL`). `false` when the row no longer
    /// matches `expected` or does not exist: nothing is written then.
    ///
    /// # Errors
    ///
    /// Returns an error if the expected revision cannot be raised any more ("The job revision
    /// is exhausted") or the `UPDATE` fails.
    pub fn end_render_job_run(
        &self,
        id: i64,
        expected: &ExpectedRow,
        end: &RenderJobEnd<'_>,
        now: i64,
    ) -> Result<bool> {
        refuse_exhausted_revision(expected)?;
        let changed = self
            .conn
            .execute(
                "UPDATE render_jobs SET state = ?1, frames_done = ?2, error_text = ?3,
                        result_path = ?4, updated_at = ?5, revision = revision + 1,
                        finished_at = CASE WHEN ?1 IN ('done', 'failed', 'cancelled')
                                           THEN ?5 ELSE NULL END
                 WHERE job_id = ?6 AND state = ?7 AND frames_done = ?8 AND revision = ?9",
                params![
                    end.state.as_str(),
                    i64::from(end.frames_done),
                    end.error,
                    end.result,
                    now,
                    id,
                    expected.state.as_str(),
                    i64::from(expected.frames_done),
                    i64::from(expected.revision)
                ],
            )
            .with_context(|| format!("Failed to store the end of render job {id}"))?;
        Ok(changed == 1)
    }

    /// Stores a finished frame count over the row it was read from.
    ///
    /// The `revision` is not raised. `false` when the row no longer matches `expected` or does
    /// not exist: nothing is written then.
    ///
    /// # Errors
    ///
    /// Returns an error if the `UPDATE` fails.
    pub fn record_render_job_frame(
        &self,
        id: i64,
        expected: &ExpectedRow,
        frames_done: u32,
        now: i64,
    ) -> Result<bool> {
        let changed = self
            .conn
            .execute(
                "UPDATE render_jobs SET frames_done = ?1, updated_at = ?2
                 WHERE job_id = ?3 AND state = ?4 AND frames_done = ?5 AND revision = ?6",
                params![
                    i64::from(frames_done),
                    now,
                    id,
                    expected.state.as_str(),
                    i64::from(expected.frames_done),
                    i64::from(expected.revision)
                ],
            )
            .with_context(|| format!("Failed to store the progress of render job {id}"))?;
        Ok(changed == 1)
    }

    /// Deletes the jobs whose rows are still as expected, in one transaction.
    ///
    /// The zoning stored for a deleted job goes with it. Returns the ids that were deleted; a
    /// row that changed or is gone is left alone.
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails; nothing is deleted then.
    pub fn delete_render_jobs_at(&self, rows: &[(i64, ExpectedRow)]) -> Result<Vec<i64>> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start deleting render jobs")?;
        let mut deleted = Vec::with_capacity(rows.len());
        for (id, expected) in rows {
            let gone = transaction
                .execute(
                    "DELETE FROM render_jobs
                     WHERE job_id = ?1 AND state = ?2 AND frames_done = ?3 AND revision = ?4",
                    params![
                        id,
                        expected.state.as_str(),
                        i64::from(expected.frames_done),
                        i64::from(expected.revision)
                    ],
                )
                .with_context(|| format!("Failed to delete render job {id}"))?;
            if gone == 0 {
                continue;
            }
            tolerate_missing_table(
                transaction.execute(
                    "DELETE FROM render_job_zoning WHERE job_id = ?1",
                    params![id],
                ),
                0,
            )
            .with_context(|| format!("Failed to delete the zoning of render job {id}"))?;
            deleted.push(*id);
        }
        transaction
            .commit()
            .context("Failed to commit deleting render jobs")?;
        Ok(deleted)
    }

    /// Rewrites several jobs as [`Self::update_render_job_at`] does, in one transaction.
    ///
    /// Returns one answer for each job, in order: `false` for a row that did not match and was
    /// left alone.
    ///
    /// # Errors
    ///
    /// Returns an error if a label is empty, a revision is exhausted or an `UPDATE` fails;
    /// nothing is written then.
    pub fn update_render_jobs_at(
        &self,
        jobs: &[(i64, ExpectedRow, UpdatedJob)],
        now: i64,
    ) -> Result<Vec<bool>> {
        let transaction = self
            .conn
            .unchecked_transaction()
            .context("Failed to start updating render jobs")?;
        let answers = jobs
            .iter()
            .map(|(id, expected, job)| update_job_at(&transaction, *id, expected, job, now))
            .collect::<Result<Vec<_>>>()?;
        transaction
            .commit()
            .context("Failed to commit updating render jobs")?;
        Ok(answers)
    }

    /// Appends `jobs` in order, all or none, and returns their ids.
    ///
    /// `still_free` gets the output paths of every job in the queue, read inside the same write
    /// transaction, so no other window can take a name in between. `false` writes nothing and
    /// returns `None`.
    ///
    /// # Errors
    ///
    /// Returns an error if the queue cannot be read, a label is empty or an insert fails;
    /// nothing is written then.
    pub fn add_render_jobs(
        &self,
        jobs: &[NewRenderJob<'_>],
        still_free: impl FnOnce(&[String]) -> bool,
        now: i64,
    ) -> Result<Option<Vec<i64>>> {
        let transaction =
            Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        if !still_free(&self.render_job_output_paths()?) {
            return Ok(None);
        }
        let mut ids = Vec::with_capacity(jobs.len());
        for job in jobs {
            ids.push(insert_job(&transaction, job, now)?);
        }
        transaction.commit()?;
        Ok(Some(ids))
    }
}
