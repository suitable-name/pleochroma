//! Fixtures shared by more than one topic module here: a fresh temp-database path, and
//! the pre-migration schema seeder several migration tests (in both [`super::migrations`]
//! and [`super::schema_migrations`]) build their "old shape" databases from.

use super::super::{Connection, Database, legacy_library::create_design_tables, params};
use crate::model::zoning::{RoughColourPhotoRow, RoughColourRow};
use std::{
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Once,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Stores a plan's rough color and photos through the checked writer, against the revision
/// read just before.
pub fn store_colour(
    db: &Database,
    row: &RoughColourRow,
    photos: &[RoughColourPhotoRow],
) -> anyhow::Result<()> {
    let expected = db.colour_revision(row.plan_id)?;
    let written = db.replace_rough_colour_if_unchanged(row, photos, &expected)?;
    anyhow::ensure!(written.is_some(), "the stored data changed meanwhile");
    Ok(())
}

/// The ids of the plans that have a rough color row, ascending, read on the test's own
/// connection.
pub fn colour_plan_ids(db: &Database) -> Vec<i64> {
    let mut statement = db
        .conn
        .prepare("SELECT plan_id FROM rough_colour ORDER BY plan_id")
        .expect("the table is there");
    statement
        .query_map([], |row| row.get(0))
        .expect("readable")
        .collect::<Result<_, _>>()
        .expect("plan ids")
}

/// Runs on `conn` the tilt-curve upsert of a program that does not know the `figure_model`
/// column, text for text as such a build of the vault runs it: it names the columns it
/// knows and overwrites all of them on conflict. `?1` is the entry, `?11` the revision it
/// expects.
pub fn upsert_tilt_curves_without_figure_model(
    conn: &Connection,
    entry_id: i64,
    curves: &[u8],
    fingerprint: &str,
    revision: Option<i64>,
) {
    let written = conn
        .execute(
            "INSERT INTO diagram_tilt_curves (entry_id, curves, generated_at, params_fingerprint, perf_brilliance_global_min, perf_brilliance_global_max, perf_extinction_global_min, perf_extinction_global_max, perf_windowing_global_min, perf_windowing_global_max) SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM diagram_entries
             WHERE id = ?1 AND updated_at IS ?11
             ON CONFLICT(entry_id) DO UPDATE SET curves = excluded.curves, generated_at = excluded.generated_at, params_fingerprint = excluded.params_fingerprint, perf_brilliance_global_min = excluded.perf_brilliance_global_min, perf_brilliance_global_max = excluded.perf_brilliance_global_max, perf_extinction_global_min = excluded.perf_extinction_global_min, perf_extinction_global_max = excluded.perf_extinction_global_max, perf_windowing_global_min = excluded.perf_windowing_global_min, perf_windowing_global_max = excluded.perf_windowing_global_max",
            params![
                entry_id,
                curves,
                7_i64,
                fingerprint,
                50.0_f64,
                50.0_f64,
                50.0_f64,
                50.0_f64,
                50.0_f64,
                50.0_f64,
                revision
            ],
        )
        .expect("the older upsert runs");
    assert_eq!(written, 1, "the older upsert writes its row");
}

/// The stored figure model of every tilt-curve row, in entry order.
pub fn tilt_figure_models(conn: &Connection) -> Vec<Option<i64>> {
    let mut statement = conn
        .prepare("SELECT figure_model FROM diagram_tilt_curves ORDER BY entry_id")
        .expect("the column is there");
    statement
        .query_map([], |row| row.get(0))
        .expect("readable")
        .collect::<Result<_, _>>()
        .expect("stamps")
}

/// The start of the name of every database file [`temp_db_path`] hands out.
const TEMP_FILE_PREFIX: &str = "pleochroma_vault_test_";

/// How old a leftover test file must be before [`temp_db_path`] removes it: long enough that
/// no other test run that is still going can lose a file it uses.
const STALE_AFTER: Duration = Duration::from_hours(1);

/// The endings that name a database file and the files SQLite keeps beside it.
const SIBLING_SUFFIXES: [&str; 4] = ["", "-wal", "-shm", "-journal"];

/// Removes the database file at `path` and its `-wal`/`-shm`/`-journal` siblings; a file that
/// is not there is fine.
fn remove_database_files(path: &Path) {
    for suffix in SIBLING_SUFFIXES {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(name));
    }
}

