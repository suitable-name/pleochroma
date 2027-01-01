//! The executor's side of the store: claiming a job, recording how it goes and how it ends,
//! and the checkpoint of a running job. The submission side and the owners' calls are in the
//! parent module.

use super::{
    Checkpoint, Claim, Ending, Inner, JobError, JobId, JobState, JobStore, Poll, RenderIdentity,
    checkpoint, checkpoint_file_name, losses::CheckpointLoss, quota, recovery, result_file_name,
};
use crate::{blocks::atomic_write::write_atomic, jobs::render::Interruption};
use glam::Vec3;
use pleochroma_net::messages::MAX_JOB_RESULT_LEN;
use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Only the executor holding this reservation can end or interrupt the running job.
/// A cancel can still raise its flag until the final transition under the store lock.
struct Picture<'a> {
    store: &'a JobStore,
    id: JobId,
    length: u32,
    published: bool,
}

impl Drop for Picture<'_> {
    fn drop(&mut self) {
        if !self.published {
            // A directory sync can fail even after the rename has succeeded.
            self.store.lock().discard_picture(&self.id, self.length);
        }
    }
}

impl Picture<'_> {
    fn publish(mut self, note: String, now: i64) -> Ending {
        let store = self.store;
        store.purge_expired(now);
        let mut inner = store.lock();
        self.published = true;
        if inner.cancel_requested(&self.id) {
            inner.discard_picture(&self.id, self.length);
            inner.record_cancel(&self.id, now);
        } else {
            // The reservation stays until the ending is saved and the record holds the length.
            inner.end(&self.id, JobState::Done, note, Some(self.length), now);
        }
        drop(inner);
        store.commit(&self.id)
    }
}

impl Inner {
    fn runs(&self, id: &JobId) -> bool {
        self.running.as_ref().is_some_and(|(job, _)| job == id)
    }

    fn cancel_requested(&self, id: &JobId) -> bool {
        self.running
            .as_ref()
            .is_some_and(|(job, flag)| job == id && flag.load(Ordering::Acquire))
    }

    fn record_cancel(&mut self, id: &JobId, now: i64) {
        let note = self.cancelled_by.note().to_owned();
        self.end(id, JobState::Cancelled, note, None, now);
    }

    /// Removes a picture that is not published and gives its reservation back; one that will
    /// not go stays counted on the job.
    fn discard_picture(&mut self, id: &JobId, length: u32) {
        self.writing = None;
        if let Some(record) = self.records.get_mut(id) {
            record.unpublished_len = u64::from(length);
            record.leftover |= !self.disk.drop_unpublished(id, record);
        }
    }
}

impl JobStore {
    /// Waits up to `wait` for a queued job and marks it running: the owner that was served
    /// longest ago comes first (see [`quota::pick_next`]). `None` on timeout (the caller does
    /// its housekeeping and asks again), when `stop` is raised or after [`Self::request_stop`].
    pub fn claim_next(&self, stop: &AtomicBool, wait: Duration) -> Option<Claim> {
        self.claim_next_while(stop, wait, &|| true)
    }

    /// [`Self::claim_next`] that claims only while `lane_on` says the render lane is on. It is
    /// asked under the store lock, so a job cannot be claimed after the lane was switched off
    /// and the switch-off has returned. Nothing is claimed while a job still runs either.
    pub fn claim_next_while(
        &self,
        stop: &AtomicBool,
        wait: Duration,
        lane_on: &dyn Fn() -> bool,
    ) -> Option<Claim> {
        self.claim_waiting(self.lock(), stop, wait, lane_on)
    }

