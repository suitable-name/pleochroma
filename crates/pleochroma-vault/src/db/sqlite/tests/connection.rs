//! Connection-level behaviour: WAL/`synchronous` pragmas on a temp-file database,
//! `open_read_only` against a WAL database, and that `:memory:` still migrates
//! correctly.

use super::{super::*, fixtures::temp_db_path};
use crate::db::sqlite::probe::check_can_open_within;
use crate::model::entry::FacetingDiagramEntry;
use std::{sync::Mutex, time::Duration};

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
}

#[test]
fn every_connection_of_the_vault_waits_equally_long() {
    let path = temp_db_path("busy_timeout");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create fresh db");
    let read_only = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
    let expected = i64::try_from(BUSY_TIMEOUT.as_millis()).unwrap();
    assert_eq!(expected, 5000);
    for handle in [&db, &read_only] {
        let wait: i64 = handle
            .conn
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .expect("read busy_timeout");
        assert_eq!(wait, expected);
    }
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
fn closed_library_with_one_entry(label: &str) -> super::fixtures::TempDbPath {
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
    let file = Database::open_read_only(path.to_str().unwrap()).expect("open the library file");
    assert_eq!(file.get_total_count().unwrap(), 1);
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
}

/// Only the immutable open says it is immutable, so a holder knows which connection
/// never sees a later commit. Fails when the flag is lost or set on a plain read-only open.
#[test]
fn only_the_immutable_open_reports_itself_immutable() {
    let path = closed_library_with_one_entry("immutable_flag");
    let path_text = path.to_str().unwrap();

    let immutable = Database::open_read_only_immutable(path_text).expect("immutable open");
    assert!(immutable.is_immutable());
    assert_eq!(immutable.get_total_count().unwrap(), 1);
    drop(immutable);

    let plain = Database::open_read_only(path_text).expect("plain open");
    assert!(!plain.is_immutable());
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

    let dir = super::fixtures::TempDir::new("read_only_folder");
    let path = dir.join("library.sqlite");
    let db = Database::new(Some(path.to_str().unwrap())).expect("create the library");
    save_one_entry(&db, "Real");
    drop(db);

    std::fs::set_permissions(&*dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let can_still_write = std::fs::File::create(dir.join("probe")).is_ok();
    if can_still_write {
        // Running as root (or on a file system that ignores the mode bits) keeps the folder
        // writable, so the plain open works and the fallback is never reached: say so.
        crate::test_designs::report_skip(
            "open_read_only_reads_a_library_in_a_folder_it_cannot_write: the folder stays \
             writable here (running as root?), so the immutable fallback is not exercised",
        );
    } else {
        let ro = Database::open_read_only(path.to_str().unwrap()).expect("open read-only");
        assert_eq!(ro.get_total_count().unwrap(), 1);
    }
    // The guard makes the folder writable again and removes it, also after a failed assert.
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
}

/// The generation a build writes into a library, read back from the file.
fn stored_generation(path: &std::path::Path) -> Option<i64> {
    let conn = Connection::open(path).unwrap();
    Database::stored_writer_generation(&conn).unwrap()
}

/// A fresh library records the writer generation, and a second open keeps the one row.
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
}

#[test]
fn a_library_is_tried_for_writing_and_left_as_it_was() {
    let path = closed_library_with_one_entry("probe_current");
    let path_text = path.to_str().unwrap();
    let before = std::fs::read(&path).unwrap();
    Database::check_can_open(path_text).expect("the library opens");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    for suffix in ["-wal", "-shm", "-journal"] {
        let side = format!("{path_text}{suffix}");
        assert!(!std::path::Path::new(&side).exists(), "{side}");
    }
    let probed: i64 = Connection::open(&path)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'library_open_probe'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(probed, 0);

    let missing = temp_db_path("probe_missing");
    assert!(Database::check_can_open(missing.to_str().unwrap()).is_err());
    assert!(!missing.exists());

    let garbage = temp_db_path("probe_garbage");
    std::fs::write(&garbage, vec![b'x'; 4096]).unwrap();
    assert!(Database::check_can_open(garbage.to_str().unwrap()).is_err());
}

#[test]
fn a_newer_a_current_and_an_old_library_are_told_apart() {
    let path = temp_db_path("probe_generation");
    let path_text = path.to_str().unwrap();
    drop(Database::new(Some(path_text)).expect("create fresh db"));
    let set = |generation: i64| {
        Connection::open(&path)
            .unwrap()
            .execute("UPDATE library_writer SET min_generation = ?1", [generation])
            .unwrap()
    };

    set(WRITER_GENERATION + 1);
    let before = std::fs::read(&path).unwrap();
    let error = Database::check_can_open(path_text).expect_err("a newer library is refused");
    assert_eq!(
        error.downcast_ref::<LibraryTooNew>(),
        Some(&LibraryTooNew {
            file_generation: WRITER_GENERATION + 1,
            own_generation: WRITER_GENERATION,
        })
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);

    set(WRITER_GENERATION);
    Database::check_can_open(path_text).expect("the current generation opens");

    let old = temp_db_path("probe_old");
    super::fixtures::seed_pre_migration_db(&old, &[("A", "url-a", None, None, None, None, None)]);
    Database::check_can_open(old.to_str().unwrap()).expect("an old library opens");
    assert_eq!(stored_generation(&old), None);
    let tables: i64 = Connection::open(&old)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'library_writer'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(tables, 0);
}

#[test]
fn a_library_that_cannot_be_written_now_is_refused() {
    let path = closed_library_with_one_entry("probe_blocked");
    let path_text = path.to_str().unwrap();

    let before = std::fs::metadata(&path).unwrap().permissions();
    let mut read_only = before.clone();
    read_only.set_readonly(true);
    std::fs::set_permissions(&path, read_only).unwrap();
    if std::fs::OpenOptions::new().write(true).open(&path).is_ok() {
        crate::test_designs::report_skip(
            "a_library_that_cannot_be_written_now_is_refused: this user may write every file",
        );
    } else {
        assert!(Database::check_can_open(path_text).is_err());
    }
    std::fs::set_permissions(&path, before).unwrap();

    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let error = check_can_open_within(path_text, Duration::from_millis(50))
        .expect_err("another program holds the library");
    assert!(
        error.chain().any(|cause| matches!(
            cause.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(failure, _))
                if failure.code == rusqlite::ErrorCode::DatabaseBusy
        )),
        "{error:?}"
    );
    other.execute_batch("ROLLBACK").unwrap();
    check_can_open_within(path_text, Duration::from_millis(50)).expect("the library is free");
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
}
