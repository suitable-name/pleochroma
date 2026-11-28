//! Connection-level behaviour: WAL/`synchronous` pragmas on a temp-file database,
//! `open_read_only` against a WAL database, and that `:memory:` still migrates
//! correctly.

use super::{super::*, fixtures::temp_db_path};
use crate::model::entry::FacetingDiagramEntry;
use std::sync::Mutex;

/// Removes `path` plus its `-wal`/`-shm` siblings, if any -- the cleanup a WAL-mode
/// temp-db test needs beyond the plain `std::fs::remove_file(&path)` every other test
/// here uses (a non-WAL database never has those siblings, so this is safe to call
/// unconditionally).
fn remove_db_and_wal_files(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(path.with_extension("sqlite-wal"));
    let _ = std::fs::remove_file(path.with_extension("sqlite-shm"));
}

#[test]
fn wal_is_enabled_on_a_temp_file_db() {
    let path = temp_db_path("wal_enabled");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");

    let journal_mode: String = db
        .conn
        .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
        .expect("read journal_mode");
    assert_eq!(
        journal_mode.to_ascii_lowercase(),
        "wal",
        "Database::new should enable WAL on a temp-file database"
    );

    let synchronous: i64 = db
        .conn
        .query_row("PRAGMA synchronous;", [], |row| row.get(0))
        .expect("read synchronous");
    // SQLite reports `synchronous` back as an integer: 0=OFF, 1=NORMAL, 2=FULL.
    assert_eq!(
        synchronous, 1,
        "Database::new should set synchronous=NORMAL"
    );

    remove_db_and_wal_files(&path);
}

/// The writer stays open across the read-only open, so the committed row lives in the
/// `-wal` file (a closing writer checkpoints and removes it) and the reader must go
/// through the WAL machinery to see it.
#[test]
fn open_read_only_succeeds_on_a_wal_db_after_a_write() {
    let path = temp_db_path("wal_read_only");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");
    // A real write beyond schema creation, so there's committed WAL content to
    // read back.
    db.conn
        .execute(
            "INSERT INTO diagram_entries (title, url) VALUES ('t', 'u')",
            [],
        )
        .expect("insert a row");

    let wal_path = path.with_extension("sqlite-wal");
    assert!(
        wal_path.exists(),
        "the live writer must have left a -wal file at {}",
        wal_path.display()
    );

    let ro = Database::open_read_only(path.to_str().unwrap())
        .expect("open_read_only should succeed against a WAL database with a live writer");
    let count: i64 = ro
        .conn
        .query_row("SELECT COUNT(*) FROM diagram_entries", [], |row| row.get(0))
        .expect("read back the row count");
    assert_eq!(count, 1);

    drop(ro);
    drop(db);
    remove_db_and_wal_files(&path);
}

#[test]
fn memory_db_still_works() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");

    // `:memory:` always reports `journal_mode` as `memory` and cannot be changed --
    // `Database::new` must not have failed trying.
    let journal_mode: String = db
        .conn
        .query_row("PRAGMA journal_mode;", [], |row| row.get(0))
        .expect("read journal_mode");
    assert_eq!(journal_mode.to_ascii_lowercase(), "memory");

    // Schema creation/migration still ran against it.
    assert!(Database::column_exists(&db.conn, "diagram_entries", "source_id").unwrap());
}

/// `open_read_only` retries with `immutable=1` only for CANTOPEN and READONLY: any other
/// failure is not helped by the fallback.
#[test]
fn is_cantopen_or_readonly_matches_only_those_two_codes() {
    let cantopen = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
        None,
    );
    let readonly = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_READONLY),
        None,
    );
    let busy =
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None);
    assert!(is_cantopen_or_readonly(&cantopen));
    assert!(is_cantopen_or_readonly(&readonly));
    assert!(
        !is_cantopen_or_readonly(&busy),
        "a busy/locked failure must not trigger the immutable=1 fallback"
    );
}