/// A temp-database path that removes its files when it is dropped: the database and
/// its `-wal`/`-shm`/`-journal` siblings go whether the test passed or an assertion failed.
///
/// It derefs to [`Path`]. Declared before the connections of a test, it is dropped after them,
/// so the file is closed when it is removed (Windows refuses to delete an open file).
#[derive(Debug)]
pub struct TempDbPath(PathBuf);

impl Deref for TempDbPath {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for TempDbPath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDbPath {
    fn drop(&mut self) {
        remove_database_files(&self.0);
    }
}

/// Removes the files in `dir` that earlier test runs left behind: those whose name starts with
/// [`TEMP_FILE_PREFIX`] and that were last written more than [`STALE_AFTER`] before `now`.
fn sweep_stale_files(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(TEMP_FILE_PREFIX) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|written| now.duration_since(written).ok())
            .is_some_and(|age| age > STALE_AFTER);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Sweeps the temp folder once per run: the backstop for files a killed run could not remove
/// (see [`TempDbPath`]).
fn remove_stale_temp_files() {
    static SWEPT: Once = Once::new();
    SWEPT.call_once(|| sweep_stale_files(&std::env::temp_dir(), SystemTime::now()));
}

/// Returns a fresh temp-database path. Tests need a real file (not `:memory:`) to reopen
/// across two `Database::new` calls. The returned guard removes the files when it is dropped.
///
/// The counter and process id keep names unique within a run. A file left by an earlier
/// run can reuse a name, so any existing file is removed first, and the files of runs that
/// ended long ago are swept (see [`remove_stale_temp_files`]).
pub fn temp_db_path(label: &str) -> TempDbPath {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    remove_stale_temp_files();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "{TEMP_FILE_PREFIX}{label}_{n}_{}.sqlite",
        std::process::id()
    ));
    remove_database_files(&path);
    TempDbPath(path)
}

/// A temp folder that removes itself when it is dropped, also after a failed assert. It
/// derefs to the folder's [`Path`]. On unix the drop makes the folder writable again first, so a
/// test may have made it read-only.
#[derive(Debug)]
pub struct TempDir {
    dir: PathBuf,
    _name: TempDbPath,
}

impl TempDir {
    /// Creates a fresh empty folder named after `label` in the temp folder.
    pub fn new(label: &str) -> Self {
        let name = temp_db_path(label);
        let dir = name.with_extension("d");
        std::fs::create_dir(&dir).expect("create the temp folder");
        Self { dir, _name: name }
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A database handle that owns its file's removal: the temp path removes its files when
/// it is dropped, whether the test passed or an assertion failed. It derefs to the [`Database`].
///
/// The handle is the first field, so it closes before the path removes the files (Windows
/// refuses to delete an open file). A test with a database of its own file never removes a
/// file by hand.
pub struct TempDb {
    db: Database,
    _file: TempDbPath,
}

impl Deref for TempDb {
    type Target = Database;

    fn deref(&self) -> &Database {
        &self.db
    }
}

/// Creates a fresh migrated database in a temp file (see [`temp_db_path`]) and returns it with
/// the guard that removes the files.
pub fn temp_db(label: &str) -> TempDb {
    let file = temp_db_path(label);
    let db = Database::new(Some(file.to_str().unwrap())).expect("create the temp database");
    TempDb { db, _file: file }
}

/// A test that panics (a failing assert) leaves no database behind: the file and its
/// `-wal`/`-shm`/`-journal` siblings are gone after the unwind. Cleanup by hand after the
/// asserts would be skipped by the panic and leak all of them.
#[test]
fn a_test_that_panics_leaves_no_database_behind() {
    let mut base = PathBuf::new();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let db = temp_db("panic_cleanup");
        db.conn
            .execute(
                "INSERT INTO diagram_entries (title, url) VALUES ('t', 'u')",
                [],
            )
            .unwrap();
        base = PathBuf::from(db.path().expect("a file database has a path"));
        assert!(
            base.exists(),
            "the database file exists while the test runs"
        );
        let mut wal = base.as_os_str().to_owned();
        wal.push("-wal");
        assert!(
            PathBuf::from(wal).exists(),
            "the open database has its -wal file, so the cleanup has siblings to remove"
        );
        panic!("the test fails after it wrote a row");
    }));

    assert!(outcome.is_err(), "the closure must have panicked");
    assert!(!base.as_os_str().is_empty(), "the path was recorded");
    for suffix in SIBLING_SUFFIXES {
        let mut name = base.as_os_str().to_owned();
        name.push(suffix);
        assert!(
            !PathBuf::from(&name).exists(),
            "{name:?} is left behind after a panic"
        );
    }
}

