//! The state file the command-line tools share, and the protocol for using it.
//!
//! Every tool that asks for a release goes through two steps. [`claim_attempt`] reads the record,
//! decides whether a request is due and writes the start of the request with a new attempt
//! number, all under a lock that other processes respect. The request then runs without the
//! lock. [`Claim::complete`] takes the lock again and records the answer only while its attempt
//! number is still the latest one. The operating system releases the lock of a process that
//! ends, so a killed tool locks nobody out.
//!
//! A lock is released by unlocking it, not only by closing its file: a child process that
//! another thread is just starting holds the open file for a moment too, and the lock would
//! stay held with it.

use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::SystemTime,
};

use semver::Version;
use serde::{Deserialize, Serialize};

use super::{ATTEMPT_RETRY_SECS, Release, interval_elapsed, newer, release_from_tag};

/// Seconds after which a temporary file of a save is taken for left behind by a tool that ended
/// while saving (a save takes milliseconds).
const STALE_TEMPORARY_SECS: u64 = 60;

/// What a command-line tool remembers between runs.
///
/// It holds when the tool last asked GitHub, when it last started a request and which tag it
/// saw, so the notice is printed from this record and the request is made once a day.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliCheckState {
    /// Unix seconds of the last request that came back (successful or not); 0 = never.
    pub last_check_unix: u64,
    /// Unix seconds of the start of the last request, written before the request thread starts;
    /// 0 = never.
    pub last_attempt_unix: u64,
    /// The number of the last started request, one higher with every start; an answer counts only
    /// while its number is this one. 0 in a file written before the number existed.
    pub attempt_id: u64,
    /// The tag of the latest release the last successful request saw (`v0.7.3`).
    pub last_seen_tag: Option<String>,
}

/// Whether [`ATTEMPT_RETRY_SECS`] have passed since `last_attempt_unix` (a clock set back counts
/// as passed).
const fn attempt_elapsed(last_attempt_unix: u64, now_unix: u64) -> bool {
    now_unix < last_attempt_unix || now_unix - last_attempt_unix >= ATTEMPT_RETRY_SECS
}

impl CliCheckState {
    /// Whether a request is due at `now_unix`: at least [`CHECK_INTERVAL_SECS`] since the last
    /// request that came back and at least [`ATTEMPT_RETRY_SECS`] since the last start of one (a
    /// clock set back counts as due).
    ///
    /// [`CHECK_INTERVAL_SECS`]: super::CHECK_INTERVAL_SECS
    #[must_use]
    pub const fn is_due(&self, now_unix: u64) -> bool {
        interval_elapsed(self.last_check_unix, now_unix)
            && attempt_elapsed(self.last_attempt_unix, now_unix)
    }

    /// The remembered release when it is newer than `current`; no request is made.
    #[must_use]
    pub fn cached_release(&self, current: &Version) -> Option<Release> {
        let release = release_from_tag(self.last_seen_tag.as_deref()?)?;
        newer(current, release)
    }

    /// Reads the record at `path`; a missing or unreadable file gives the empty record (check
    /// due, nothing seen).
    #[must_use]
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    /// Writes the record to `path` through a uniquely named temporary file next to it, so a
    /// reader sees the old record or the new one. A tool that ends while saving can leave the
    /// temporary file; the next due check removes such files once they are a minute old.
    ///
    /// Only the protocol of this module writes the file of a running tool.
    pub(super) fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = serde_json::to_string(self)?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temporary = temporary_path(path);
        std::fs::write(&temporary, text)?;
        std::fs::rename(&temporary, path).inspect_err(|_| {
            // The rename error is the one reported; a left-over file is removed later anyway.
            let _ = std::fs::remove_file(&temporary);
        })
    }
}

/// The open lock file of a record. Dropping it unlocks it, also while another handle of the
/// same open file lives.
pub struct LockFile(pub File);

impl Drop for LockFile {
    fn drop(&mut self) {
        // A file that was never locked, or a failed unlock, is dealt with by the close.
        let _ = self.0.unlock();
    }
}

/// Opens (and creates) the lock file next to the record at `path`. It is never removed: removing
/// a lock file lets two processes hold "the" lock on two different files.
pub fn open_lock(path: &Path) -> std::io::Result<LockFile> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))
        .map(LockFile)
}

/// The right to record the answer of one started request.
#[derive(Debug, Clone, Copy)]
pub struct Claim {
    /// The attempt number written to the record.
    id: u64,
    /// The time of the start written to the record.
    at: u64,
}

