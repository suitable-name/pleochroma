//! The durable job store: one directory of files, one set per job.
//!
//! ```text
//! <id>.job.json     the frozen job (`pleochroma_render_jobs::RenderJobFile`), written once
//! <id>.state.json   owner, state, progress, timestamps, note -- rewritten on every change
//! <id>.removing.json  the state file of a job being deleted, renamed (see `cleanup`)
//! <id>.hdr          the HDR map of a job lit by one, kept until the job ends
//! <id>.png          the result, once the job is done
//! <id>.acc          the checkpoint of a job that was rendering, until it ends
//! quarantine/       the files of a job that did not read at start-up
//! ```
//!
//! `<id>` is the 32-hex job id. The job file is the desktop render queue's still-picture job,
//! so the same validation (`RenderJobFile::validate`) and the same states
//! (`pleochroma_render_jobs::JobState`) apply. The owner and progress live in the state file,
//! the commit point of a submission: a job file without one (a crash between the two writes)
//! is removed at start-up. It is also the commit point of an ending (see `commit`): a job is
//! reported as ended only once its state file says so. A file that cannot be removed stays
//! counted until it is (see `cleanup`).
//!
//! # The job owns its HDR map
//!
//! A job lit by an HDR map keeps its own name for the map's file (a hard link of the asset
//! cache's file, a copy where linking is impossible) from the submission until the job ends.
//! The asset cache may evict its copy meanwhile; the job still renders. The map's bytes count
//! against the store's byte budget, not the cache's.
//!
//! # Recovery
//!
//! See [`recovery`]. A job that was `Running` or `Paused` when the server stopped goes back to
//! `Queued` with an explanatory note: from the samples its checkpoint (`<id>.acc`, saved by the
//! executor every few slices and when it is told to stop) holds, or from sample 0 without one
//! (a render is deterministic, so the picture is the same). A checkpoint is gone on from only
//! under the render it was saved by (see [`checkpoint`]). `Done` jobs whose PNG is missing
//! or does not match the recorded length become `Failed`, a picture that does not match being
//! moved to the quarantine folder. Other terminal states are left as they are. A store written
//! by a NEWER build is refused, not read; a job whose files do not read is moved to the
//! quarantine folder, never deleted.
//!
//! # Retention and limits
//!
//! A terminal job is deleted [`Limits::retention_secs`] after it ended. Limits are counted per
//! owner and in total (see [`quota`]): unfinished jobs ([`Limits::max_active_per_owner`]),
//! stored jobs ([`Limits::max_jobs_per_owner`], [`Limits::max_jobs`]) and stored bytes
//! ([`Limits::max_stored_bytes_per_owner`], [`Limits::max_stored_bytes`]). A submission that
//! reaches a limit first makes room by deleting the SAME owner's oldest finished jobs; it is
//! refused only when the owner has none to give up. The executor serves the owners in turn.

mod checkpoint;
mod cleanup;
mod commit;
mod disk;
mod executor;
mod job_file;
mod job_files_io;
mod losses;
mod quota;
mod recovery;
mod state_file;
mod submission;
mod types;

pub(super) use checkpoint::is_later_format;
pub use checkpoint::{Checkpoint, RenderIdentity};
pub use commit::Ending;
pub(super) use submission::Start;
pub use types::{
    ADMIN_CANCELLED_NOTE, CANCELLED_NOTE, CancelledBy, DISCARDED_NOTE, JobError, LATER_FORMAT_NOTE,
    Limits, MAX_JOB_PIXELS, RESTART_NOTE, RESUME_NOTE, SAVE_FAILED_NOTE, UNREADABLE_NOTE,
};

