//! Removing jobs, and what happens when a file will not go.
//!
//! # Deleting a job
//!
//! A delete, an expiry and an eviction are one removal in three steps:
//!
//! 1. under the store lock the job is marked as being deleted and leaves the queue, and its
//!    id goes into `cleaning`, so nothing else removes it, cancels it, hands its picture out
//!    or reuses its token;
//! 2. without the lock the removal is COMMITTED: `<id>.state.json` is renamed to
//!    `<id>.removing.json`. From here on the job can only come back as a job being deleted;
//! 3. without the lock its files are removed, the renamed state file last.
//!
//! The commit is a rename, not a rewrite, so that it works on a full disk: a rename needs no
//! new data, while writing a marker into the state file needs a temporary file. Removing the
//! state file first would need no space either, but recovery takes files without a state file
//! for an unfinished submission: it sweeps job files, maps and checkpoints, which then have no
//! owner, and it never looks at a picture, so what would not go would stay uncounted. The
//! renamed file keeps the owner and the record for as long as any file of the job is left.
//! A rename that fails means the delete was not accepted: the job is put back as it was and
//! the caller is told.
//!
//! # Files that stay
//!
//! A job whose files cannot all be removed stays in the store as a job being deleted: its
//! remaining bytes stay counted, its token cannot be used again and its removal is retried.
//! An ended job that only left its map or checkpoint behind keeps its place too, with the
//! leftover counted. Start-up recovery rebuilds both from disk.

use super::{
    Inner, JobError, JobId, JobState, JobStore, Record, STILL_DELETING, asset_file_name, owned,
    result_file_name, terminal, unix_now,
};
use crate::blocks::lock::wait_while;
use pleochroma_net::messages::{JobSubmit, job_id_hex};
use std::io;

/// How many jobs one retry pass handles.
const CLEANUP_BATCH: usize = 8;

/// A file of an unfinished submission (no state file, so no owner) that could not be removed.
/// It counts against the store's budget and blocks its token until it is gone.
#[derive(Debug, Clone)]
pub(super) struct Orphan {
    pub(super) id: JobId,
    pub(super) name: String,
    pub(super) bytes: u64,
}

/// A removal begun under the store lock and carried out without it
/// ([`JobStore::carry_out`]).
pub(super) struct Removal {
    id: JobId,
    /// The record as it was, put back if the removal cannot be committed. `removing` here
    /// means the removal was committed before.
    before: Record,
    /// Where the job stood in the queue.
    queued_at: Option<usize>,
}

/// The record that stands for a submission whose files could not all be removed again.
pub(super) fn abandoned(owner: &str, request: &JobSubmit, now: i64) -> Record {
    Record {
        owner: owner.to_owned(),
        state: JobState::Cancelled,
        samples_done: 0,
        samples_total: request.samples,
        width: request.scene.width,
        height: request.scene.height,
        label: request.label.clone(),
        created_unix: now,
        finished_unix: Some(now),
        result_len: None,
        note: String::new(),
        asset_len: 0,
        unpublished_len: 0,
        removing: true,
        leftover: false,
        checkpoint_losses: Vec::new(),
    }
}

impl Inner {
    /// Whether `owner` may delete job `id` now.
    fn check_deletable(&self, owner: &str, id: &JobId) -> Result<(), JobError> {
        let state = owned(self, owner, id)?.state;
        if self.pending.contains_key(id) {
            return Err(JobError::State(
                "the job has ended and the server is still saving that; try again shortly"
                    .to_owned(),
            ));
        }
        if state == JobState::Running {
            return Err(JobError::State(
                "a running job cannot be deleted; cancel it first".to_owned(),
            ));
        }
        if self.cleaning.contains(id) {
            return Err(JobError::Io(STILL_DELETING.to_owned()));
        }
        Ok(())
    }