/// Dropping the guard removes the database file and the three files SQLite keeps beside
/// it, and leaves a neighbour with another name alone.
#[test]
fn dropping_the_temp_path_removes_the_database_and_its_siblings() {
    let path = temp_db_path("guard_drop");
    let base = path.to_path_buf();
    let neighbour = temp_db_path("guard_drop_neighbour");
    for suffix in SIBLING_SUFFIXES {
        let mut name = base.as_os_str().to_owned();
        name.push(suffix);
        std::fs::write(PathBuf::from(name), b"x").unwrap();
    }
    std::fs::write(&*neighbour, b"x").unwrap();

    drop(path);

    for suffix in SIBLING_SUFFIXES {
        let mut name = base.as_os_str().to_owned();
        name.push(suffix);
        assert!(
            !PathBuf::from(name).exists(),
            "the `{suffix}` file is removed"
        );
    }
    assert!(neighbour.exists(), "another test's file stays");
}

/// The sweep removes a matching file older than the limit, and keeps a fresh matching
/// file and an old file whose name does not start with the prefix. `now` is passed in, so the
/// ages are exact.
#[test]
fn the_stale_sweep_removes_only_old_files_with_the_test_prefix() {
    let dir = TempDir::new("sweep_dir");
    let write_aged = |name: &str, age: Duration| {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_hours(1000) - age)
            .unwrap();
    };
    write_aged(&format!("{TEMP_FILE_PREFIX}old"), Duration::from_hours(2));
    write_aged(&format!("{TEMP_FILE_PREFIX}fresh"), Duration::from_mins(5));
    write_aged("unrelated_old", Duration::from_hours(2));

    sweep_stale_files(&dir, SystemTime::UNIX_EPOCH + Duration::from_hours(1000));

    let kept = [
        dir.join(format!("{TEMP_FILE_PREFIX}old")).exists(),
        dir.join(format!("{TEMP_FILE_PREFIX}fresh")).exists(),
        dir.join("unrelated_old").exists(),
    ];
    assert_eq!(kept, [false, true, true]);
}

/// One `(title, url, ri, lw, volume, gear, facets_count)` row for
/// [`seed_pre_migration_db`].
pub(super) type SeedRow<'a> = (
    &'a str,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
);

/// Creates the *pre-migration* schema directly (bypassing `Database::new`, which always
/// migrates on open) and inserts one `diagram_entries`/`diagram_details` pair per
/// `SeedRow`, in the old TEXT-column shape. Migration tests use it to match the data of
/// a real `facet_diagrams.sqlite` catalogue.
pub(super) fn seed_pre_migration_db(path: &std::path::Path, rows: &[SeedRow<'_>]) {
    let conn = Connection::open(path).expect("open raw connection for seeding");
    create_design_tables(&conn).expect("create pre-migration schema");

    for (title, url, ri, lw, volume, gear, facets_count) in rows {
        conn.execute(
            "INSERT INTO diagram_entries (title, url, design_id) VALUES (?1, ?2, NULL)",
            params![title, url],
        )
        .expect("insert entry");
        let entry_id = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO diagram_details (
                    entry_id, page_url, competition_diagram, lw_ratio, refractive_index,
                    index_gear, volume, facets_count, shape, designer_info
                 ) VALUES (?1, '', NULL, ?2, ?3, ?4, ?5, ?6, NULL, NULL)",
            params![entry_id, lw, ri, gear, volume, facets_count],
        )
        .expect("insert detail");
    }
}
