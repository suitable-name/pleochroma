use std::{
    fs::{self, Metadata, OpenOptions},
    io,
    path::Path,
};

use super::StagedFile;

#[cfg(any(test, feature = "test-support"))]
pub use self::link_refusal::{RefusedLinks, refuse_hard_links_in};

/// Publishes a staged file at a new name and removes its staging name.
///
/// A drive without hard links uses an exclusive empty reservation, then renames
/// the complete file over it. The caller handles any file and folder syncs.
///
/// # Errors
///
/// Returns `AlreadyExists` if the destination is occupied, or an I/O error if
/// the file cannot be put in place.
pub fn move_new(staged: &Path, target: &Path) -> io::Result<()> {
    match hard_link(staged, target) {
        Ok(()) => {
            discard(staged);
            Ok(())
        }
        Err(error) if no_fallback(&error) => Err(error),
        Err(_) => reserve_and_rename(staged, target, || {}),
    }
}

/// Links the source to a new name, or publishes a complete copy on a drive
/// that refuses the link. The source remains in place.
///
/// # Errors
///
/// Returns `AlreadyExists` if the destination is occupied, or an I/O error if
/// the source cannot be read or the new file cannot be put in place.
pub fn link_or_copy_new(source: &Path, target: &Path) -> io::Result<()> {
    match hard_link(source, target) {
        Ok(()) => Ok(()),
        Err(error) if no_fallback(&error) => Err(error),
        Err(_) => {
            let mut input = fs::File::open(source)?;
            let mut stage = StagedFile::beside(target)?;
            io::copy(&mut input, stage.file()?)?;
            stage.publish_new(target)?;
            Ok(())
        }
    }
}

fn no_fallback(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::AlreadyExists | io::ErrorKind::NotFound
    )
}

fn hard_link(staged: &Path, target: &Path) -> io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if link_refusal::refuse(target) {
        return Err(io::ErrorKind::Unsupported.into());
    }
    fs::hard_link(staged, target)
}

fn discard(staged: &Path) {
    if let Err(error) = fs::remove_file(staged) {
        tracing::warn!(path = %staged.display(), %error, "Could not remove the published stage");
    }
}

fn reserve_and_rename(
    staged: &Path,
    target: &Path,
    before_check: impl FnOnce(),
) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create_new(true).open(target)?;
    let reservation = file.metadata()?;
    // Keep an unlinked reservation's inode from being recycled on Unix.
    #[cfg(not(unix))]
    drop(file);
    before_check();
    if !is_empty_file(target, &reservation) {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    // Like cleanup, this assumes the reservation stays in place after the check.
    fs::rename(staged, target).inspect_err(|_| take_back(target, &reservation))
}

fn is_empty_file(path: &Path, reservation: &Metadata) -> bool {
    fs::symlink_metadata(path).is_ok_and(|entry| {
        entry.is_file() && entry.len() == 0 && same_entry(&entry, reservation)
    })
}

#[cfg(unix)]
pub(super) fn same_entry(entry: &Metadata, reservation: &Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    entry.dev() == reservation.dev() && entry.ino() == reservation.ino()
}

#[cfg(not(unix))]
pub(super) fn same_entry(entry: &Metadata, reservation: &Metadata) -> bool {
    matches!((entry.modified(), reservation.modified()), (Ok(a), Ok(b)) if a == b)
        && entry.created().ok() == reservation.created().ok()
}

fn take_back(target: &Path, reservation: &Metadata) {
    if is_empty_file(target, reservation)
        && let Err(error) = fs::remove_file(target)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(path = %target.display(), %error, "Could not remove an empty reservation");
    }
}

#[cfg(any(test, feature = "test-support"))]
mod link_refusal {
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicUsize, Ordering},
        },
    };

    static REFUSED: Mutex<Vec<Refusal>> = Mutex::new(Vec::new());

    struct Refusal {
        folders: [PathBuf; 2],
        count: Arc<AtomicUsize>,
    }

    /// Refuses new hard links into this folder or its descendants while the guard lives.
    #[must_use]
    pub fn refuse_hard_links_in(folder: &Path) -> RefusedLinks {
        let absolute = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
        let count = Arc::new(AtomicUsize::new(0));
        REFUSED
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Refusal {
                folders: [folder.to_path_buf(), absolute],
                count: Arc::clone(&count),
            });
        RefusedLinks { count }
    }

    /// A temporary, folder-scoped refusal of hard links for tests.
    pub struct RefusedLinks {
        count: Arc<AtomicUsize>,
    }

    impl RefusedLinks {
        /// Returns the number of hard links refused by this guard.
        #[must_use]
        pub fn refused(&self) -> usize {
            self.count.load(Ordering::Relaxed)
        }
    }

    impl Drop for RefusedLinks {
        fn drop(&mut self) {
            REFUSED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|refusal| !Arc::ptr_eq(&refusal.count, &self.count));
        }
    }

    pub(super) fn refuse(target: &Path) -> bool {
        let refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
        refused
            .iter()
            .find(|refusal| refusal.folders.iter().any(|folder| target.starts_with(folder)))
            .inspect(|refusal| {
                refusal.count.fetch_add(1, Ordering::Relaxed);
            })
            .is_some()
    }
}

#[cfg(test)]
mod tests;
