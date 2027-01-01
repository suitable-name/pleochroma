//! The claim on a render job: one lock file per running job, beside the library file.
//!
//! Two windows of the desktop app can open one library. The window that renders a job holds the
//! claim of that job for as long as it renders, so the other window can tell a job that is
//! being rendered from one that was cut off when its window closed or crashed. See
//! [`Database::claim_render_job`].

use crate::db::sqlite::Database;
#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::Result;
#[cfg(not(target_arch = "wasm32"))]
use std::{
    fs::{File, OpenOptions, TryLockError},
    path::PathBuf,
};

/// The hold on one render job: while this value lives, no other process can claim the same job.
///
/// Dropping it releases the lock and removes the lock file. A claim of a library that has no
/// file (an in-memory database) or of a build for `wasm32` holds nothing and always succeeds.
#[derive(Debug)]
#[must_use = "the job is held only while the claim is alive"]
pub struct RenderJobClaim {
    /// The open, locked lock file and its path; `None` when there is no file to lock.
    #[cfg(not(target_arch = "wasm32"))]
    held: Option<(File, PathBuf)>,
}

impl RenderJobClaim {
    /// A claim that holds no file.
    const fn unfiled() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            held: None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for RenderJobClaim {
    /// Removes the lock file while the lock is still held, then closes it, which releases the
    /// lock. A claimant that opened the file before the removal finds, once it has the lock,
    /// that the file is no longer at the path (see `is_file_at`) and opens it again. A file
    /// that cannot be removed stays behind harmlessly: the next claim of the job locks and
    /// removes it.
    fn drop(&mut self) {
        if let Some((_file, path)) = self.held.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How often a claim opens the lock file again after finding that the file it locked is no
/// longer the one at its path.
#[cfg(not(target_arch = "wasm32"))]
const CLAIM_ATTEMPTS: usize = 8;

/// Whether `file` (open, and locked by the caller) is still the file at `path`. A claim that is
/// dropped removes its lock file while it still holds the lock, so a process that opened that
/// file just before holds a lock on a file nobody can find any more; the answer for it is
/// `false`. A path that is gone, or that another process has created anew, is not `file`.
#[cfg(not(target_arch = "wasm32"))]
fn is_file_at(file: &File, path: &std::path::Path) -> std::io::Result<bool> {
    let at_path = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) =>
        {
            return Ok(false);
        }
        Err(error) => return Err(error),
    };
    Ok(same_file(&file.metadata()?, &at_path))
}

/// Whether the two metadata are those of one file (the same device and inode).
#[cfg(unix)]
fn same_file(locked: &std::fs::Metadata, at_path: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    locked.dev() == at_path.dev() && locked.ino() == at_path.ino()
}

/// Whether the two metadata are those of one file. Without file ids in the standard library,
/// a path that still exists is taken as the file: where a file cannot be removed while a handle
/// is open (it is only marked for removal), the path cannot name another file until the
/// handle is closed.
#[cfg(not(any(unix, target_arch = "wasm32")))]
const fn same_file(_locked: &std::fs::Metadata, _at_path: &std::fs::Metadata) -> bool {
    true
}

/// Locks the file `<db_path>.job-<job_id>.lock` without waiting; `None` when another holder
/// has it.
#[cfg(not(target_arch = "wasm32"))]
fn claim_file(db_path: &str, job_id: i64) -> Result<Option<RenderJobClaim>> {
    claim_file_with(db_path, job_id, |_| {})
}

/// [`claim_file`] with `after_lock(attempt)` called after each lock is taken and before the
/// file is compared with the path: the place where another process can replace the file.
#[cfg(not(target_arch = "wasm32"))]
fn claim_file_with(
    db_path: &str,
    job_id: i64,
    mut after_lock: impl FnMut(usize),
) -> Result<Option<RenderJobClaim>> {
    let path = PathBuf::from(format!("{db_path}.job-{job_id}.lock"));
    for attempt in 0..CLAIM_ATTEMPTS {
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .with_context(|| format!("Failed to open the claim file of render job {job_id}"))?;
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(error)) => {
                return Err(error).with_context(|| {
                    format!("Failed to lock the claim file of render job {job_id}")
                });
            }
        }
        after_lock(attempt);
        let still_there = is_file_at(&file, &path).with_context(|| {
            format!("Failed to compare the claim file of render job {job_id} with its path")
        })?;
        if still_there {
            return Ok(Some(RenderJobClaim {
                held: Some((file, path)),
            }));
        }
        // The file was removed (or replaced) after it was opened: this lock holds nothing. It
        // goes with `file`, and the next attempt opens the file that is at the path now.
    }
    anyhow::bail!("the claim file of render job {job_id} kept changing while it was locked")
}

/// Whether the lock of a probe file beside `db_path` keeps a second handle out. A probe that
/// another window holds answers `true` and is left to it.
#[cfg(not(target_arch = "wasm32"))]
fn claims_exclude(db_path: &str) -> Result<bool> {
    const LOCK_FAILED: &str = "Failed to lock the probe file of the job claims";
    let path = PathBuf::from(format!("{db_path}.job-probe.lock"));
    let open = || {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&path)
            .context("Failed to open the probe file of the job claims")
    };
    let first = open()?;
    match first.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(true),
        Err(TryLockError::Error(error)) => return Err(error).context(LOCK_FAILED),
    }
    let excludes = match open()?.try_lock() {
        Err(TryLockError::WouldBlock) => true,
        Ok(()) => false,
        Err(TryLockError::Error(error)) => return Err(error).context(LOCK_FAILED),
    };
    // Removed while the first lock is held, as a claim removes its file.
    let _ = std::fs::remove_file(&path);
    drop(first);
    Ok(excludes)
}