    /// Marks job `id` as being deleted and claims its files for the caller. `None` for an
    /// unknown job and for one another thread is removing.
    fn begin_removal(&mut self, id: &JobId) -> Option<Removal> {
        if self.cleaning.contains(id) {
            return None;
        }
        let record = self.records.get_mut(id)?;
        let before = record.clone();
        record.state = JobState::Cancelled;
        record.finished_unix.get_or_insert_with(unix_now);
        record.removing = true;
        record.leftover = false;
        self.cleaning.insert(*id);
        let queued_at = self.queue.iter().position(|queued| queued == id);
        if let Some(at) = queued_at {
            self.queue.remove(at);
        }
        Some(Removal {
            id: *id,
            before,
            queued_at,
        })
    }

    /// The removal of job `id` is over: submissions that planned to evict it no longer claim
    /// its room. An explicit delete or expiry can preempt an eviction.
    fn end_claims(&mut self, id: &JobId) {
        self.cleaning.remove(id);
        for pending in self.submitting.values_mut() {
            pending.evict.retain(|victim| victim != id);
        }
    }

    /// Puts back a job whose removal could not be committed.
    fn abort_removal(&mut self, removal: Removal) {
        self.end_claims(&removal.id);
        if let Some(at) = removal.queued_at {
            self.queue.insert(at.min(self.queue.len()), removal.id);
        }
        self.records.insert(removal.id, removal.before);
    }

    /// Follows the removal of job `id` in memory: the record goes, or, with the sizes of the
    /// picture and the map that are `left`, stays counted.
    fn finish_removal(&mut self, id: &JobId, left: Option<(u64, u64)>) {
        self.end_claims(id);
        let Some((picture, map)) = left else {
            self.records.remove(id);
            return;
        };
        if let Some(record) = self.records.get_mut(id) {
            record.result_len = None;
            record.unpublished_len = picture;
            record.asset_len = map;
        }
    }

    /// The jobs the submission `id` planned to evict that are still claimed by it.
    fn planned(&self, id: &JobId) -> &[JobId] {
        self.submitting
            .get(id)
            .map_or(&[], |pending| pending.evict.as_slice())
    }

    /// Begins the removal of every terminal job whose retention ended at or before `now`.
    fn begin_expiry(&mut self, retention_secs: i64, now: i64) -> Vec<Removal> {
        let expired: Vec<JobId> = self
            .records
            .iter()
            .filter(|(_, record)| {
                terminal(record.state)
                    && !record.removing
                    && record
                        .finished_unix
                        .is_some_and(|finished| finished.saturating_add(retention_secs) <= now)
            })
            .map(|(id, _)| *id)
            .collect();
        expired
            .iter()
            .filter_map(|id| self.begin_removal(id))
            .collect()
    }

    /// The bytes of the files that belong to no job.
    pub(super) fn orphan_bytes(&self) -> u64 {
        self.orphans.iter().map(|orphan| orphan.bytes).sum()
    }

    /// The next jobs with a file to remove, after the last one tried, and the files of no job
    /// that nothing else is removing; both are claimed in `cleaning`.
    fn due_for_cleanup(&mut self) -> (Vec<(JobId, Record)>, Vec<Orphan>) {
        let mut due: Vec<(JobId, Record)> = self
            .records
            .iter()
            .filter(|(id, record)| {
                terminal(record.state)
                    && (record.removing || record.leftover)
                    && !self.cleaning.contains(*id)
            })
            .map(|(id, record)| (*id, record.clone()))
            .collect();
        if let Some(last) = self.cleanup_cursor {
            let split = due.partition_point(|(id, _)| *id <= last);
            due.rotate_left(split);
        }
        due.truncate(CLEANUP_BATCH);
        if let Some((id, _)) = due.last() {
            self.cleanup_cursor = Some(*id);
        }
        let orphans: Vec<Orphan> = self
            .orphans
            .iter()
            .filter(|orphan| !self.cleaning.contains(&orphan.id))
            .cloned()
            .collect();
        self.cleaning.extend(due.iter().map(|(id, _)| *id));
        self.cleaning.extend(orphans.iter().map(|orphan| orphan.id));
        (due, orphans)
    }
}