/// The `immutable=1` fallback is gated on there being no pending `-wal` writes: a
/// nonexistent or zero-length `-wal` file both count as "none pending".
#[test]
fn has_pending_wal_file_detects_only_a_nonempty_wal_sibling() {
    let path = temp_db_path("pending_wal_detection");
    let base = path.to_str().unwrap();

    assert!(
        !has_pending_wal_file(base),
        "no -wal file at all must count as no pending writes"
    );

    let wal_path = format!("{base}-wal");
    std::fs::write(&wal_path, b"").unwrap();
    assert!(
        !has_pending_wal_file(base),
        "an empty -wal file must count as no pending writes"
    );

    std::fs::write(&wal_path, [1u8, 2, 3, 4]).unwrap();
    assert!(
        has_pending_wal_file(base),
        "a nonempty -wal file must count as pending writes"
    );

    let _ = std::fs::remove_file(&wal_path);
}

/// A design saved through `db`, so a library has something to count.
fn save_one_entry(db: &Database, name: &str) {
    db.save_diagram_entry(
        &FacetingDiagramEntry {
            title: name.to_string(),
            url: format!("local://{name}.asc"),
            design_id: String::new(),
        },
        "local-import",
    )
    .expect("save an entry");
}

/// Creates a library file holding one design and closes it, so its `-wal` file is gone.
fn closed_library_with_one_entry(label: &str) -> std::path::PathBuf {
    let path = temp_db_path(label);
    let db = Database::new(Some(path.to_str().unwrap())).expect("create the library");
    save_one_entry(&db, "Real");
    drop(db);
    path
}

/// The handle knows the file it opened, and an in-memory handle has none.
#[test]
fn path_is_the_file_the_handle_opened() {
    let path = temp_db_path("handle_path");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");
    assert_eq!(
        std::fs::canonicalize(db.path().expect("a file database has a path")).unwrap(),
        std::fs::canonicalize(&path).unwrap()
    );
    let ro = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
    assert!(ro.path().is_some());
    assert_eq!(Database::new(Some(":memory:")).unwrap().path(), None);
    drop(ro);
    drop(db);
    remove_db_and_wal_files(&path);
}

/// The application can hold the path of a library file while its handle is the in-memory
/// database it fell back to. Reads must come from the handle: the file holds a design the
/// handle never saw, and the handle's own writes never reach the file.
#[test]
fn with_read_connection_reads_the_database_the_handle_has_open() {
    let path = closed_library_with_one_entry("read_connection_memory_handle");
    let shared = Mutex::new(Database::new(Some(":memory:")).expect("in-memory fallback"));
    save_one_entry(&shared.lock().unwrap(), "InMemory");
    save_one_entry(&shared.lock().unwrap(), "InMemoryToo");

    let handle_path = shared.lock().unwrap().path().map(str::to_owned);
    assert_eq!(handle_path, None);
    let count = Database::with_read_connection_for(handle_path.as_deref(), &shared, |db| {
        db.get_total_count().unwrap()
    });
    assert_eq!(count, 2, "the handle holds two designs, the file one");
    remove_db_and_wal_files(&path);
}

/// A handle on a file is read through a second connection to that same file, which sees the
/// handle's committed writes and does not take the shared lock.
#[test]
fn with_read_connection_for_reads_the_handles_file_without_its_lock() {
    let path = temp_db_path("read_connection_file_handle");
    let shared = Mutex::new(Database::new(Some(path.to_str().unwrap())).expect("create"));
    save_one_entry(&shared.lock().unwrap(), "Saved");
    let handle_path = shared.lock().unwrap().path().map(str::to_owned);

    // While another thread's long operation holds the shared lock, a read still completes.
    let held = shared.lock().unwrap();
    let count = Database::with_read_connection_for(handle_path.as_deref(), &shared, |db| {
        db.get_total_count().unwrap()
    });
    assert_eq!(count, 1);
    drop(held);
    drop(shared);
    remove_db_and_wal_files(&path);
}