use super::render::Interruption;
use cleanup::Orphan;
use commit::Pending;
use disk::Disk;
use job_file::job_file;
use job_files_io::store_files;
use pleochroma_net::messages::{
    JobId, JobInfo, JobPhase, JobSubmit, MAX_JOB_LIST, derive_job_id, job_id_hex,
};
use pleochroma_render_jobs::{
    JobState, RenderJobFile,
    codec::{ReadNotes, from_text_with_notes},
    to_text,
};
use quota::Admission;
use recovery::Recovered;
use state_file::{Record, asset_file_name, checkpoint_file_name, job_file_name, result_file_name};
#[cfg(test)]
use std::time::Duration;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
};
use types::{LEFTOVER_NOTE, REMOVING_NOTE, SAVE_PENDING_NOTE, STILL_DELETING};

/// A job handed to the executor.
#[derive(Debug, Clone)]
pub struct Claim {
    /// The job.
    pub id: JobId,
    /// Raised when the owner cancels the running job.
    pub cancel: Arc<AtomicBool>,
}

/// What [`Inner::poll`] found.
enum Poll {
    /// The executor was asked to stop.
    Stop,
    /// A job was marked running.
    Claimed(Claim),
    /// Nothing waits.
    Empty,
}

struct Inner {
    records: BTreeMap<JobId, Record>,
    queue: VecDeque<JobId>,
    running: Option<(JobId, Arc<AtomicBool>)>,
    /// Bytes reserved by the executor until its picture is published or rolled back.
    writing: Option<(JobId, u32)>,
    /// Tokens undergoing validation or publication. Only duplicate requests wait on them.
    tokens: BTreeSet<JobId>,
    /// Submissions whose files are being written outside the store lock.
    submitting: BTreeMap<JobId, quota::Submission>,
    /// Who cancelled the running job, once someone did: the note it ends with.
    cancelled_by: CancelledBy,
    /// Set by [`JobStore::request_stop`] under the lock, so a waiting executor cannot miss it.
    stopped: bool,
    /// Counts claims; the turn number of an owner's last claim is in `served`.
    turn: u64,
    served: HashMap<String, u64>,
    /// Endings that are not in their state files yet (see `commit`).
    pending: BTreeMap<JobId, Pending>,
    /// The job folder, for the file work of an ending and of a discarded picture.
    disk: Disk,
    /// Jobs (and ids of stray files) whose files a removal or a retry pass is working on
    /// outside the lock.
    cleaning: BTreeSet<JobId>,
    /// The last job a retry pass tried, so one that stays stuck does not starve the others.
    cleanup_cursor: Option<JobId>,
    /// Files that belong to no job and would not go.
    orphans: Vec<Orphan>,
}

/// The durable job store (see the module docs).
pub struct JobStore {
    dir: PathBuf,
    disk: Disk,
    limits: Limits,
    inner: Mutex<Inner>,
    wake: Condvar,
    submission_done: Condvar,
    /// Told when a removal carried out without the lock is over.
    removal_done: Condvar,
}

const fn terminal(state: JobState) -> bool {
    matches!(
        state,
        JobState::Done | JobState::Failed | JobState::Cancelled
    )
}

const fn phase(state: JobState) -> JobPhase {
    match state {
        JobState::Queued | JobState::Paused => JobPhase::Queued,
        JobState::Running => JobPhase::Running,
        JobState::Done => JobPhase::Done,
        JobState::Failed => JobPhase::Failed,
        JobState::Cancelled => JobPhase::Cancelled,
    }
}

/// The current time in unix seconds.
#[must_use]
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
        })
}