impl JobStore {
    /// Deletes `owner`'s job and its result.
    ///
    /// # Errors
    ///
    /// [`JobError::Unknown`], [`JobError::State`] while the job is running, or [`JobError::Io`]
    /// when the job's files are being removed already, the removal cannot be committed (the
    /// job then stays as it was) or a file cannot be removed (the job then stays, counted,
    /// and its removal is retried).
    pub fn delete(&self, owner: &str, id: &JobId) -> Result<(), JobError> {
        let mut inner = self.lock();
        inner.check_deletable(owner, id)?;
        let removal = inner.begin_removal(id).ok_or(JobError::Unknown)?;
        drop(inner);
        self.carry_out(removal).map_err(|error| {
            JobError::Io(format!("could not delete every file of the job: {error}"))
        })
    }

    /// Deletes every terminal job whose retention ended at or before `now`. Returns how many
    /// are gone; one whose files stay is retried by [`Self::retry_cleanup`].
    pub fn purge_expired(&self, now: i64) -> usize {
        let due = self.lock().begin_expiry(self.limits.retention_secs, now);
        due.into_iter()
            .filter_map(|removal| self.carry_out(removal).ok())
            .count()
    }

    /// Commits and carries out a begun removal, without the store lock.
    ///
    /// # Errors
    ///
    /// The commit that failed (the job is put back) or the first removal that failed (the job
    /// stays as a job being deleted).
    fn carry_out(&self, removal: Removal) -> io::Result<()> {
        let id = removal.id;
        if !removal.before.removing
            && let Err(error) = self.disk.mark_removing(&id)
        {
            tracing::warn!(
                "jobs: job {} is not deleted, its removal cannot be recorded: {error}",
                job_id_hex(&id)
            );
            let mut inner = self.lock();
            inner.abort_removal(removal);
            drop(inner);
            self.removal_done.notify_all();
            self.wake.notify_one();
            return Err(error);
        }
        #[cfg(test)]
        self.disk.faults.pass(super::disk::faults::Point::Removing);
        let removed = self.disk.remove_job_files(&id);
        let left = removed
            .is_err()
            .then(|| self.bytes_left(&id, &removal.before));
        let mut inner = self.lock();
        inner.finish_removal(&id, left);
        drop(inner);
        self.removal_done.notify_all();
        removed
    }

    /// The bytes of the picture and of the map of job `id` that are still there; what `record`
    /// counts for a file whose size cannot be read now.
    fn bytes_left(&self, id: &JobId, record: &Record) -> (u64, u64) {
        let published = record.result_len.map_or(0, u64::from);
        let picture = published.max(record.unpublished_len);
        (
            self.disk.bytes_or(&result_file_name(id), picture),
            self.disk.bytes_or(&asset_file_name(id), record.asset_len),
        )
    }

    /// Removes the jobs planned to make room for the submission `id`. Returns whether one of
    /// them would not go.
    pub(super) fn evict_for(&self, id: &JobId) -> bool {
        // A victim another thread is removing stays claimed until that removal is over.
        let mut inner = wait_while(&self.removal_done, self.lock(), |inner| {
            let waits = inner
                .planned(id)
                .iter()
                .any(|victim| inner.cleaning.contains(victim));
            #[cfg(test)]
            if waits {
                self.disk.faults.pass(super::disk::faults::Point::Waiting);
            }
            waits
        });
        let victims = inner.planned(id).to_vec();
        let removals: Vec<Removal> = victims
            .iter()
            .filter_map(|victim| inner.begin_removal(victim))
            .collect();
        drop(inner);
        // Every removal is carried out, also after one that failed.
        let mut stuck = false;
        for removal in removals {
            stuck |= self.carry_out(removal).is_err();
        }
        stuck
    }

