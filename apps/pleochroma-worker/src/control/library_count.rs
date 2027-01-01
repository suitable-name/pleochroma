//! How many designs the served library holds, counted once and kept.
//!
//! The status shows the count on every refresh, and counting means opening the database, so
//! the answer is cached per library file. It is counted when the coordinator starts (the start
//! already opens the library to check it) and again only when the file has changed since:
//! [`stamp_of`] is the size and the modification time of the database and of its write-ahead
//! log, which a change to the library moves.

use pleochroma_vault::db::sqlite::Database;
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

/// What a file looked like when the count was made: size and modification time of the library
/// and of its write-ahead log (`None` for a file that is not there).
pub type Stamp = [Option<(u64, SystemTime)>; 2];

/// The count made for one library file.
struct Counted {
    path: PathBuf,
    stamp: Stamp,
    designs: Option<u64>,
}

/// The counts of the libraries this process serves (one entry per file).
pub struct CountCache {
    entries: Mutex<Vec<Counted>>,
}

impl CountCache {
    /// An empty cache.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            entries: Mutex::new(Vec::new()),
        }
    }

    /// Remembers that `path` held `designs` designs when it looked like `stamp`.
    pub fn record(&self, path: &Path, stamp: Stamp, designs: Option<u64>) {
        let mut entries = crate::blocks::lock::lock(&self.entries);
        if let Some(entry) = entries.iter_mut().find(|entry| entry.path == path) {
            entry.stamp = stamp;
            entry.designs = designs;
        } else {
            entries.push(Counted {
                path: path.to_path_buf(),
                stamp,
                designs,
            });
        }
    }

    /// The design count of `path`: the remembered one while the file still looks like `stamp`,
    /// else `count()` is called once and its answer is remembered.
    pub fn designs(
        &self,
        path: &Path,
        stamp: Stamp,
        count: impl FnOnce() -> Option<u64>,
    ) -> Option<u64> {
        let known = {
            let entries = crate::blocks::lock::lock(&self.entries);
            entries
                .iter()
                .find(|entry| entry.path == path && entry.stamp == stamp)
                .map(|entry| entry.designs)
        };
        if let Some(designs) = known {
            return designs;
        }
        // Counted without the lock: opening the database must not hold up another status.
        let designs = count();
        self.record(path, stamp, designs);
        designs
    }
}

impl Default for CountCache {
    fn default() -> Self {
        Self::new()
    }
}

/// The counts of this process.
static CACHE: CountCache = CountCache::new();

/// The stamp of the library file at `path`.
#[must_use]
pub fn stamp_of(path: &Path) -> Stamp {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    [file_stamp(path), file_stamp(Path::new(&wal))]
}

/// Size and modification time of `path`, or `None` when it cannot be read.
fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Counts the designs of the library at `path` now (read-only), or `None` when it cannot be
/// opened or read.
#[must_use]
pub fn count_now(path: &Path) -> Option<u64> {
    let database = Database::open_read_only(path.to_str()?).ok()?;
    count_of(&database)
}

/// The designs `database` holds.
#[must_use]
pub fn count_of(database: &Database) -> Option<u64> {
    database
        .get_total_count()
        .ok()
        .and_then(|count| u64::try_from(count).ok())
}

/// Remembers the count the start-up made while it had the library open.
pub fn record_start(path: &Path, designs: Option<u64>) {
    CACHE.record(path, stamp_of(path), designs);
}

/// The design count of the library at `path`: the one counted at start, counted again when the
/// file has changed since.
#[must_use]
pub fn designs(path: &Path) -> Option<u64> {
    CACHE.designs(path, stamp_of(path), || count_now(path))
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_vault::model::entry::FacetingDiagramEntry;
    use std::{cell::Cell, time::Duration};

    fn stamp(len: u64, seconds: u64) -> Stamp {
        [
            Some((len, SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))),
            None,
        ]
    }

    /// The count is made once for an unchanged file and again after the file changed.
    #[test]
    fn the_count_is_cached_until_the_file_changes() {
        let cache = CountCache::new();
        let path = Path::new("library.sqlite");
        let calls = Cell::new(0_u32);
        let count = |designs: u64| {
            calls.set(calls.get() + 1);
            Some(designs)
        };

        assert_eq!(cache.designs(path, stamp(10, 1), || count(7)), Some(7));
        assert_eq!(
            cache.designs(path, stamp(10, 1), || count(99)),
            Some(7),
            "the same file is not counted again"
        );
        assert_eq!(calls.get(), 1);

        assert_eq!(
            cache.designs(path, stamp(12, 2), || count(8)),
            Some(8),
            "a changed file is counted again"
        );
        assert_eq!(calls.get(), 2);
        assert_eq!(cache.designs(path, stamp(12, 2), || count(99)), Some(8));
        assert_eq!(calls.get(), 2);

        // The count made at start is what a status finds, and another file has its own.
        cache.record(path, stamp(12, 2), Some(40));
        assert_eq!(cache.designs(path, stamp(12, 2), || count(99)), Some(40));
        let other = Path::new("other.sqlite");
        assert_eq!(cache.designs(other, stamp(12, 2), || count(5)), Some(5));
        assert_eq!(cache.designs(path, stamp(12, 2), || count(99)), Some(40));
    }

    /// A library that cannot be counted stays `None` (no number is invented) until it changes.
    #[test]
    fn an_unreadable_library_has_no_count() {
        let cache = CountCache::new();
        let path = Path::new("broken.sqlite");
        assert_eq!(cache.designs(path, stamp(1, 1), || None), None);
        assert_eq!(cache.designs(path, stamp(1, 1), || Some(3)), None);
        assert_eq!(cache.designs(path, stamp(2, 2), || Some(3)), Some(3));
        let dir = crate::test_support::TempDir::new("library-count-missing");
        let missing = dir.join("no-such-library.sqlite");
        assert_eq!(count_now(&missing), None);
        assert_eq!(stamp_of(&missing), [None, None]);
    }

    /// The count is the real number of designs in a real library file.
    #[test]
    fn the_real_count_is_the_number_of_designs_in_the_file() {
        let dir = crate::test_support::TempDir::new("library-count");
        let path = dir.join("library.sqlite");
        {
            let db = Database::new(path.to_str()).unwrap();
            for n in 0..3 {
                db.save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: format!("Design {n}"),
                        url: format!("https://example.test/diagram/{n}"),
                        design_id: format!("D-{n}"),
                    },
                    "facetdiagrams.org",
                )
                .unwrap();
            }
        }
        assert_eq!(count_now(&path), Some(3));
        let readonly = Database::open_read_only(path.to_str().unwrap()).unwrap();
        assert_eq!(count_of(&readonly), Some(3));
        drop(readonly);
        record_start(&path, Some(3));
        assert_eq!(designs(&path), Some(3));
    }

    /// A change of the library file is counted again. Fails when the count made at
    /// start is kept for good.
    #[test]
    fn a_changed_library_is_counted_again() {
        let dir = crate::test_support::TempDir::new("library-recount");
        let path = dir.join("library.sqlite");
        let save = |n: u8| {
            let db = Database::new(path.to_str()).unwrap();
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: format!("Design {n}"),
                    url: format!("https://example.test/diagram/{n}"),
                    design_id: format!("D-{n}"),
                },
                "facetdiagrams.org",
            )
            .unwrap();
        };
        save(1);
        record_start(&path, Some(1));
        assert_eq!(designs(&path), Some(1), "the control: unchanged");
        save(2);
        // A fixed, other modification time: the change shows whatever the clock's grain is.
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000))
            .unwrap();
        assert_eq!(designs(&path), Some(2));
    }
}
