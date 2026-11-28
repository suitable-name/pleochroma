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
    /// Removes the lock file, then closes it, which releases the lock. A file that cannot be
    /// removed stays behind harmlessly: the next claim of the job locks and removes it.
    fn drop(&mut self) {
        if let Some((_file, path)) = self.held.take() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Locks the file `<db_path>.job-<job_id>.lock` without waiting; `None` when another holder
/// has it.
#[cfg(not(target_arch = "wasm32"))]
fn claim_file(db_path: &str, job_id: i64) -> Result<Option<RenderJobClaim>> {
    let path = PathBuf::from(format!("{db_path}.job-{job_id}.lock"));
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .with_context(|| format!("Failed to open the claim file of render job {job_id}"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(RenderJobClaim {
            held: Some((file, path)),
        })),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error)
            .with_context(|| format!("Failed to lock the claim file of render job {job_id}")),
    }
}

/// A build for `wasm32` has no files to lock: the claim is granted without one.
#[cfg(target_arch = "wasm32")]
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature is that of the file-locking version"
)]
fn claim_file(_db_path: &str, _job_id: i64) -> Result<Option<RenderJobClaim>> {
    Ok(Some(RenderJobClaim::unfiled()))
}

impl Database {
    /// Claims render job `job_id` for this process: the job is held until the returned guard is
    /// dropped. Returns `None` when another process (or another claim of this process) holds
    /// it.
    ///
    /// The claim is the file `<library file>.job-<job_id>.lock`, created beside the library
    /// file and locked exclusively without waiting. The operating system frees a lock when its
    /// holder ends, even by a crash, so a job whose window died is claimable again at once. A
    /// database without a file (`Database::path` is `None`), and a build for `wasm32`, grant the
    /// claim without a file. A drive that does not support file locks (some network shares)
    /// grants every claim, so two windows could then both render the same job.
    ///
    /// The app takes the claim before it sets a job `running` and keeps it while the job
    /// renders; [`Self::interrupt_running_render_jobs`] pauses only the running jobs whose
    /// claim it can take.
    ///
    /// # Errors
    ///
    /// Returns an error if the lock file cannot be created or locked for a reason other than
    /// another holder.
    pub fn claim_render_job(&self, job_id: i64) -> Result<Option<RenderJobClaim>> {
        self.path().map_or_else(
            || Ok(Some(RenderJobClaim::unfiled())),
            |db_path| claim_file(db_path, job_id),
        )
    }
}
