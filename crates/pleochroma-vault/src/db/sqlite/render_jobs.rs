//! Storage for `render_jobs` -- the desktop render queue (order, state, progress, paths,
//! timestamps and the frozen job snapshot).
//!
//! See `Database::migrate_render_jobs_table`'s doc comment (in `super::migrations`) for
//! why the table has no foreign key to designs, and `crate::model::render_job` for the
//! models. The vault never parses a job's snapshot: it is opaque JSON text.
//!
//! Every method that changes a row by id returns how many rows changed: 0 for a missing
//! id (for example the job was deleted in another window), which is not an error here.
//!
//! A runner's writes name the state it believes the job is in ([`RenderJobState`]) and change
//! nothing when the row says otherwise, so a late write after a cancel, a reset or an edit is
//! dropped. An edit is conditional on the `revision` it was seeded from and adds 1 to it. The
//! stored texts of the states and kinds are the ones of [`RenderJobState::as_str`] and
//! [`RenderJobKind::as_str`].
//!
//! Two windows can share one library, so a job that is rendering is held by a claim
//! ([`Database::claim_render_job`], in `claim`): the start-up call
//! [`Database::interrupt_running_render_jobs`] pauses only the running jobs nobody holds.

use super::{
    Database,
    preview_axis::{tolerate_missing_table, u32_col},
    solid_extents::texts_json,
};
use crate::model::render_job::{NewRenderJob, RenderJob, RenderJobMeta};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

mod claim;
mod words;

pub use claim::RenderJobClaim;
pub use words::{RenderJobKind, RenderJobState};

/// The metadata columns of a list or get query, in the order [`meta_of`] reads them.
const META_COLUMNS: &str = "job_id, position, kind, label, summary, state, frames_done, \
     frames_total, output_path, result_path, error_text, created_at, updated_at, \
     started_at, finished_at, revision";

/// Reads [`META_COLUMNS`] from `row`.
fn meta_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<RenderJobMeta> {
    Ok(RenderJobMeta {
        job_id: row.get(0)?,
        position: row.get(1)?,
        kind: row.get(2)?,
        label: row.get(3)?,
        summary: row.get(4)?,
        state: row.get(5)?,
        frames_done: u32_col(row, 6)?,
        frames_total: u32_col(row, 7)?,
        output_path: row.get(8)?,
        result_path: row.get(9)?,
        error_text: row.get(10)?,
        created_at: row.get(11)?,
        updated_at: row.get(12)?,
        started_at: row.get(13)?,
        finished_at: row.get(14)?,
        revision: u32_col(row, 15)?,
    })
}

/// The row an editor was seeded from.
///
/// [`Database::update_render_job_at`] writes only while the row still matches all three
/// values, so the second of two edits seeded from the same row is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedRow {
    /// The `state` column the editor saw (the text of a [`RenderJobState`]).
    pub state: String,
    /// The `frames_done` column the editor saw.
    pub frames_done: u32,
    /// The `revision` column the editor saw: how many edits the row has had.
    pub revision: u32,
}

impl ExpectedRow {
    /// The row `meta` was read from.
    #[must_use]
    pub fn from_meta(meta: &RenderJobMeta) -> Self {
        Self {
            state: meta.state.clone(),
            frames_done: meta.frames_done,
            revision: meta.revision,
        }
    }
}

/// The values an edit writes into an existing job row. The `kind` never changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatedJob {
    /// Name the job list shows. Must not be empty.
    pub label: String,
    /// One-line detail text for lists.
    pub summary: String,
    /// The PNG path (still) or the frame folder (tilt video).
    pub output_path: String,
    /// Frames the job renders in total.
    pub frames_total: u32,
    /// Version number of the snapshot format.
    pub snapshot_version: u32,
    /// The job file as JSON text.
    pub snapshot: String,
    /// A new state; `None` keeps the state.
    pub new_state: Option<RenderJobState>,
    /// Sets `frames_done` to 0 and clears the result and the start time.
    pub reset_progress: bool,
}

