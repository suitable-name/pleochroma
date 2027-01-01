//! Admission and publication of a new job. Only submissions of the same token wait for one
//! another. The job, map and final state file can all be written without the store lock.

use super::{
    Admission, Inner, JobError, JobId, JobInfo, JobState, JobStore, JobSubmit, Record,
    cleanup::abandoned, derive_job_id, job_file, quota, store_files, to_text, unix_now,
};
use crate::blocks::lock::wait_while;
use std::{fs, path::Path};

/// An existing job needs neither validation nor a new upload.
pub(in crate::jobs) enum Start<'a> {
    Existing(Box<JobInfo>),
    New(Submission<'a>),
}

/// Claim the token before validation, then reserve space before writing. On any failure
/// (including unwinding), remove unpublished files before releasing the token and its space.
pub(in crate::jobs) struct Submission<'a> {
    store: &'a JobStore,
    owner: &'a str,
    request: &'a JobSubmit,
    id: JobId,
    reserved: bool,
}

impl Drop for Submission<'_> {
    fn drop(&mut self) {
        if self.reserved {
            let record = abandoned(self.owner, self.request, unix_now());
            self.store.roll_back(&self.id, record);
        }
        let mut inner = self.store.lock();
        inner.submitting.remove(&self.id);
        inner.tokens.remove(&self.id);
        drop(inner);
        self.store.submission_done.notify_all();
    }
}

impl Submission<'_> {
    pub(in crate::jobs) fn submit(
        mut self,
        asset: Option<&Path>,
        now: i64,
    ) -> Result<JobInfo, JobError> {
        let (store, id, owner, request) = (self.store, self.id, self.owner, self.request);
        // A new job is refused as it was asked for, before anything is written; only a job
        // that is already stored is read without an option its lighting does not take.
        request.scene.validate().map_err(JobError::Invalid)?;
        let text = to_text(&job_file(&id, request, now)?)
            .map_err(|error| JobError::Invalid(error.to_string()))?;
        let incoming = match asset {
            Some(path) => fs::metadata(path).map(|meta| meta.len()).map_err(|error| {
                JobError::Io(format!("could not read the HDR map of the job: {error}"))
            })?,
            None => 0,
        };
        store.purge_expired(now);
        let mut inner = store.lock();
        store.reserve_submission(&mut inner, id, owner, incoming)?;
        self.reserved = true;
        drop(inner);

        #[cfg(test)]
        super::quota_tests::after_reservation();
        #[cfg(test)]
        store.disk.faults.pass(super::disk::faults::Point::Reserved);
        let asset_len = store_files(&store.dir, &id, &text, asset)?;
        self.publish(Record {
            owner: owner.to_owned(),
            state: JobState::Queued,
            samples_done: 0,
            samples_total: request.samples,
            width: request.scene.width,
            height: request.scene.height,
            label: request.label.clone(),
            created_unix: now,
            finished_unix: None,
            result_len: None,
            note: String::new(),
            asset_len,
            unpublished_len: 0,
            removing: false,
            leftover: false,
            checkpoint_losses: Vec::new(),
        })
    }

    fn publish(mut self, record: Record) -> Result<JobInfo, JobError> {
        let store = self.store;
        let id = self.id;
        // The cache file could have been replaced between metadata and hard_link/copy.
        // Adjust the reservation before writing the state file, the durable commit point.
        {
            let mut inner = store.lock();
            if inner.submitting[&id].bytes != record.asset_len {
                store.reserve_submission(&mut inner, id, &record.owner, record.asset_len)?;
            }
        }
        store.disk.persist(&id, &record)?;
        let info = store.info(&id, &record);
        // The claim on the victims stays in `submitting` until they are gone.
        let failed = store.evict_for(&id);
        let mut inner = store.lock();
        inner.submitting.remove(&id);
        let stuck = failed || inner.records.values().any(|kept| kept.removing);
        // Bytes a failed removal still holds were never this job's to use.
        if stuck && !quota::still_fits(&inner, &store.limits, &record.owner, record.asset_len) {
            drop(inner);
            return Err(JobError::Io(
                "an older job could not be deleted to make room, so this job was not stored"
                    .to_owned(),
            ));
        }
        inner.records.insert(id, record);
        inner.queue.push_back(id);
        self.reserved = false;
        drop(inner);
        store.wake.notify_one();
        Ok(info)
    }
}

impl JobStore {
    /// Serialize only identical tokens, including the service's quota and cache checks.
    pub(in crate::jobs) fn begin_submission<'a>(
        &'a self,
        owner: &'a str,
        request: &'a JobSubmit,
    ) -> Result<Start<'a>, JobError> {
        let id = derive_job_id(owner, &request.client_token);
        let mut inner = wait_while(&self.submission_done, self.lock(), |inner| {
            let waiting = inner.tokens.contains(&id);
            #[cfg(test)]
            if waiting {
                super::quota_tests::waiting_for_token();
            }
            waiting
        });
        inner.tokens.insert(id);
        drop(inner);
        // Dropping this releases the token, on every way out below.
        let pending = Submission {
            store: self,
            owner,
            request,
            id,
            reserved: false,
        };
        self.free_token(&id)?;
        let inner = self.lock();
        let existing = inner
            .records
            .get(&id)
            .map(|record| (record.owner == owner, self.info(&id, record)));
        drop(inner);
        if let Some((mine, info)) = existing {
            return if mine {
                Ok(Start::Existing(Box::new(info)))
            } else {
                Err(JobError::Invalid("that job token is not usable".to_owned()))
            };
        }
        #[cfg(test)]
        super::quota_tests::before_validation();
        Ok(Start::New(pending))
    }

    fn reserve_submission(
        &self,
        inner: &mut Inner,
        id: JobId,
        owner: &str,
        bytes: u64,
    ) -> Result<(), JobError> {
        let evict = match quota::admit(inner, &self.limits, owner, bytes, Some(&id)) {
            Admission::Admit(evict) => evict,
            Admission::Refuse(message) => return Err(JobError::Limit(message)),
        };
        inner.submitting.insert(
            id,
            quota::Submission {
                owner: owner.to_owned(),
                bytes,
                evict,
            },
        );
        Ok(())
    }

    /// [`Self::submit`] for a job lit by an HDR map: `asset` is the map's file in the asset
    /// cache. The job keeps its own name for it (see the module docs).
    ///
    /// # Errors
    ///
    /// As [`Self::submit`]; [`JobError::Io`] also when the map's file cannot be linked or
    /// copied (it left the cache meanwhile).
    pub fn submit_with_asset(
        &self,
        owner: &str,
        request: &JobSubmit,
        asset: Option<&Path>,
        now: i64,
    ) -> Result<JobInfo, JobError> {
        match self.begin_submission(owner, request)? {
            Start::Existing(info) => Ok(*info),
            Start::New(pending) => pending.submit(asset, now),
        }
    }
}