impl Inner {
    /// The next step of the executor: stop, claim a job, or find nothing.
    ///
    /// Nothing is claimed while a job still renders (the store has one running slot) or while
    /// `lane_on` says the render lane is off. `lane_on` is asked here, under the store lock, so
    /// no job can be claimed after the lane was switched off.
    ///
    /// A job whose start cannot be written to its state file is not claimed: its end could
    /// not be written either. It stays queued for a later poll while the others get their
    /// turn; each poll tries a job at most once.
    fn poll(&mut self, stop: &AtomicBool, lane_on: &dyn Fn() -> bool) -> Poll {
        if self.stopped || stop.load(Ordering::Acquire) {
            return Poll::Stop;
        }
        if self.running.is_some() || !lane_on() {
            return Poll::Empty;
        }
        let mut unsaved = Vec::new();
        let mut found = Poll::Empty;
        while let Some(index) = quota::pick_next(&self.queue, &self.records, &self.served) {
            let Some(id) = self.queue.remove(index) else {
                break;
            };
            let Some(record) = self.records.get_mut(&id) else {
                continue;
            };
            if record.state != JobState::Queued {
                continue;
            }
            let mut started = record.clone();
            started.state = JobState::Running;
            if let Err(error) = self.disk.persist(&id, &started) {
                tracing::warn!(
                    "jobs: job {} waits: that it runs cannot be saved: {error}",
                    job_id_hex(&id)
                );
                unsaved.push(id);
                continue;
            }
            record.state = JobState::Running;
            self.note_served(&started.owner);
            let cancel = Arc::new(AtomicBool::new(false));
            self.running = Some((id, Arc::clone(&cancel)));
            self.cancelled_by = CancelledBy::Owner;
            found = Poll::Claimed(Claim { id, cancel });
            break;
        }
        self.queue.extend(unsaved);
        found
    }

    /// Remembers that `owner` was served now, and forgets owners that hold no job any more.
    fn note_served(&mut self, owner: &str) {
        self.turn += 1;
        self.served.insert(owner.to_owned(), self.turn);
        let held: HashSet<&str> = self
            .records
            .values()
            .map(|record| record.owner.as_str())
            .collect();
        self.served.retain(|name, _| held.contains(name.as_str()));
    }

    /// Takes the running job `id` back into the queue. Its `samples_done` becomes what a later
    /// run can go on from, which `how` names; a render that never traced keeps what the job
    /// had. Its state file keeps saying `Running`, which is what recovery turns into a resume
    /// from the checkpoint should the process end before the job runs again.
    ///
    /// The job goes to the front of the queue, except one whose checkpoint could not be read or
    /// is in a later format: it goes to the back, so it does not hold up the others.
    fn interrupt(&mut self, id: &JobId, how: Interruption) {
        if self
            .running
            .as_ref()
            .is_some_and(|(running, _)| running == id)
        {
            self.running = None;
        }
        if let Some(record) = self.records.get_mut(id)
            && record.state == JobState::Running
        {
            record.state = JobState::Queued;
            match how {
                Interruption::NotStarted => {}
                Interruption::Saved { saved } => {
                    record.samples_done = saved.min(record.samples_total);
                    if [SAVE_FAILED_NOTE, UNREADABLE_NOTE, LATER_FORMAT_NOTE]
                        .contains(&record.note.as_str())
                    {
                        record.note.clear();
                    }
                }
                Interruption::SaveFailed { saved } => {
                    record.samples_done = saved.min(record.samples_total);
                    SAVE_FAILED_NOTE.clone_into(&mut record.note);
                }
                Interruption::Unreadable => UNREADABLE_NOTE.clone_into(&mut record.note),
                Interruption::LaterFormat => {
                    record.samples_done = 0;
                    LATER_FORMAT_NOTE.clone_into(&mut record.note);
                }
            }
            if matches!(how, Interruption::Unreadable | Interruption::LaterFormat) {
                self.queue.push_back(*id);
            } else {
                self.queue.push_front(*id);
            }
        }
    }
}

impl JobStore {
    /// The limits this store runs under (the retention, the job counts and the byte budget in
    /// force, whatever the settings or the environment say now).
    #[must_use]
    pub const fn limits(&self) -> Limits {
        self.limits
    }

    /// Opens (creating it if needed) the store at `dir` and recovers what a previous run left
    /// (see [`recovery`]).
    ///
    /// # Errors
    ///
    /// The I/O error if `dir` cannot be created or listed or a job's files cannot be set
    /// aside; [`std::io::ErrorKind::InvalidData`] when a state file or job file was written by
    /// a newer build (the store is then left exactly as it is).
    pub fn open(dir: &Path, limits: Limits, now: i64) -> std::io::Result<Self> {
        fs::create_dir_all(dir)?;
        Self::open_on(Disk::new(dir), limits, now)
    }

