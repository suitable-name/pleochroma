//! How a job ends. The state file is the commit point of an ending: until it is written, the
//! job stays `Running`, keeps its HDR map, its checkpoint and the bytes of its picture, and
//! no caller is told it ended.
//!
//! The running slot is given back as soon as the ending is decided: the pending ending holds
//! everything the job still needs, and no call that works on the running job accepts one with
//! a pending ending. So one state file that cannot be written does not stop the queue; a job
//! whose own start cannot be saved waits (see `Inner::poll`).
//!
//! An ending whose write failed is kept here and written again (see
//! [`JobStore::retry_unsaved`]). Should the process end first, the state file still says
//! `Running` and recovery queues the job again from its checkpoint.

use super::{Inner, JobId, JobState, JobStore, Record, SAVE_PENDING_NOTE};
use pleochroma_net::messages::job_id_hex;

/// Whether the ending of a job is on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The state file says how the job ended.
    Saved,
    /// The state file could not be written yet; the job reads as `Running` until it is.
    Pending,
}

/// An ending that is not in the state file yet.
pub(super) struct Pending {
    /// The record to write.
    record: Record,
    /// A thread is writing it now; only that thread may finish the ending.
    in_flight: bool,
}

impl Inner {
    /// Decides how the running job `id` ends. [`JobStore::commit`] makes it real.
    pub(super) fn end(
        &mut self,
        id: &JobId,
        state: JobState,
        note: String,
        length: Option<u32>,
        now: i64,
    ) {
        let Some(live) = self.records.get(id) else {
            // A running job cannot be deleted; free the slot rather than hold it for ever.
            self.release_slot(id);
            return;
        };
        let mut record = live.clone();
        record.state = state;
        record.note = note;
        record.finished_unix = Some(now);
        record.result_len = length;
        if state == JobState::Done {
            record.samples_done = record.samples_total;
        }
        self.pending.insert(
            *id,
            Pending {
                record,
                in_flight: false,
            },
        );
        self.release_slot(id);
    }

    /// The bytes promised to job `id`'s picture that its record does not hold yet: the
    /// executor's reservation, or the length of an ending that is not saved.
    pub(super) fn reserved_bytes(&self, id: &JobId) -> u64 {
        let writing = self
            .writing
            .filter(|(job, _)| job == id)
            .map_or(0, |(_, length)| length);
        let ending = self
            .pending
            .get(id)
            .and_then(|pending| pending.record.result_len)
            .unwrap_or(0);
        u64::from(writing) + u64::from(ending)
    }

    /// Frees the running slot and the picture reservation of job `id`.
    fn release_slot(&mut self, id: &JobId) {
        if self
            .running
            .as_ref()
            .is_some_and(|(running, _)| running == id)
        {
            self.running = None;
        }
        if self.writing.is_some_and(|(job, _)| job == *id) {
            self.writing = None;
        }
    }

    /// Follows a written ending in memory and lets go of what the job no longer needs.
    fn apply(&mut self, id: &JobId) {
        let Some(Pending { record: ended, .. }) = self.pending.remove(id) else {
            return;
        };
        let Some(record) = self.records.get_mut(id) else {
            return;
        };
        record.state = ended.state;
        record.note = ended.note;
        record.finished_unix = ended.finished_unix;
        record.result_len = ended.result_len;
        record.samples_done = ended.samples_done;
        if record.state == JobState::Done {
            // The published picture replaced whatever an earlier attempt left.
            record.unpublished_len = 0;
        }
        self.disk.release(id, record);
    }
}

impl JobStore {
    /// Writes the pending ending of job `id`, without the store lock. [`Ending::Saved`] also
    /// when nothing is pending.
    pub(super) fn commit(&self, id: &JobId) -> Ending {
        let mut inner = self.lock();
        let Some(pending) = inner.pending.get_mut(id) else {
            return Ending::Saved;
        };
        if pending.in_flight {
            return Ending::Pending;
        }
        pending.in_flight = true;
        let record = pending.record.clone();
        drop(inner);

        #[cfg(test)]
        self.disk.faults.pass(super::disk::faults::Point::Commit);
        let saved = self.disk.persist(id, &record);

        let mut inner = self.lock();
        if let Err(error) = saved {
            tracing::warn!(
                "jobs: {error}; the end of job {} is saved again later",
                job_id_hex(id)
            );
            if let Some(pending) = inner.pending.get_mut(id) {
                pending.in_flight = false;
            }
            if let Some(live) = inner.records.get_mut(id) {
                SAVE_PENDING_NOTE.clone_into(&mut live.note);
            }
            return Ending::Pending;
        }
        inner.apply(id);
        drop(inner);
        self.wake.notify_all();
        Ending::Saved
    }

    /// Writes again the endings whose write failed (a full disk). Returns the jobs that ended
    /// now. The executor calls it between jobs, while it waits and when it stops.
    pub fn retry_unsaved(&self) -> Vec<JobId> {
        self.unsaved_ids()
            .into_iter()
            .filter(|id| self.commit(id) == Ending::Saved)
            .collect()
    }

    /// The jobs whose ending waits to be written. A list of its own: each commit takes the
    /// store's lock again.
    fn unsaved_ids(&self) -> Vec<JobId> {
        self.lock().pending.keys().copied().collect()
    }
}