    /// The loop of [`Self::claim_next_while`], which holds the store lock it is given.
    fn claim_waiting(
        &self,
        mut inner: std::sync::MutexGuard<'_, super::Inner>,
        stop: &AtomicBool,
        wait: Duration,
        lane_on: &dyn Fn() -> bool,
    ) -> Option<Claim> {
        loop {
            match inner.poll(stop, lane_on) {
                Poll::Stop => return None,
                Poll::Claimed(claim) => return Some(claim),
                Poll::Empty => {}
            }
            let (guard, timeout) = crate::blocks::lock::wait_timeout(&self.wake, inner, wait);
            inner = guard;
            // An unsaved ending goes back to the caller to be retried, also when other
            // requests keep waking this wait.
            if timeout.timed_out() || !inner.pending.is_empty() {
                return None;
            }
        }
    }

    /// Records how many samples per pixel the running job has traced (memory only).
    pub fn set_progress(&self, id: &JobId, samples_done: u32) {
        if let Some(record) = self.lock().records.get_mut(id) {
            record.samples_done = samples_done.min(record.samples_total);
        }
    }

    /// Ends the running job `id` as done, with its picture and `note` (what a finished
    /// Ray-Traced picture leaves out; empty when there is nothing to say). A cancel requested
    /// before publication ends the job as cancelled and discards the picture.
    ///
    /// The answer says whether the ending is saved. With [`Ending::Pending`] the picture is
    /// kept and the job stays `Running` until [`Self::retry_unsaved`] saves it; the caller
    /// must not end the job another way.
    ///
    /// # Errors
    ///
    /// [`JobError::Limit`] when the picture exceeds [`MAX_JOB_RESULT_LEN`] or does not fit the
    /// owner's or the store's byte budget, else [`JobError::Io`] when it cannot be written
    /// (the caller then fails the job). [`JobError::Unknown`] for a missing job, or
    /// [`JobError::State`] for an unclaimed job or a duplicate publication.
    pub fn finish_done(
        &self,
        id: &JobId,
        png: &[u8],
        note: String,
        now: i64,
    ) -> Result<Ending, JobError> {
        let length = u32::try_from(png.len())
            .ok()
            .filter(|length| *length <= MAX_JOB_RESULT_LEN)
            .ok_or_else(|| {
                JobError::Limit(format!(
                    "the finished picture is {} MiB, over the {} MiB result limit",
                    png.len() / (1024 * 1024),
                    MAX_JOB_RESULT_LEN / (1024 * 1024)
                ))
            })?;
        let Some(pending) = self.reserve_picture(id, length, now)? else {
            return Ok(self.commit(id));
        };
        write_atomic(&self.dir.join(result_file_name(id)), png)
            .map_err(|error| JobError::Io(format!("could not save the picture: {error}")))?;
        #[cfg(test)]
        super::quota_tests::after_reservation();
        #[cfg(test)]
        self.disk.faults.pass(super::disk::faults::Point::Written);
        Ok(pending.publish(note, now))
    }