    /// [`Self::open`] on a folder that exists, through `disk`.
    fn open_on(disk: Disk, limits: Limits, now: i64) -> std::io::Result<Self> {
        let Recovered {
            records,
            mut waiting,
            orphans,
        } = recovery::recover(&disk, now)?;
        waiting.sort_unstable();
        let store = Self {
            dir: disk.dir().to_path_buf(),
            disk: disk.clone(),
            limits,
            inner: Mutex::new(Inner {
                records,
                queue: waiting.into_iter().map(|(_, id)| id).collect(),
                running: None,
                writing: None,
                tokens: BTreeSet::new(),
                submitting: BTreeMap::new(),
                cancelled_by: CancelledBy::Owner,
                stopped: false,
                turn: 0,
                served: HashMap::new(),
                pending: BTreeMap::new(),
                disk,
                cleaning: BTreeSet::new(),
                cleanup_cursor: None,
                orphans,
            }),
            wake: Condvar::new(),
            submission_done: Condvar::new(),
            removal_done: Condvar::new(),
        };
        store.purge_expired(now);
        Ok(store)
    }

    /// The directory the store lives in.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Tells the executor to stop: a waiting [`Self::claim_next`] returns `None` now and every
    /// later one at once. The flag is set under the store lock, which a claim holds from its
    /// check to its wait, so the request cannot fall between the two.
    pub fn request_stop(&self) {
        self.lock().stopped = true;
        self.wake.notify_all();
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        crate::blocks::lock::lock(&self.inner)
    }

    fn info(&self, id: &JobId, record: &Record) -> JobInfo {
        JobInfo {
            job_id: *id,
            phase: phase(record.state),
            samples_done: record.samples_done,
            samples_total: record.samples_total,
            width: record.width,
            height: record.height,
            label: record.label.clone(),
            created_unix: record.created_unix,
            finished_unix: record.finished_unix,
            expires_unix: record
                .finished_unix
                .map(|finished| finished.saturating_add(self.limits.retention_secs)),
            result_len: record.result_len,
            note: shown_note(record),
        }
    }

    /// Stores a new job for `owner`, or returns the one this token already made.
    ///
    /// # Errors
    ///
    /// [`JobError::Invalid`] for a submission the job file rules refuse, [`JobError::Limit`]
    /// when the owner or the store is full, [`JobError::Io`] when the files cannot be written.
    pub fn submit(&self, owner: &str, request: &JobSubmit, now: i64) -> Result<JobInfo, JobError> {
        self.submit_with_asset(owner, request, None, now)
    }

    /// Whether `owner` may store one more job now: the limits of [`Self::submit`] checked on
    /// their own, so a submission that the store would refuse is refused before the client
    /// uploads anything for it. Expired jobs are purged first; the owner's own oldest finished
    /// jobs count as room, as they do at the submission.
    ///
    /// # Errors
    ///
    /// [`JobError::Limit`] with the sentence the submission would give.
    pub fn check_room(&self, owner: &str, now: i64) -> Result<(), JobError> {
        self.purge_expired(now);
        let inner = self.lock();
        let admission = quota::admit(&inner, &self.limits, owner, 0, None);
        drop(inner);
        match admission {
            Admission::Admit(_) => Ok(()),
            Admission::Refuse(message) => Err(JobError::Limit(message)),
        }
    }

    /// How `owner`'s job stands.
    ///
    /// # Errors
    ///
    /// [`JobError::Unknown`].
    pub fn status(&self, owner: &str, id: &JobId) -> Result<JobInfo, JobError> {
        let inner = self.lock();
        let record = owned(&inner, owner, id)?;
        let info = self.info(id, record);
        drop(inner);
        Ok(info)
    }

