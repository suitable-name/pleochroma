//! The plain types of the job store: the notes a cancelled, restarted or interrupted job
//! carries, who asked for a cancel, the limits, and the error a store call can end with.

/// The note left on a job a restart put back in the queue.
pub const RESTART_NOTE: &str =
    "The server restarted while this job was rendering, so it renders again from the start.";
/// The note left on a job a restart put back in the queue to go on from its checkpoint.
pub const RESUME_NOTE: &str =
    "The server restarted while this job was rendering, so it goes on from the last saved step.";
/// The note left on a job whose saved samples were discarded: they do not belong to the render
/// the job would get now (or the file was damaged).
pub const DISCARDED_NOTE: &str = "The saved progress of this job does not match how the server renders it, so it was discarded and the job renders again from the start.";
/// The note of a waiting job whose saved samples are in a format this build does not know.
pub const LATER_FORMAT_NOTE: &str = "The saved progress of this job is in a format this server cannot read. It is kept and the job waits: run the server that saved it, or delete the job.";
/// The note of a waiting job whose latest samples could not be saved.
pub const SAVE_FAILED_NOTE: &str = "The server could not save the latest samples of this job, so it goes on from the last saved step.";
/// The note of a waiting job whose saved samples could not be read.
pub const UNREADABLE_NOTE: &str =
    "The server could not read the saved samples of this job; it keeps them and tries again.";
/// The note of a job whose ending is not in its state file yet.
pub(super) const SAVE_PENDING_NOTE: &str = "This job has ended, but the server could not save that yet. It tries again; if the server stops first, the job may render again.";
/// The note of a job being deleted whose files would not all go.
pub(super) const REMOVING_NOTE: &str = "The server could not delete all the files of this job yet. It tries again, and what is left still counts against the storage limit.";
/// The note added to an ended job that left a file behind.
pub(super) const LEFTOVER_NOTE: &str =
    "The server could not delete a leftover file of this job yet and tries again.";
/// The note of a finished job whose picture did not match its record at start-up.
pub(super) const SET_ASIDE_NOTE: &str = "The stored picture did not match its record, so the server set it aside and cannot give it out. Delete this job and submit it again.";
/// Why a token or a job cannot be used while its files are being removed.
pub(super) const STILL_DELETING: &str =
    "files of an earlier job with this token are still being deleted; try again later";
/// The note left on a job the owner cancelled.
pub const CANCELLED_NOTE: &str = "Cancelled by its owner.";
/// The note left on a job an administrator cancelled.
pub const ADMIN_CANCELLED_NOTE: &str = "Cancelled by an administrator.";

/// Who asked for a cancel: it picks the note the job ends with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelledBy {
    /// The job's owner.
    Owner,
    /// An administrator of the server.
    Administrator,
}

impl CancelledBy {
    /// The sentence the cancelled job carries.
    #[must_use]
    pub const fn note(self) -> &'static str {
        match self {
            Self::Owner => CANCELLED_NOTE,
            Self::Administrator => ADMIN_CANCELLED_NOTE,
        }
    }
}

/// The most pixels a durable job may have (4096 x 4096): bounds the result's size.
pub const MAX_JOB_PIXELS: u64 = 4096 * 4096;

/// How many jobs, how much, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Seconds a finished job is kept after it ended.
    pub retention_secs: i64,
    /// Unfinished jobs one owner may hold.
    pub max_active_per_owner: usize,
    /// Jobs (unfinished and finished) one owner may store.
    pub max_jobs_per_owner: usize,
    /// Jobs stored in total.
    pub max_jobs: usize,
    /// Bytes (pictures and HDR maps) one owner may store.
    pub max_stored_bytes_per_owner: u64,
    /// Bytes (pictures and HDR maps) stored in total.
    pub max_stored_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            retention_secs: 7 * 24 * 3600,
            max_active_per_owner: 8,
            max_jobs_per_owner: 64,
            max_jobs: 256,
            max_stored_bytes_per_owner: 2 * 1024 * 1024 * 1024,
            max_stored_bytes: 8 * 1024 * 1024 * 1024,
        }
    }
}

/// Why a store call did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    /// No such job for this owner (missing, expired or someone else's).
    Unknown,
    /// The job is in a state that does not allow the request.
    State(String),
    /// The submission itself is invalid.
    Invalid(String),
    /// The store is full.
    Limit(String),
    /// A file could not be read or written.
    Io(String),
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unknown => f.write_str("no such job"),
            Self::State(text) | Self::Invalid(text) | Self::Limit(text) | Self::Io(text) => {
                f.write_str(text)
            }
        }
    }
}