/// A file that does not open read-only falls back to the shared handle.
#[test]
fn with_read_connection_for_falls_back_to_the_handle_when_the_file_does_not_open() {
    let shared = Mutex::new(Database::new(Some(":memory:")).expect("in-memory"));
    save_one_entry(&shared.lock().unwrap(), "InMemory");
    let missing = temp_db_path("read_connection_missing");
    let count = Database::with_read_connection_for(missing.to_str(), &shared, |db| {
        db.get_total_count().unwrap()
    });
    assert_eq!(count, 1);
}

/// `open_read_only` must not return a connection that fails at its first query: a file that
/// is not a database is refused at the open.
#[test]
fn open_read_only_refuses_a_file_that_is_not_a_database() {
    let path = temp_db_path("read_only_garbage");
    std::fs::write(&path, vec![b'x'; 4096]).unwrap();
    assert!(Database::open_read_only(path.to_str().unwrap()).is_err());
    let _ = std::fs::remove_file(&path);
}

/// The `immutable=1` fallback opens a cleanly closed WAL library and reads it.
#[test]
fn the_immutable_fallback_reads_a_closed_wal_library() {
    let path = closed_library_with_one_entry("immutable_fallback");
    let path_text = path.to_str().unwrap();
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let cantopen = rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN),
        None,
    );

    let conn = Database::open_immutable(path_text, flags, &cantopen).expect("immutable open");
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM diagram_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);

    // Any other failure is not answered with the fallback.
    let busy =
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None);
    assert!(Database::open_immutable(path_text, flags, &busy).is_err());

    // Neither is a library with pending writes in its -wal file: it would read stale data.
    let wal_path = format!("{path_text}-wal");
    std::fs::write(&wal_path, [1u8, 2, 3, 4]).unwrap();
    let refused = Database::open_immutable(path_text, flags, &cantopen)
        .expect_err("pending -wal writes refuse the fallback");
    assert!(refused.to_string().contains("not attempted"), "{refused}");

    let _ = std::fs::remove_file(&wal_path);
    remove_db_and_wal_files(&path);
}

/// The URI names the file with `immutable=1`, and the characters SQLite's URI parser treats
/// specially are percent-encoded.
#[test]
fn the_immutable_uri_encodes_special_characters_and_normalizes_separators() {
    assert_eq!(
        to_sqlite_immutable_uri(r"C:\dir\a#b?c%d.sqlite"),
        "file:C:/dir/a%23b%3fc%25d.sqlite?immutable=1"
    );
    assert_eq!(
        to_sqlite_immutable_uri("/tmp/plain.sqlite"),
        "file:/tmp/plain.sqlite?immutable=1"
    );
}

