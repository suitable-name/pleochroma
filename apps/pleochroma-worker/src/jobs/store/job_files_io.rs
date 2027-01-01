//! Writing the files of one new submission.
//!
//! The order is the commit protocol: the HDR map first, the job file second, the state file
//! (written by the caller) last. A crash before the state file leaves files that recovery
//! removes as an unfinished submission.

use super::{
    JobError,
    state_file::{asset_file_name, job_file_name},
};
use crate::blocks::atomic_write::write_atomic;
use pleochroma_net::messages::JobId;
use std::{fs, path::Path};

/// Writes the HDR map (when the job has one) and the job file; returns the map's size.
///
/// # Errors
///
/// [`JobError::Io`] when a file cannot be written. The caller removes what was written.
pub(super) fn store_files(
    dir: &Path,
    id: &JobId,
    job_text: &str,
    asset: Option<&Path>,
) -> Result<u64, JobError> {
    let asset_len = match asset {
        Some(source) => keep_asset(source, &dir.join(asset_file_name(id)))?,
        None => 0,
    };
    write_atomic(&dir.join(job_file_name(id)), job_text.as_bytes())
        .map_err(|error| JobError::Io(format!("could not save the job: {error}")))?;
    Ok(asset_len)
}

/// Makes `target` another name of the file `source` (a hard link), or a copy of it where the
/// two folders are on different volumes or the file system cannot link. Either way the job
/// keeps its map when the asset cache evicts its own name for it. Returns the size.
fn keep_asset(source: &Path, target: &Path) -> Result<u64, JobError> {
    // An old name must be gone first: copying over it would write into whatever it links to.
    match fs::remove_file(target) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound && !target.is_dir() => {
            return Err(JobError::Io(format!(
                "could not replace an old HDR map of the job: {error}"
            )));
        }
        _ => {}
    }
    fs::hard_link(source, target)
        .or_else(|_| fs::copy(source, target).map(|_| ()))
        .and_then(|()| fs::metadata(target))
        .map(|meta| meta.len())
        .map_err(|error| {
            JobError::Io(format!(
                "could not keep the HDR map with the job (is it still in the asset cache?): {error}"
            ))
        })
}
