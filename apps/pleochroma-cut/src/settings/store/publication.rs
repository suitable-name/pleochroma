//! Interprocess claim and atomic publication shared by commits, recovery, and migration.

use crate::publish::{real_file, stage_private_beside};
use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

#[cfg(test)]
mod tests;

const CLAIM_WAIT: Duration = Duration::from_secs(2);

pub(super) fn claim_path(path: &Path) -> PathBuf {
    let mut name = OsString::from(path.as_os_str());
    name.push(".lock");
    PathBuf::from(name)
}

pub(super) fn claim(path: &Path) -> io::Result<File> {
    fs::create_dir_all(parent_or_cwd(path))?;
    let claim_path = claim_path(path);
    let lock = private_file_options()
        .read(true)
        .create(true)
        .truncate(false)
        .open(&claim_path)?;
    if !fs::symlink_metadata(&claim_path)?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The settings lock is not a regular file",
        ));
    }
    // Leave the claim file in place: deleting it even after unlocking would allow
    // two writers to hold a lock on different files. The OS releases it on exit.
    let start = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(lock),
            Err(TryLockError::Error(error)) => return Err(error),
            Err(TryLockError::WouldBlock) if start.elapsed() >= CLAIM_WAIT => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Another instance is saving settings",
                ));
            }
            Err(TryLockError::WouldBlock) => thread::sleep(Duration::from_millis(10)),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Destination {
    Absent,
    Replace,
}

/// Publishes `bytes` as the settings file. A replacement follows the symbolic links at `path`
/// and replaces the file they lead to, so the links stay; a new file goes to `path` itself.
pub(super) fn publish<E: From<io::Error>>(
    path: &Path,
    bytes: &[u8],
    destination: Destination,
    recheck: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let target = match destination {
        Destination::Absent => path.to_path_buf(),
        Destination::Replace => real_file(path)?,
    };
    let mut stage = stage_private_beside(&target)?;
    stage.write_all(bytes)?;
    stage.finish()?;
    recheck()?;
    match destination {
        Destination::Absent => stage.publish_new(&target),
        Destination::Replace => stage.replace(&target),
    }
    .map(|_| ())
    .map_err(|error| E::from(io::Error::from(error)))
}

pub(super) fn parent_or_cwd(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

fn private_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
}
