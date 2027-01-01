//! A throw-away folder under the system temp folder, removed when the value is dropped.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

/// The number of the next folder of this process.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The folder of one test: unique per process and call, deleted on drop.
pub struct TestRoot(PathBuf);

impl TestRoot {
    /// Creates the folder.
    ///
    /// # Panics
    ///
    /// When the system clock is before the Unix epoch or the folder cannot be created.
    #[must_use]
    pub fn new() -> Self {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self::stamped(stamp)
    }

    /// Creates the folder of the clock value `stamp`; the same value gives another folder.
    fn stamped(stamp: u128) -> Self {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "pleochroma-test-{}-{stamp}-{number}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    /// The names of the entries of the folder, sorted.
    ///
    /// # Panics
    ///
    /// When the folder cannot be read.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Default for TestRoot {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::TestRoot;
    use std::fs;

    #[test]
    fn two_folders_of_the_same_instant_are_two_folders() {
        let first = TestRoot::stamped(7);
        let second = TestRoot::stamped(7);
        let paths = [first.path().to_path_buf(), second.path().to_path_buf()];
        assert_ne!(paths[0], paths[1]);
        assert!(paths[0].is_dir() && paths[1].is_dir());
        drop(first);
        drop(second);
        assert!(paths.iter().all(|path| !path.exists()));
    }

    #[test]
    fn the_names_of_a_folder_are_sorted() {
        let folder = TestRoot::new();
        assert_eq!(folder.names(), [] as [String; 0]);
        fs::write(folder.path().join("b"), "file").unwrap();
        fs::create_dir(folder.path().join("a")).unwrap();
        fs::write(folder.path().join("a").join("inner"), "file").unwrap();
        assert_eq!(folder.names(), ["a", "b"]);
    }
}