    /// A job of any owner: its owner key and how it stands. `None` for an unknown job. For the
    /// coordinator's own bookkeeping (its activity feed); a viewer never sees another owner's job.
    #[must_use]
    pub fn describe(&self, id: &JobId) -> Option<(String, JobInfo)> {
        let inner = self.lock();
        let record = inner.records.get(id)?;
        let described = (record.owner.clone(), self.info(id, record));
        drop(inner);
        Some(described)
    }

    /// Every stored job of every owner with its owner key, newest first, all taken under the
    /// store's one lock. For the coordinator's administrator view; a viewer never sees another
    /// owner's job.
    #[must_use]
    pub fn list_all(&self) -> Vec<(String, JobInfo)> {
        let inner = self.lock();
        let mut jobs: Vec<(String, JobInfo)> = inner
            .records
            .iter()
            .map(|(id, record)| (record.owner.clone(), self.info(id, record)))
            .collect();
        drop(inner);
        jobs.sort_by(|(_, a), (_, b)| {
            b.created_unix
                .cmp(&a.created_unix)
                .then_with(|| a.job_id.cmp(&b.job_id))
        });
        jobs
    }

    /// `owner`'s jobs, newest first, at most [`MAX_JOB_LIST`].
    #[must_use]
    pub fn list(&self, owner: &str) -> Vec<JobInfo> {
        let inner = self.lock();
        let mut jobs: Vec<JobInfo> = inner
            .records
            .iter()
            .filter(|(_, record)| record.owner == owner)
            .map(|(id, record)| self.info(id, record))
            .collect();
        drop(inner);
        jobs.sort_by(|a, b| {
            b.created_unix
                .cmp(&a.created_unix)
                .then_with(|| a.job_id.cmp(&b.job_id))
        });
        jobs.truncate(MAX_JOB_LIST);
        jobs
    }

    /// The job the executor renders now. A job whose ending is not saved yet still reads as
    /// running, but nothing renders it.
    #[must_use]
    pub fn rendering(&self) -> Option<JobId> {
        self.lock().running.as_ref().map(|(id, _)| *id)
    }

    /// Stops `owner`'s queued or running job.
    ///
    /// # Errors
    ///
    /// [`JobError::Unknown`], or [`JobError::State`] when the job already ended.
    pub fn cancel(&self, owner: &str, id: &JobId, now: i64) -> Result<JobInfo, JobError> {
        self.cancel_by(owner, id, CancelledBy::Owner, now)
    }

    /// Stops `owner`'s queued or running job on behalf of `by`: the job's note says who.
    ///
    /// # Errors
    ///
    /// As [`JobStore::cancel`].
    pub fn cancel_by(
        &self,
        owner: &str,
        id: &JobId,
        by: CancelledBy,
        now: i64,
    ) -> Result<JobInfo, JobError> {
        let mut inner = self.lock();
        let state = owned(&inner, owner, id)?.state;
        if inner.pending.contains_key(id) {
            return Err(JobError::State(
                "the job has already ended; the server is still saving that".to_owned(),
            ));
        }
        match state {
            JobState::Running => {
                if let Some((running, flag)) = &inner.running
                    && running == id
                {
                    flag.store(true, Ordering::Release);
                    inner.cancelled_by = by;
                }
            }
            JobState::Queued | JobState::Paused => {
                // The new state is written first: when that fails nothing changed, in memory
                // or on disk, and the cancel can be asked again.
                let mut record = owned(&inner, owner, id)?.clone();
                record.state = JobState::Cancelled;
                record.finished_unix = Some(now);
                by.note().clone_into(&mut record.note);
                self.disk.persist(id, &record)?;
                self.disk.release(id, &mut record);
                inner.queue.retain(|queued| queued != id);
                inner.records.insert(*id, record);
            }
            JobState::Done | JobState::Failed | JobState::Cancelled => {
                return Err(JobError::State(
                    "only a waiting or running job can be cancelled".to_owned(),
                ));
            }
        }
        let record = owned(&inner, owner, id)?;
        let info = self.info(id, record);
        drop(inner);
        Ok(info)
    }

