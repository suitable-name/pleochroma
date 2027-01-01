//! The marker of a running owner: a locked file that says "a running program owns this".
//!
//! The lock ends with the value that holds it, or with the process, also with one that crashed.
//! [`LiveMarker::is_held`] removes the file a dead owner left. All of it touches the disk:
//! never on the window thread.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io,
    path::{Path, PathBuf},
};

/// A locked marker file in a folder. Dropping it removes the file and lets the lock go.
#[derive(Debug)]
pub struct LiveMarker {
    path: PathBuf,
    file: Option<File>,
}

impl LiveMarker {
    /// Holds the marker `id` in `folder`.
    ///
    /// # Errors
    ///
    /// `id` is not one file-name part (`InvalidInput`), somebody else holds it (`WouldBlock`),
    /// or the file cannot be made or locked (a drive without locks).
    pub fn hold(folder: &Path, id: &str) -> io::Result<Self> {
        Self::hold_with(folder, id, &mut File::try_lock)
    }

    fn hold_with(
        folder: &Path,
        id: &str,
        lock: &mut dyn FnMut(&File) -> Result<(), TryLockError>,
    ) -> io::Result<Self> {
        let path = marker_path(folder, id)?;
        loop {
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(&path)?;
            match lock(&file) {
                Ok(()) => {}
                Err(TryLockError::WouldBlock) => return Err(io::ErrorKind::WouldBlock.into()),
                Err(TryLockError::Error(error)) => {
                    drop(file);
                    discard(&path);
                    return Err(error);
                }
            }
            // Another program may have removed the file between the opening and the lock.
            if is_at(&file, &path)? {
                return Ok(Self {
                    path,
                    file: Some(file),
                });
            }
        }
    }

    /// Whether a running program owns the marker `id` in `folder`. `true` when that cannot be
    /// judged, so that nothing of an owner is touched.
    #[must_use]
    pub fn is_held(folder: &Path, id: &str) -> bool {
        // Nobody can hold a marker that `hold` refuses.
        let Ok(path) = marker_path(folder, id) else {
            return false;
        };
        let file = match OpenOptions::new().read(true).write(true).open(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
            Err(_) => return true,
        };
        if file.try_lock().is_err() {
            return true;
        }
        // The owner is gone. Only the file that was locked here is removed.
        if matches!(is_at(&file, &path), Ok(true)) {
            discard(&path);
        }
        false
    }
}

impl Drop for LiveMarker {
    fn drop(&mut self) {
        // The file goes while the lock is still held.
        discard(&self.path);
        drop(self.file.take());
    }
}

/// The file of the marker `id` in `folder`.
fn marker_path(folder: &Path, id: &str) -> io::Result<PathBuf> {
    if id.is_empty() || id == "." || id == ".." || id.contains(['/', '\\', '\0']) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a marker id is one part of a file name",
        ));
    }
    Ok(folder.join(format!(".pleochroma-live-{id}.lock")))
}

/// Whether the open `file` is the one that lies at `path`.
fn is_at(file: &File, path: &Path) -> io::Result<bool> {
    let open = same_file::Handle::from_file(file.try_clone()?)?;
    match same_file::Handle::from_path(path) {
        Ok(there) => Ok(open == there),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Removes a marker file; a failure is only logged.
fn discard(path: &Path) {
    if let Err(error) = fs::remove_file(path)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), %error, "Could not remove a marker file");
    }
}

#[cfg(test)]
mod tests {
    use super::{LiveMarker, is_at};
    use std::{
        fs::{self, File, TryLockError},
        io,
    };

    #[test]
    fn a_marker_is_held_until_its_owner_ends() {
        let folder = tempfile::tempdir().expect("folder");
        let dir = folder.path();
        let owner = LiveMarker::hold(dir, "epoch-1").expect("hold");
        assert!(LiveMarker::is_held(dir, "epoch-1"));
        let second = LiveMarker::hold(dir, "epoch-1").expect_err("held already");
        assert_eq!(second.kind(), io::ErrorKind::WouldBlock);
        assert!(LiveMarker::is_held(dir, "epoch-1"));
        drop(owner);
        assert!(!LiveMarker::is_held(dir, "epoch-1"));
        assert_eq!(fs::read_dir(dir).expect("list").count(), 0);

        let dead = dir.join(".pleochroma-live-dead.lock");
        fs::write(&dead, b"").expect("a file a dead owner left");
        assert!(!LiveMarker::is_held(dir, "dead"));
        assert!(!dead.exists());
        assert!(!LiveMarker::is_held(dir, "never"));

        for id in ["", "a/b", ".."] {
            let refused = LiveMarker::hold(dir, id).expect_err("no file-name part");
            assert_eq!(refused.kind(), io::ErrorKind::InvalidInput, "{id:?}");
            assert!(!LiveMarker::is_held(dir, id), "{id:?}");
        }
        assert_eq!(fs::read_dir(dir).expect("list").count(), 0);
    }

    #[test]
    fn a_marker_starts_again_when_its_file_is_taken_away() {
        let folder = tempfile::tempdir().expect("folder");
        let dir = folder.path();
        let path = dir.join(".pleochroma-live-a.lock");
        for recreate in [false, true] {
            let mut calls = 0;
            let marker = LiveMarker::hold_with(dir, "a", &mut |file: &File| {
                calls += 1;
                if calls == 1 {
                    fs::remove_file(&path).expect("another program removes it");
                    if recreate {
                        fs::write(&path, b"").expect("and makes a new one");
                    }
                }
                file.try_lock()
            })
            .expect("hold");
            assert_eq!(calls, 2, "recreate: {recreate}");
            let held = marker.file.as_ref().expect("an open file");
            assert!(is_at(held, &path).expect("compare"));
        }

        let unsupported = LiveMarker::hold_with(dir, "a", &mut |_: &File| {
            Err(TryLockError::Error(io::ErrorKind::Unsupported.into()))
        })
        .expect_err("a drive without locks");
        assert_eq!(unsupported.kind(), io::ErrorKind::Unsupported);
        assert!(!path.exists());

        let taken = LiveMarker::hold_with(dir, "a", &mut |_: &File| Err(TryLockError::WouldBlock))
            .expect_err("somebody holds it");
        assert_eq!(taken.kind(), io::ErrorKind::WouldBlock);
        assert!(path.exists());

        fs::remove_file(&path).expect("free the name");
        fs::create_dir(&path).expect("a folder in its place");
        assert!(LiveMarker::is_held(dir, "a"), "what cannot be judged is held");
        assert!(path.is_dir());
    }
}