/// A WAL library in a folder the reader cannot write to: the plain read-only open cannot
/// create the `-shm` file, and the reader must still get its designs through the fallback.
#[cfg(unix)]
#[test]
fn open_read_only_reads_a_library_in_a_folder_it_cannot_write() {
    use std::os::unix::fs::PermissionsExt;

    let dir = temp_db_path("read_only_folder").with_extension("d");
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("library.sqlite");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create the library");
    save_one_entry(&db, "Real");
    drop(db);

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let can_still_write = std::fs::File::create(dir.join("probe")).is_ok();
    if !can_still_write {
        let ro = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
        assert_eq!(ro.get_total_count().unwrap(), 1);
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every transaction of the read-write connection takes the write lock when it begins, so a
/// second process cannot slip a write in between its read and its write.
#[test]
fn transactions_of_the_writer_begin_immediate() {
    let path = temp_db_path("immediate_transactions");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");
    let tx = db.conn.unchecked_transaction().unwrap();

    let other = Connection::open(&path).unwrap();
    other.busy_timeout(std::time::Duration::ZERO).unwrap();
    let busy = other
        .execute_batch("BEGIN IMMEDIATE;")
        .expect_err("the open transaction must hold the write lock");
    assert!(
        matches!(
            busy,
            rusqlite::Error::SqliteFailure(ref e, _)
                if e.code == rusqlite::ffi::ErrorCode::DatabaseBusy
        ),
        "{busy:?}"
    );

    drop(tx);
    other
        .execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
        .expect("the lock is free once the transaction ended");
    drop(other);
    drop(db);
    remove_db_and_wal_files(&path);
}

/// The generation a build writes into a library, read back from the file.
fn stored_generation(path: &std::path::Path) -> Option<i64> {
    let conn = Connection::open(path).unwrap();
    Database::stored_writer_generation(&conn).unwrap()
}

#[test]
fn a_fresh_library_records_the_writer_generation_and_a_second_open_keeps_it() {
    let path = temp_db_path("writer_generation_fresh");
    let path_text = path.to_str().unwrap();
    drop(Database::new(Some(path_text)).expect("create fresh db"));
    assert_eq!(stored_generation(&path), Some(WRITER_GENERATION));

    drop(Database::new(Some(path_text)).expect("a second open"));
    assert_eq!(stored_generation(&path), Some(WRITER_GENERATION));
    let rows: i64 = Connection::open(&path)
        .unwrap()
        .query_row("SELECT COUNT(*) FROM library_writer", [], |row| row.get(0))
        .unwrap();
    assert_eq!(rows, 1);
    remove_db_and_wal_files(&path);
}

/// A library from before the generation existed passes, and gets the current one; so does
/// an in-memory database.
#[test]
fn a_library_without_a_generation_is_opened_and_stamped() {
    let path = temp_db_path("writer_generation_absent");
    super::fixtures::seed_pre_migration_db(&path, &[("A", "url-a", None, None, None, None, None)]);
    assert_eq!(stored_generation(&path), None, "the old file has no row");
    drop(Database::new(Some(path.to_str().unwrap())).expect("open an old library"));
    assert_eq!(stored_generation(&path), Some(WRITER_GENERATION));
    remove_db_and_wal_files(&path);

    let memory = Database::new(Some(":memory:")).expect("in-memory db");
    assert_eq!(
        Database::stored_writer_generation(&memory.conn).unwrap(),
        Some(WRITER_GENERATION)
    );
}

/// A library whose stored generation is lower is raised to the current one.
#[test]
fn a_lower_writer_generation_is_raised() {
    let path = temp_db_path("writer_generation_lower");
    drop(Database::new(Some(path.to_str().unwrap())).expect("create fresh db"));
    Connection::open(&path)
        .unwrap()
        .execute("UPDATE library_writer SET min_generation = 0", [])
        .unwrap();
    drop(Database::new(Some(path.to_str().unwrap())).expect("open"));
    assert_eq!(stored_generation(&path), Some(WRITER_GENERATION));
    remove_db_and_wal_files(&path);
}

/// A library written by a newer build is refused with `LibraryTooNew` and nothing in the file
/// changes.
#[test]
fn a_library_from_a_newer_build_is_refused_and_left_untouched() {
    let path = temp_db_path("writer_generation_newer");
    drop(Database::new(Some(path.to_str().unwrap())).expect("create fresh db"));
    Connection::open(&path)
        .unwrap()
        .execute(
            "UPDATE library_writer SET min_generation = ?1",
            [WRITER_GENERATION + 1],
        )
        .unwrap();
    let before = std::fs::read(&path).unwrap();

    let error = Database::new(Some(path.to_str().unwrap()))
        .err()
        .expect("a newer library must be refused");
    let too_new = error
        .downcast_ref::<LibraryTooNew>()
        .expect("the error is a LibraryTooNew");
    assert_eq!(
        *too_new,
        LibraryTooNew {
            file_generation: WRITER_GENERATION + 1,
            own_generation: WRITER_GENERATION,
        }
    );
    assert!(error.to_string().contains("newer Pleochroma"), "{error}");
    assert!(error.to_string().contains("Update"), "{error}");

    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "the file must not change"
    );
    assert_eq!(stored_generation(&path), Some(WRITER_GENERATION + 1));
    remove_db_and_wal_files(&path);
}