impl Database {
    /// Whether a claim of this library keeps others out. False on a drive that grants every
    /// lock.
    ///
    /// A `false` that comes from two windows asking at the same moment, or from a drive that
    /// counts locks per program, only means that this look finds nothing. A library without a
    /// file answers `true`, as only this process can reach it, and so does a build for
    /// `wasm32`.
    ///
    /// # Errors
    ///
    /// Returns an error if the probe file cannot be created or locked.
    pub fn render_job_claims_exclude(&self) -> Result<bool> {
        #[cfg(target_arch = "wasm32")]
        {
            Ok(true)
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.path().map_or(Ok(true), claims_exclude)
        }
    }

    /// Claims render job `job_id` for this process: the job is held until the returned guard is
    /// dropped. Returns `None` when another process (or another claim of this process) holds
    /// it.
    ///
    /// The claim is the file `<library file>.job-<job_id>.lock`, created beside the library
    /// file and locked exclusively without waiting. The operating system frees a lock when its
    /// holder ends, even by a crash, so a job whose window died is claimable again at once. A
    /// database without a file (`Database::path` is `None`), and a build for `wasm32`, grant the
    /// claim without a file. A drive that does not support file locks (some network shares)
    /// grants every claim, so two windows could then both render the same job;
    /// [`Database::render_job_claims_exclude`] tells such a drive apart.
    ///
    /// The app takes the claim before it sets a job `running` and keeps it while the job
    /// renders. The app pauses the running jobs whose claim it can take.
    ///
    /// # Errors
    ///
    /// Returns an error if the lock file cannot be created or locked for a reason other than
    /// another holder.
    pub fn claim_render_job(&self, job_id: i64) -> Result<Option<RenderJobClaim>> {
        // A build for `wasm32` has no files to lock: the claim is granted without one.
        #[cfg(target_arch = "wasm32")]
        {
            let _ = job_id;
            Ok(Some(RenderJobClaim::unfiled()))
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.path().map_or_else(
                || Ok(Some(RenderJobClaim::unfiled())),
                |db_path| claim_file(db_path, job_id),
            )
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::db::sqlite::tests::fixtures::temp_db_path;
    use std::path::Path;

    fn lock_path(db: &Path, job: i64) -> PathBuf {
        PathBuf::from(format!("{}.job-{job}.lock", db.display()))
    }

    fn open_and_lock(path: &Path) -> File {
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path)
            .expect("opens");
        file.try_lock().expect("locks");
        file
    }

    #[test]
    fn a_claim_probe_answers_true_on_a_drive_with_locks_and_leaves_no_file() {
        let db_file = temp_db_path("claim_probe");
        let db = Database::new(Some(db_file.to_str().unwrap())).unwrap();
        let probe = PathBuf::from(format!("{}.job-probe.lock", db_file.display()));
        assert!(db.render_job_claims_exclude().unwrap());
        assert!(!probe.exists());

        let held = open_and_lock(&probe);
        assert!(db.render_job_claims_exclude().unwrap());
        assert!(probe.exists(), "the probe of another window is left to it");
        drop(held);
        std::fs::remove_file(&probe).unwrap();

        let memory = Database::new(Some(":memory:")).unwrap();
        assert!(memory.render_job_claims_exclude().unwrap());
    }

    /// A locked file whose path has been removed is not the file at the path, so a
    /// claimant that locked it after the holder dropped its claim does not count as holding
    /// the job.
    #[test]
    fn a_locked_file_whose_path_was_removed_is_not_the_file_at_the_path() {
        let db = temp_db_path("claim_removed");
        let path = lock_path(&db, 1);
        let file = open_and_lock(&path);
        assert!(is_file_at(&file, &path).unwrap());
        // Removed while still open and locked (what a dropping claim does).
        std::fs::remove_file(&path).unwrap();
        assert!(!is_file_at(&file, &path).unwrap());
    }

    /// A claimant that opened the old lock file, and got the lock only after the holder
    /// removed the file and a second claimant created a new one, locks again on the file that
    /// is at the path now: exactly one of the two claimants holds the job. Without the
    /// comparison both held it.
    #[cfg(unix)]
    #[test]
    fn a_claim_on_a_replaced_lock_file_is_retried_on_the_file_at_the_path() {
        let db = temp_db_path("claim_replaced");
        let db_path = db.to_str().unwrap().to_owned();
        let path = lock_path(&db, 2);
        let mut replaced = Vec::new();
        let claim = claim_file_with(&db_path, 2, |attempt| {
            if attempt == 0 {
                // The holder's drop (remove while locked) and a new claimant's creation of the
                // file happen between this claimant's lock and its comparison.
                std::fs::remove_file(&path).unwrap();
                replaced.push(open_and_lock(&path));
            }
        })
        .unwrap();
        // The new claimant holds the lock on the new file, so this claimant gets nothing.
        assert!(claim.is_none(), "the job is held by the second claimant");
        assert_eq!(replaced.len(), 1);
        drop(replaced);
        std::fs::remove_file(&path).unwrap();

        // With nobody else in between, the retry takes the new file and holds it.
        let mut calls = 0;
        let claim = claim_file_with(&db_path, 2, |attempt| {
            calls += 1;
            if attempt == 0 {
                std::fs::remove_file(&path).unwrap();
                std::fs::write(&path, b"").unwrap();
            }
        })
        .unwrap();
        assert!(claim.is_some(), "the retry holds the file at the path");
        assert_eq!(calls, 2, "the first lock was on a file that was replaced");
        assert!(path.exists());
        drop(claim);
        assert!(!path.exists());
    }
}