/// What became of the answer of a request.
pub enum Completion {
    /// It was the latest attempt; the record holds it (unless the write failed, then the claim
    /// stays on disk and the request is made again after the retry interval).
    Counted,
    /// A later request started in the meantime; this is the record as it stands, unchanged.
    Replaced(CliCheckState),
    /// The record could not be locked, so the answer cannot be compared with it and is dropped.
    Unverified,
}

impl Claim {
    /// Records the answer of this attempt: the time of its start as the last check and, for a
    /// successful request, the tag it saw. Waits for another process that is reading or writing
    /// the record (never for its request), so call it from the request thread.
    pub fn complete(self, path: &Path, seen_tag: Option<&str>) -> Completion {
        let Ok(lock) = open_lock(path) else {
            return Completion::Unverified;
        };
        if lock.0.lock().is_err() {
            return Completion::Unverified;
        }
        let mut record = CliCheckState::load(path);
        if record.attempt_id != self.id || record.last_attempt_unix != self.at {
            return Completion::Replaced(record);
        }
        record.last_check_unix = self.at;
        if let Some(tag) = seen_tag {
            record.last_seen_tag = Some(tag.to_owned());
        }
        // A failed write leaves the claim on disk (see `Completion::Counted`).
        let _ = record.save(path);
        Completion::Counted
    }
}

/// Reads the record at `path` and, when a request is due, claims it: the start and a new attempt
/// number are on disk before this returns. Never waits for another process.
///
/// `clock` gives Unix seconds. It is read once for the cheap look at the record and again with
/// the lock held: the second time decides and is written, so a caller that stalled after its
/// first look cannot claim with a time older than a claim made meanwhile.
///
/// Returns the record as last read (for the cached notice) and the claim of the caller that may
/// make the request. There is no claim when nothing is due, when another process holds the lock
/// (it is claiming or recording) or when the folder cannot be locked or written, because a start
/// that is not on record would be repeated by the next tool.
///
/// `before_claim` runs between the decision and the write, with the lock held; tests stop a
/// process there.
pub fn claim_attempt(
    path: &Path,
    clock: impl Fn() -> u64,
    before_claim: impl FnOnce(),
) -> (CliCheckState, Option<Claim>) {
    let seen = CliCheckState::load(path);
    if !seen.is_due(clock()) {
        return (seen, None);
    }
    let Ok(lock) = open_lock(path) else {
        return (seen, None);
    };
    if lock.0.try_lock().is_err() {
        return (seen, None);
    }
    // Decide again: another process may have claimed between the read and the lock.
    let mut state = CliCheckState::load(path);
    let now = clock();
    if !state.is_due(now) {
        return (state, None);
    }
    before_claim();
    state.attempt_id = state.attempt_id.wrapping_add(1);
    state.last_attempt_unix = now;
    if state.save(path).is_err() {
        return (state, None);
    }
    let claim = Claim {
        id: state.attempt_id,
        at: now,
    };
    (state, Some(claim))
}

/// Counts the saves of this process, for the name of the temporary file of a save.
static SAVE_COUNTER: AtomicU32 = AtomicU32::new(0);

/// The temporary file a save writes before it renames onto `path`.
///
/// A name of its own per process and per call, so two tools saving at once never share a
/// temporary file. Same folder, so the rename stays atomic.
pub fn temporary_path(path: &Path) -> PathBuf {
    path.with_extension(format!(
        "{}.{}.tmp",
        std::process::id(),
        SAVE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ))
}

/// Whether `name` is a temporary file name of a save for the record file stem `stem`:
/// `<stem>.<digits>.<digits>.tmp`.
pub fn is_temporary_name(name: &str, stem: &str) -> bool {
    let Some(middle) = name
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    let Some((process, counter)) = middle.split_once('.') else {
        return false;
    };
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    digits(process) && digits(counter)
}

/// Removes the temporary files of saves in the folder of `path` that were last written at least
/// [`STALE_TEMPORARY_SECS`] before `now`. Failures are ignored: a left-over file only takes
/// space.
pub fn remove_stale_temporaries(path: &Path, now: SystemTime) {
    let (Some(folder), Some(stem)) = (
        path.parent(),
        path.file_stem().and_then(|stem| stem.to_str()),
    ) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name
            .to_str()
            .is_some_and(|name| is_temporary_name(name, stem))
        {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|time| now.duration_since(time).ok())
            .is_some_and(|age| age.as_secs() >= STALE_TEMPORARY_SECS);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
