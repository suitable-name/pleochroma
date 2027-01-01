//! A temp folder that cleans up after itself.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// Names handed out in this process; the sequence number is what makes a name unique.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A freshly created folder under the system temp folder, removed with everything in it when the
/// guard drops, also while the test body panics.
///
/// The name holds the label, the process id, a process-wide sequence number and a timestamp, and
/// the folder is created with `create_dir` (which fails when the name exists), so two guards never
/// share a folder, not even with a leftover of an earlier run.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    /// Creates the folder. `label` only helps a human find it; characters that are not
    /// letters, digits, `-` or `_` become `-`.
    ///
    /// # Panics
    ///
    /// When the system temp folder cannot be written.
    #[must_use]
    pub fn new(label: &str) -> Self {
        let label: String = label
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        loop {
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos());
            let path = std::env::temp_dir().join(format!(
                "pleochroma-worker-test-{label}-{}-{sequence}-{nanos}",
                std::process::id()
            ));
            match std::fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => panic!("cannot create the temp folder {}: {error}", path.display()),
            }
        }
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `relative` below the folder (nothing is created).
    #[must_use]
    pub fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.path.join(relative)
    }

    /// Creates the folder `relative` below this one (with its parents) and returns it.
    ///
    /// # Panics
    ///
    /// When the folder cannot be created.
    #[must_use]
    pub fn create_dir(&self, relative: impl AsRef<Path>) -> PathBuf {
        let path = self.path.join(relative);
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot create {}: {error}", path.display()));
        path
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // A folder that cannot be removed (a file still open on Windows) must not turn a
        // passing test into a panic, least of all while another panic unwinds.
        let _ = std::fs::remove_dir_all(&self.path);
    }
}