    /// Makes sure nothing of an earlier job is left under `id` before it is used again. The
    /// caller holds the token, so no other submission of it runs.
    ///
    /// # Errors
    ///
    /// [`JobError::Io`] while a file of the earlier job cannot be removed or is being removed.
    pub(super) fn free_token(&self, id: &JobId) -> Result<(), JobError> {
        let still = || JobError::Io(STILL_DELETING.to_owned());
        let mut inner = self.lock();
        let orphans: Vec<String> = inner
            .orphans
            .iter()
            .filter(|orphan| orphan.id == *id)
            .map(|orphan| orphan.name.clone())
            .collect();
        let removing = inner.records.get(id).is_some_and(|record| record.removing);
        if (removing || !orphans.is_empty()) && inner.cleaning.contains(id) {
            return Err(still());
        }
        let removal = if removing {
            inner.begin_removal(id)
        } else {
            None
        };
        drop(inner);

        // The token is this caller's, so nothing writes a file under these names meanwhile.
        let gone: Vec<String> = orphans
            .iter()
            .filter(|name| self.disk.remove(name).is_ok())
            .cloned()
            .collect();
        let removed = removal.map_or(Ok(()), |removal| self.carry_out(removal));
        let mut inner = self.lock();
        inner.orphans.retain(|orphan| !gone.contains(&orphan.name));
        drop(inner);
        if removed.is_err() || gone.len() < orphans.len() {
            return Err(still());
        }
        Ok(())
    }

    /// Tries again to remove the files that would not go, a few jobs at a time and without the
    /// store lock. Returns how many jobs and files are settled now.
    pub fn retry_cleanup(&self) -> usize {
        let (due, orphans) = self.lock().due_for_cleanup();

        // While a job is in `cleaning` nothing else removes it, so its token is not reused.
        let tried: Vec<(JobId, Record, bool)> = due
            .into_iter()
            .map(|(id, mut record)| {
                let settled = if record.removing {
                    let removed = self.disk.remove_job_files(&id).is_ok();
                    if !removed {
                        // What this pass did remove is no longer counted.
                        (record.unpublished_len, record.asset_len) = self.bytes_left(&id, &record);
                    }
                    removed
                } else {
                    self.disk.release(&id, &mut record);
                    !record.leftover
                };
                (id, record, settled)
            })
            .collect();
        let gone: Vec<String> = orphans
            .iter()
            .filter(|orphan| self.disk.remove(&orphan.name).is_ok())
            .map(|orphan| orphan.name.clone())
            .collect();

        let mut inner = self.lock();
        let mut settled_count = gone.len();
        inner.orphans.retain(|orphan| !gone.contains(&orphan.name));
        for orphan in &orphans {
            inner.cleaning.remove(&orphan.id);
        }
        for (id, tried, settled) in tried {
            inner.cleaning.remove(&id);
            settled_count += usize::from(settled);
            if tried.removing && settled {
                inner.finish_removal(&id, None);
            } else if let Some(record) = inner.records.get_mut(&id) {
                record.asset_len = tried.asset_len;
                record.unpublished_len = tried.unpublished_len;
                record.leftover = tried.leftover;
            }
        }
        drop(inner);
        self.removal_done.notify_all();
        settled_count
    }

    /// Takes back the files of a submission that was not published. What will not go stays
    /// counted under the submission's owner, as a job being deleted.
    pub(super) fn roll_back(&self, id: &JobId, mut record: Record) {
        if let Err(error) = self.disk.remove_job_files(id) {
            tracing::warn!(
                "jobs: could not take back the files of job {}: {error}",
                job_id_hex(id)
            );
            record.asset_len = self.disk.bytes_or(&asset_file_name(id), 0);
            if let Err(error) = self.disk.persist(id, &record) {
                tracing::warn!("jobs: {error}");
            }
            self.lock().records.insert(*id, record);
        }
    }
}