    /// The one running slot stays occupied while the write is in flight. Its record still
    /// reports no result, but both quota checks include the promised length.
    fn reserve_picture(
        &self,
        id: &JobId,
        length: u32,
        now: i64,
    ) -> Result<Option<Picture<'_>>, JobError> {
        let cancelled = self.lock().cancel_requested(id);
        if cancelled {
            self.purge_expired(now);
        }
        let mut inner = self.lock();
        let record = inner.records.get(id).ok_or(JobError::Unknown)?;
        if !inner.runs(id) || inner.writing.is_some() || inner.pending.contains_key(id) {
            return Err(JobError::State(
                "only a running job without a pending picture can publish a result".to_owned(),
            ));
        }
        if inner.cancel_requested(id) {
            inner.record_cancel(id, now);
            return Ok(None);
        }
        if !quota::fits_result(&inner, &self.limits, &record.owner, length) {
            return Err(JobError::Limit(
                "the server's job storage is full, so this picture could not be kept; delete a finished job and submit again"
                    .to_owned(),
            ));
        }
        inner.writing = Some((*id, length));
        drop(inner);
        Ok(Some(Picture {
            store: self,
            id: *id,
            length,
            published: false,
        }))
    }

    /// Ends the running job `id` as failed, with a sentence.
    pub fn finish_failed(&self, id: &JobId, note: &str, now: i64) {
        self.purge_expired(now);
        let mut inner = self.lock();
        if !inner.runs(id) || inner.writing.is_some() || inner.pending.contains_key(id) {
            return;
        }
        if inner.cancel_requested(id) {
            inner.record_cancel(id, now);
        } else {
            inner.end(id, JobState::Failed, note.to_owned(), None, now);
        }
        drop(inner);
        self.commit(id);
    }

    /// Ends the running job `id` as cancelled.
    pub fn finish_cancelled(&self, id: &JobId, now: i64) {
        self.purge_expired(now);
        let mut inner = self.lock();
        if inner.pending.contains_key(id) {
            return;
        }
        if let Some((job, flag)) = &inner.running
            && job == id
        {
            if inner.writing.is_some() {
                flag.store(true, Ordering::Release);
                return;
            }
            inner.record_cancel(id, now);
            drop(inner);
            self.commit(id);
        }
    }

    /// Takes the running job `id` back into the queue: its render ended before the job did,
    /// as `how` says. The state file keeps saying `Running` (see recovery). A cancel requested
    /// meanwhile (while the sum was being saved) ends the job as cancelled instead.
    pub fn finish_interrupted(&self, id: &JobId, how: Interruption) {
        let cancelled = self.lock().cancel_requested(id);
        if cancelled {
            self.purge_expired(super::unix_now());
        }
        let mut inner = self.lock();
        if inner.writing.is_none() && inner.runs(id) && !inner.pending.contains_key(id) {
            if inner.cancel_requested(id) {
                inner.record_cancel(id, super::unix_now());
            } else {
                inner.interrupt(id, how);
            }
            drop(inner);
            self.commit(id);
            self.wake.notify_one();
        }
    }

    /// Saves the sum of the first `done` samples per pixel of the running job `id`, whose inputs
    /// are `inputs`, so a stop or a crash continues from there (see
    /// [`Self::load_checkpoint`]).
    ///
    /// # Errors
    ///
    /// The I/O error of writing, or [`std::io::ErrorKind::InvalidData`] for a sum that could
    /// not be read back; the sum is then not known to be saved. Unless only the folder sync
    /// failed, the previous checkpoint is still the one on disk.
    pub fn save_checkpoint(
        &self,
        id: &JobId,
        inputs: &RenderIdentity,
        size: (u32, u32),
        done: u32,
        sum: &[Vec3],
    ) -> std::io::Result<()> {
        let path = self.dir.join(checkpoint_file_name(id));
        checkpoint::save(&path, inputs, size, done, sum)?;
        // The checkpoint on disk is this one now: the entries of earlier ones are done with.
        // The state file drops them with its next write.
        if let Some(record) = self.lock().records.get_mut(id) {
            record.checkpoint_losses.retain(|loss| loss.done == done);
        }
        Ok(())
    }

    /// Files `lost`, the pixels missing light in the sum of the first `done` samples per pixel,
    /// in the state file of job `id`. Called before [`Self::save_checkpoint`] writes that sum,
    /// so the checkpoint on disk always has its entry. Writes nothing for a job that never
    /// lost light.
    ///
    /// # Errors
    ///
    /// [`std::io::ErrorKind::NotFound`] for an unknown job, else the failed write of the state
    /// file; the checkpoint must then not be saved.
    pub fn save_checkpoint_losses(
        &self,
        id: &JobId,
        done: u32,
        lost: &BTreeSet<u32>,
    ) -> std::io::Result<()> {
        let mut inner = self.lock();
        let Some(record) = inner.records.get_mut(id) else {
            return Err(std::io::ErrorKind::NotFound.into());
        };
        if lost.is_empty()
            && !record
                .checkpoint_losses
                .iter()
                .any(|loss| loss.done == done)
        {
            return Ok(());
        }
        record.checkpoint_losses.retain(|loss| loss.done != done);
        if !lost.is_empty() {
            record.checkpoint_losses.push(CheckpointLoss {
                done,
                pixels: lost.clone(),
            });
        }
        let record = record.clone();
        drop(inner);
        self.disk
            .persist(id, &record)
            .map_err(|error| std::io::Error::other(error.to_string()))
    }

    /// The checkpoint of job `id` if it may be gone on from: a `size` picture of
    /// `samples_total` samples per pixel rendered from `inputs` by this recipe. `None` when
    /// there is none or it does not match; one that does not match is discarded, with the
    /// samples and the lost pixels counted for it.
    ///
    /// # Errors
    ///
    /// The I/O error of reading a file that is there; it may still be good. An error for which
    /// `is_later_format` holds for a file of a later layout, which stays.
    pub fn load_checkpoint(
        &self,
        id: &JobId,
        inputs: &RenderIdentity,
        size: (u32, u32),
        samples_total: u32,
    ) -> std::io::Result<Option<Checkpoint>> {
        let path = self.dir.join(checkpoint_file_name(id));
        let wanted = checkpoint::Resume {
            inputs: *inputs,
            size,
            samples_total,
        };
        Ok(match checkpoint::load(&path, &wanted)? {
            checkpoint::Found::Valid(mut kept) => {
                if let Some(record) = self.lock().records.get(id)
                    && let Some(loss) = record
                        .checkpoint_losses
                        .iter()
                        .find(|loss| loss.done == kept.done)
                {
                    kept.lost.clone_from(&loss.pixels);
                }
                Some(kept)
            }
            checkpoint::Found::Absent => None,
            checkpoint::Found::Invalid(why) => {
                self.discard_checkpoint(id, why);
                None
            }
            checkpoint::Found::LaterFormat => return Err(checkpoint::later_format_error()),
        })
    }

    /// Settles the checkpoint of job `id` before its render and before anyone is told of its
    /// progress: one that does not belong to the job is discarded and the job counts no saved
    /// samples. `Some` says why the job must not be rendered now.
    ///
    /// The check is the one of [`Self::load_checkpoint`] and of start-up recovery; this one also
    /// covers a queued job whose file changed after the start-up.
    pub(crate) fn settle_checkpoint(
        &self,
        id: &JobId,
        inputs: &RenderIdentity,
    ) -> Option<Interruption> {
        let (size, samples_total, claimed) = self.lock().records.get(id).map(|record| {
            (
                (record.width, record.height),
                record.samples_total,
                record.samples_done,
            )
        })?;
        let wanted = checkpoint::Resume {
            inputs: *inputs,
            size,
            samples_total,
        };
        let path = self.dir.join(checkpoint_file_name(id));
        match checkpoint::inspect(&path, &wanted) {
            Ok(checkpoint::Found::Valid(_)) => None,
            Ok(checkpoint::Found::Absent) => {
                if claimed > 0 {
                    self.discard_checkpoint(id, "the file is gone");
                }
                None
            }
            Ok(checkpoint::Found::Invalid(why)) => {
                self.discard_checkpoint(id, why);
                None
            }
            Ok(checkpoint::Found::LaterFormat) => Some(Interruption::LaterFormat),
            Err(error) => {
                tracing::warn!(
                    "jobs: could not read the checkpoint of job {}: {error}",
                    pleochroma_net::messages::job_id_hex(id)
                );
                Some(Interruption::Unreadable)
            }
        }
    }

    /// Removes the unusable checkpoint of job `id` and writes its record without what was
    /// counted for it.
    fn discard_checkpoint(&self, id: &JobId, why: &str) {
        let mut inner = self.lock();
        let Some(record) = inner.records.get_mut(id) else {
            return;
        };
        recovery::retire_checkpoint(&self.disk, id, record, why);
        let record = record.clone();
        drop(inner);
        if let Err(error) = self.disk.persist(id, &record) {
            tracing::warn!("jobs: {error}");
        }
    }
}