    /// `owner`'s finished picture.
    ///
    /// # Errors
    ///
    /// [`JobError::Unknown`], [`JobError::State`] when the job is not `Done`, or
    /// [`JobError::Io`] when the file cannot be read.
    pub fn result(&self, owner: &str, id: &JobId) -> Result<(JobInfo, Vec<u8>), JobError> {
        // The file is opened under the lock that reads the record. A delete and a resubmission
        // of the token replace the name, never the bytes behind this handle.
        let (info, file) = {
            let inner = self.lock();
            let record = owned(&inner, owner, id)?;
            if record.state != JobState::Done {
                return Err(JobError::State(format!(
                    "the job is {}, not done",
                    phase(record.state).label().to_lowercase()
                )));
            }
            let info = self.info(id, record);
            let file = fs::File::open(self.dir.join(result_file_name(id)));
            drop(inner);
            (info, file)
        };
        #[cfg(test)]
        self.disk.faults.pass(disk::faults::Point::Read);
        let mut bytes = Vec::new();
        file.and_then(|mut file| file.read_to_end(&mut bytes))
            .map_err(|error| JobError::Io(format!("could not read the picture: {error}")))?;
        if info.result_len.map(|length| length as usize) != Some(bytes.len()) {
            return Err(JobError::Io(
                "the stored picture differs from its record".to_owned(),
            ));
        }
        Ok((info, bytes))
    }

    /// The frozen job file of `id` (the executor's input), and what reading it switched off: a
    /// job stored under the Grading tray with a tray option is rendered without it. The stored
    /// file is not rewritten.
    ///
    /// # Errors
    ///
    /// A sentence if the file cannot be read or no longer validates.
    pub fn load_job(&self, id: &JobId) -> Result<(RenderJobFile, ReadNotes), String> {
        let text = fs::read_to_string(self.dir.join(job_file_name(id)))
            .map_err(|error| format!("the job file could not be read: {error}"))?;
        from_text_with_notes(&text).map_err(|error| error.to_string())
    }

    /// The bytes of the HDR map the job `id` owns (see the module docs), or `None` for a job
    /// without one (a job stored before jobs kept their maps, or not lit by one). The caller
    /// checks the bytes against the hash the scene names.
    #[must_use]
    pub fn load_asset(&self, id: &JobId) -> Option<Vec<u8>> {
        fs::read(self.dir.join(asset_file_name(id))).ok()
    }

    /// The bytes the stored jobs hold (pictures and the HDR maps jobs own). The quota checks
    /// also include pending writes. Checkpoints and files in quarantine do not count.
    #[must_use]
    pub fn stored_bytes(&self) -> u64 {
        let inner = self.lock();
        let all = quota::bytes_held(&inner.records, "").1 + inner.orphan_bytes();
        drop(inner);
        all
    }
}

/// The note of `record` as its owner reads it: a file that would not go is said.
fn shown_note(record: &Record) -> String {
    if record.removing {
        REMOVING_NOTE.to_owned()
    } else if !record.leftover {
        record.note.clone()
    } else if record.note.is_empty() {
        LEFTOVER_NOTE.to_owned()
    } else {
        format!("{} {LEFTOVER_NOTE}", record.note)
    }
}

fn owned<'a>(inner: &'a Inner, owner: &str, id: &JobId) -> Result<&'a Record, JobError> {
    inner
        .records
        .get(id)
        .filter(|record| record.owner == owner)
        .ok_or(JobError::Unknown)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recovery_tests;

#[cfg(test)]
mod quota_tests;

#[cfg(test)]
mod checkpoint_tests;

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod publication_tests;

#[cfg(test)]
mod cleanup_tests;

#[cfg(test)]
mod deletion_tests;

#[cfg(test)]
mod sizes_tests;

#[cfg(test)]
mod fetch_tests;