impl Database {
    /// Appends a job to the end of the queue in state `queued`, returning its new
    /// `job_id`. Both `created_at` and `updated_at` are `now` (Unix seconds).
    ///
    /// # Errors
    ///
    /// Returns an error if `job.kind` is not the text of a [`RenderJobKind`], if
    /// `job.label` is empty, or if the underlying `INSERT` fails.
    pub fn add_render_job(&self, job: &NewRenderJob<'_>, now: i64) -> Result<i64> {
        if RenderJobKind::parse(job.kind).is_none() {
            anyhow::bail!("unknown render job kind '{}'", job.kind);
        }
        if job.label.is_empty() {
            anyhow::bail!("a render job needs a label");
        }
        self.conn
            .execute(
                "INSERT INTO render_jobs (
                     position, kind, label, summary, state, frames_done, frames_total,
                     output_path, created_at, updated_at, snapshot_version, snapshot
                 ) VALUES (
                     COALESCE((SELECT MAX(position) FROM render_jobs), 0) + 1,
                     ?1, ?2, ?3, 'queued', 0, ?4, ?5, ?6, ?6, ?7, ?8
                 )",
                params![
                    job.kind,
                    job.label,
                    job.summary,
                    i64::from(job.frames_total),
                    job.output_path,
                    now,
                    i64::from(job.snapshot_version),
                    job.snapshot
                ],
            )
            .with_context(|| format!("Failed to insert render job '{}'", job.label))?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Lists every render job without its snapshot, in queue order:
    /// `position, job_id`. Empty for a read-only file of an older build that has no queue yet.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing the statement or reading rows fails.
    pub fn list_render_jobs(&self) -> Result<Vec<RenderJobMeta>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(&format!(
                    "SELECT {META_COLUMNS} FROM render_jobs ORDER BY position, job_id"
                ))
                .and_then(|mut stmt| {
                    stmt.query_map([], meta_of)?
                        .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .context("Failed to read render job metadata rows")
    }

    /// Fetches a full render job by its ID, snapshot included. Returns `None` if no job
    /// with `id` exists.
    ///
    /// # Errors
    ///
    /// Returns an error if querying fails or if a stored count or the snapshot version
    /// cannot be converted to `u32`.
    pub fn get_render_job(&self, id: i64) -> Result<Option<RenderJob>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached(&format!(
                    "SELECT {META_COLUMNS}, snapshot_version, snapshot
                     FROM render_jobs WHERE job_id = ?1"
                ))
                .and_then(|mut stmt| {
                    stmt.query_row(params![id], |row| {
                        Ok(RenderJob {
                            meta: meta_of(row)?,
                            snapshot_version: u32_col(row, 16)?,
                            snapshot: row.get(17)?,
                        })
                    })
                    .optional()
                }),
            None,
        )
        .with_context(|| format!("Failed to get render job for job_id: {id}"))
    }

    /// Sets the state of job `id`, its `error_text` (`None` clears it) and `updated_at`.
    ///
    /// `running` also sets `started_at` to `now`. `queued`, `paused` and `running` clear
    /// `finished_at`; `done`, `failed` and `cancelled` set it to `now`. Returns how many
    /// rows changed: 0 when the job no longer exists.
    ///
    /// The write is unconditional: a runner that finishes after the job was cancelled, reset
    /// or edited overwrites that change. A writer that must not do so uses
    /// [`Self::set_render_job_state_from`].
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn set_render_job_state(
        &self,
        id: i64,
        state: RenderJobState,
        error: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        self.write_render_job_state(id, None, state, error, now)
    }

    /// [`Self::set_render_job_state`], but only while the job is in one of the states `from`:
    /// a late write of a runner thread after a cancel, a reset or an edit changes nothing.
    /// Returns how many rows changed: 0 when the job no longer exists or is in another state.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn set_render_job_state_from(
        &self,
        id: i64,
        from: &[RenderJobState],
        state: RenderJobState,
        error: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        let from_json = texts_json(from.iter().copied().map(RenderJobState::as_str));
        self.write_render_job_state(id, Some(&from_json), state, error, now)
    }

    /// The `UPDATE` behind [`Self::set_render_job_state`] and
    /// [`Self::set_render_job_state_from`]; `from_json` is a JSON array of the states the job
    /// must be in, or `None` for any.
    fn write_render_job_state(
        &self,
        id: i64,
        from_json: Option<&str>,
        state: RenderJobState,
        error: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        let state = state.as_str();
        self.conn
            .execute(
                "UPDATE render_jobs
                 SET state = ?1,
                     error_text = ?2,
                     updated_at = ?3,
                     started_at = CASE WHEN ?1 = 'running' THEN ?3 ELSE started_at END,
                     finished_at = CASE
                         WHEN ?1 IN ('done', 'failed', 'cancelled') THEN ?3
                         WHEN ?1 IN ('queued', 'paused', 'running') THEN NULL
                     END
                 WHERE job_id = ?4
                   AND (?5 IS NULL OR state IN (SELECT value FROM json_each(?5)))",
                params![state, error, now, id, from_json],
            )
            .with_context(|| format!("Failed to set the state of render job {id} to '{state}'"))
    }

    /// Stores how many frames job `id` has finished, and `updated_at`, while the job is in
    /// `in_state`: the state the writer believes it is in. A job that was cancelled, reset or
    /// edited meanwhile keeps what it has. Returns how many rows changed: 0 when the job no
    /// longer exists or is in another state.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn set_render_job_progress(
        &self,
        id: i64,
        in_state: RenderJobState,
        frames_done: u32,
        now: i64,
    ) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE render_jobs SET frames_done = ?1, updated_at = ?2
                 WHERE job_id = ?3 AND state = ?4",
                params![i64::from(frames_done), now, id, in_state.as_str()],
            )
            .with_context(|| format!("Failed to store the progress of render job {id}"))
    }

    /// Stores what job `id` actually wrote (`None` clears it), and `updated_at`, while the job
    /// is in `in_state`: the state the writer believes it is in. Returns how many rows changed:
    /// 0 when the job no longer exists or is in another state.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn set_render_job_result(
        &self,
        id: i64,
        in_state: RenderJobState,
        result_path: Option<&str>,
        now: i64,
    ) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE render_jobs SET result_path = ?1, updated_at = ?2
                 WHERE job_id = ?3 AND state = ?4",
                params![result_path, now, id, in_state.as_str()],
            )
            .with_context(|| format!("Failed to store the result of render job {id}"))
    }

    /// Puts job `id` back in the queue from the start: state `queued`, no frames done,
    /// and no error, result, start or finish time. Returns how many rows changed: 0
    /// when the job no longer exists.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `UPDATE` fails.
    pub fn reset_render_job(&self, id: i64, now: i64) -> Result<usize> {
        self.conn
            .execute(
                "UPDATE render_jobs
                 SET state = 'queued', frames_done = 0, error_text = NULL,
                     result_path = NULL, started_at = NULL, finished_at = NULL,
                     updated_at = ?1
                 WHERE job_id = ?2",
                params![now, id],
            )
            .with_context(|| format!("Failed to reset render job {id}"))
    }

    /// Rewrites the editable columns of job `id` while its row still has the state,
    /// `frames_done` and `revision` in `expected`. Returns `false` when no row matched: the job
    /// changed, was edited by another save seeded from the same row, or was deleted meanwhile,
    /// and nothing was written.
    ///
    /// The `kind` column is never written. Every edit that is written adds 1 to `revision`.
    /// `now` (Unix seconds) is the time of the edit: it stamps `updated_at`, and the finish and
    /// start times a `new_state` sets. A `new_state` also sets `error_text` to `NULL` and the
    /// finish time as [`Database::set_render_job_state`] does; `reset_progress` zeroes
    /// `frames_done` and clears the result and the start time.
    ///
    /// # Errors
    ///
    /// Returns an error if the label is empty or the underlying `UPDATE` fails.
    pub fn update_render_job_at(
        &self,
        id: i64,
        expected: &ExpectedRow,
        job: &UpdatedJob,
        now: i64,
    ) -> Result<bool> {
        if job.label.is_empty() {
            anyhow::bail!("a render job needs a label");
        }
        let changed = self
            .conn
            .execute(
                "UPDATE render_jobs
                 SET label = ?1, summary = ?2, output_path = ?3, frames_total = ?4,
                     snapshot_version = ?5, snapshot = ?6,
                     state = COALESCE(?7, state),
                     error_text = CASE WHEN ?7 IS NULL THEN error_text ELSE NULL END,
                     finished_at = CASE
                         WHEN ?7 IS NULL THEN finished_at
                         WHEN ?7 IN ('done', 'failed', 'cancelled') THEN ?12
                         ELSE NULL
                     END,
                     started_at = CASE
                         WHEN ?7 = 'running' THEN ?12
                         WHEN ?8 = 1 THEN NULL
                         ELSE started_at
                     END,
                     frames_done = CASE WHEN ?8 = 1 THEN 0 ELSE frames_done END,
                     result_path = CASE WHEN ?8 = 1 THEN NULL ELSE result_path END,
                     updated_at = ?12,
                     revision = revision + 1
                 WHERE job_id = ?9 AND state = ?10 AND frames_done = ?11 AND revision = ?13",
                params![
                    job.label,
                    job.summary,
                    job.output_path,
                    i64::from(job.frames_total),
                    i64::from(job.snapshot_version),
                    job.snapshot,
                    job.new_state.map(RenderJobState::as_str),
                    i64::from(job.reset_progress),
                    id,
                    expected.state,
                    i64::from(expected.frames_done),
                    now,
                    i64::from(expected.revision)
                ],
            )
            .with_context(|| format!("Failed to update render job {id}"))?;
        Ok(changed > 0)
    }

    /// Renumbers the queue: each id in `ids` gets `position = index + 1`, in one
    /// transaction. An id with no job is skipped; a job not listed keeps its position.
    ///
    /// # Errors
    ///
    /// Returns an error if the transaction cannot start or commit, or an `UPDATE`
    /// fails; nothing is changed in that case.
    pub fn reorder_render_jobs(&self, ids: &[i64]) -> Result<()> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the render job reorder")?;
        {
            let mut stmt = tx
                .prepare_cached("UPDATE render_jobs SET position = ?1 WHERE job_id = ?2")
                .context("Failed to prepare the render job reorder")?;
            for (index, id) in ids.iter().enumerate() {
                let position = i64::try_from(index).unwrap_or(i64::MAX - 1) + 1;
                stmt.execute(params![position, id])
                    .with_context(|| format!("Failed to move render job {id}"))?;
            }
        }
        tx.commit()
            .context("Failed to commit the render job reorder")?;
        Ok(())
    }

    /// Deletes job `id` and the zoning stored for it (`render_job_zoning`), in one
    /// transaction. Returns how many jobs were deleted: 0 when the job no longer exists.
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails; nothing is deleted then.
    pub fn delete_render_job(&self, id: i64) -> Result<usize> {
        let tx = self
            .conn
            .unchecked_transaction()
            .with_context(|| format!("Failed to start deleting render job {id}"))?;
        if Self::table_exists(&tx, "render_job_zoning")? {
            tx.execute(
                "DELETE FROM render_job_zoning WHERE job_id = ?1",
                params![id],
            )
            .with_context(|| format!("Failed to delete the zoning of render job {id}"))?;
        }
        let deleted = tx
            .execute("DELETE FROM render_jobs WHERE job_id = ?1", params![id])
            .with_context(|| format!("Failed to delete render job {id}"))?;
        tx.commit()
            .with_context(|| format!("Failed to commit deleting render job {id}"))?;
        Ok(deleted)
    }

    /// Deletes every job that is `done` or `cancelled`, with the zoning stored for them, in one
    /// transaction. Returns how many jobs were deleted.
    ///
    /// # Errors
    ///
    /// Returns an error if a `DELETE` fails; nothing is deleted then.
    pub fn delete_finished_render_jobs(&self) -> Result<usize> {
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start deleting the finished render jobs")?;
        if Self::table_exists(&tx, "render_job_zoning")? {
            tx.execute(
                "DELETE FROM render_job_zoning
                 WHERE job_id IN (
                     SELECT job_id FROM render_jobs WHERE state IN ('done', 'cancelled')
                 )",
                [],
            )
            .context("Failed to delete the zoning of the finished render jobs")?;
        }
        let deleted = tx
            .execute(
                "DELETE FROM render_jobs WHERE state IN ('done', 'cancelled')",
                [],
            )
            .context("Failed to delete the finished render jobs")?;
        tx.commit()
            .context("Failed to commit deleting the finished render jobs")?;
        Ok(deleted)
    }

    /// Turns every `running` job that nobody holds into `paused` with `note` as its
    /// `error_text`, clears its `finished_at` and sets `updated_at` to `now`. Returns how many
    /// jobs changed.
    ///
    /// The app calls this at start-up: a job found running whose claim
    /// ([`Self::claim_render_job`]) can be taken was cut off when its window closed or
    /// crashed. A running job another window holds is left alone. For each running job the
    /// claim is taken and dropped, so a lock file a crashed process left behind goes with it.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` or `UPDATE` fails, or a claim file cannot
    /// be created or locked.
    pub fn interrupt_running_render_jobs(&self, note: &str, now: i64) -> Result<usize> {
        let running: Vec<i64> = tolerate_missing_table(
            self.conn
                .prepare_cached("SELECT job_id FROM render_jobs WHERE state = 'running'")
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get(0))?
                        .collect::<rusqlite::Result<Vec<i64>>>()
                }),
            Vec::new(),
        )
        .context("Failed to look for the running render jobs")?;
        let mut paused = 0;
        for id in running {
            let Some(claim) = self.claim_render_job(id)? else {
                continue;
            };
            paused += self
                .conn
                .execute(
                    "UPDATE render_jobs
                     SET state = 'paused', error_text = ?1, finished_at = NULL, updated_at = ?2
                     WHERE job_id = ?3 AND state = 'running'",
                    params![note, now, id],
                )
                .context("Failed to pause the interrupted render jobs")?;
            drop(claim);
        }
        Ok(paused)
    }

    /// The `output_path` of every job, in queue order, so a new job's file or folder name
    /// can avoid every name already reserved.
    ///
    /// # Errors
    ///
    /// Returns an error if preparing the statement or reading rows fails.
    pub fn render_job_output_paths(&self) -> Result<Vec<String>> {
        tolerate_missing_table(
            self.conn
                .prepare_cached("SELECT output_path FROM render_jobs ORDER BY position, job_id")
                .and_then(|mut stmt| {
                    stmt.query_map([], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()
                }),
            Vec::new(),
        )
        .context("Failed to read the render job output paths")
    }
}
