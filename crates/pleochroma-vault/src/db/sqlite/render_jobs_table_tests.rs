//! Tests of the render jobs table and its filter words.

use super::{Database, tests::fixtures::temp_db_path};
use rusqlite::Connection;

/// `render_jobs` with `revision` behind `snapshot`, as older libraries have it.
const REVISION_LAST_SQL: &str = "
    CREATE TABLE render_jobs (
        job_id INTEGER PRIMARY KEY AUTOINCREMENT,
        position INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('still', 'tilt_video')),
        label TEXT NOT NULL,
        summary TEXT NOT NULL DEFAULT '',
        state TEXT NOT NULL DEFAULT 'queued'
            CHECK (state IN ('queued', 'running', 'paused', 'done', 'failed', 'cancelled')),
        frames_done INTEGER NOT NULL DEFAULT 0,
        frames_total INTEGER NOT NULL,
        output_path TEXT NOT NULL,
        result_path TEXT,
        error_text TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        started_at INTEGER,
        finished_at INTEGER,
        snapshot_version INTEGER NOT NULL,
        snapshot TEXT NOT NULL,
        revision INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX idx_render_jobs_position ON render_jobs (position, job_id);
    INSERT INTO render_jobs
        (position, kind, label, frames_total, output_path, created_at, updated_at,
         snapshot_version, snapshot, revision)
    VALUES (1, 'still', 'a', 1, 'a.png', 10, 10, 1, '{\"a\":1}', 0),
           (2, 'still', 'b', 1, 'b.png', 10, 10, 1, '{\"b\":2}', 3),
           (3, 'still', 'c', 1, 'c.png', 10, 10, 1, '{\"c\":3}', 5);
    DELETE FROM render_jobs WHERE job_id = 3;";

/// Opens a fresh library at `path`, swaps its `render_jobs` for `layout` and closes it again.
fn library_with_render_jobs(path: &str, layout: &str) {
    drop(Database::new(Some(path)).expect("create the library"));
    let conn = Connection::open(path).expect("open a raw connection");
    conn.execute_batch("DROP TABLE render_jobs;")
        .expect("drop the current table");
    conn.execute_batch(layout).expect("write the old layout");
}

/// The position of column `name` in `names`.
fn at(names: &[String], name: &str) -> usize {
    names
        .iter()
        .position(|column| column == name)
        .unwrap_or_else(|| panic!("no column {name}: {names:?}"))
}

/// The zoning reader runs no `PRAGMA table_info` probe per call. Its query goes
/// out directly and a table without the `version` column reads as version 1 (the way a
/// read-only file this build never opened looks); the one `column_exists` probe of the file is
/// the migration, which runs when the library is opened.
#[test]
fn the_render_job_zoning_reader_reads_a_versionless_table_without_a_probe() {
    let path = temp_db_path("zoning_probe");
    let text = path.to_str().unwrap();
    drop(Database::new(Some(text)).expect("create the library"));
    {
        let conn = Connection::open(text).unwrap();
        conn.execute_batch(
            "DROP TABLE render_job_zoning;
             CREATE TABLE render_job_zoning (job_id INTEGER PRIMARY KEY, zoned_json TEXT NOT NULL);
             INSERT INTO render_job_zoning (job_id, zoned_json) VALUES (7, '{\"z\":1}');",
        )
        .unwrap();
    }
    let reader = Database::open_read_only(text).expect("open read-only");
    assert_eq!(
        reader.load_render_job_zoning(7).unwrap(),
        Some((1, "{\"z\":1}".to_owned()))
    );
    assert_eq!(reader.load_render_job_zoning(8).unwrap(), None);
    drop(reader);

    // The opening migration (not the reader) adds the column, and the row keeps version 1.
    let db = Database::new(Some(text)).expect("open and migrate");
    assert!(Database::column_exists(&db.conn, "render_job_zoning", "version").unwrap());
    assert_eq!(
        db.load_render_job_zoning(7).unwrap(),
        Some((1, "{\"z\":1}".to_owned()))
    );
    drop(db);
}

/// `revision` is read by every list and sits in front of the large `snapshot`
/// in the table of a fresh library; a table from the build that put it behind the snapshot is
/// rebuilt on open with every row, the queue-order index and the `AUTOINCREMENT` sequence kept
/// (a deleted job's id is not handed out again), and a second open changes nothing.
#[test]
fn a_render_jobs_table_with_the_revision_behind_the_snapshot_is_rebuilt_on_open() {
    let path = temp_db_path("revision_order");
    let text = path.to_str().unwrap();
    library_with_render_jobs(text, REVISION_LAST_SQL);

    let before = {
        let conn = Connection::open(text).unwrap();
        Database::column_names(&conn, "render_jobs").unwrap()
    };
    assert!(
        at(&before, "revision") > at(&before, "snapshot"),
        "the control: the old layout has the revision behind the snapshot"
    );

    let db = Database::new(Some(text)).expect("open and migrate");
    let names = Database::column_names(&db.conn, "render_jobs").unwrap();
    assert!(at(&names, "revision") < at(&names, "snapshot"), "{names:?}");
    assert_eq!(names.last().map(String::as_str), Some("snapshot"));

    let jobs = db.list_render_jobs().unwrap();
    let listed: Vec<(i64, &str, u32)> = jobs
        .iter()
        .map(|job| (job.job_id, job.label.as_str(), job.revision))
        .collect();
    assert_eq!(listed, [(1, "a", 0), (2, "b", 3)]);
    let snapshot: String = db
        .conn
        .query_row(
            "SELECT snapshot FROM render_jobs WHERE job_id = 2",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(snapshot, "{\"b\":2}");
    let index_count: i64 = db
        .conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name = 'idx_render_jobs_position'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index_count, 1);
    db.conn
        .execute(
            "INSERT INTO render_jobs
                (position, kind, label, frames_total, output_path, created_at, updated_at,
                 snapshot_version, snapshot)
             VALUES (9, 'still', 'd', 1, 'd.png', 11, 11, 1, '{}')",
            [],
        )
        .unwrap();
    assert_eq!(
        db.conn.last_insert_rowid(),
        4,
        "the id of the deleted job 3 must not be handed out again"
    );
    drop(db);

    let again = Database::new(Some(text)).expect("second open");
    assert_eq!(
        Database::column_names(&again.conn, "render_jobs").unwrap(),
        names
    );
    assert_eq!(again.list_render_jobs().unwrap().len(), 3);
    drop(again);
}

/// A `render_jobs` table with a column this build does not know is not
/// rebuilt (the copy would lose that column); its rows stay as they are.
#[test]
fn a_render_jobs_table_with_an_unknown_column_is_not_rebuilt() {
    let path = temp_db_path("revision_order_unknown");
    let text = path.to_str().unwrap();
    let layout = format!("{REVISION_LAST_SQL} ALTER TABLE render_jobs ADD COLUMN extra TEXT;");
    library_with_render_jobs(text, &layout);
    let db = Database::new(Some(text)).expect("open");
    let names = Database::column_names(&db.conn, "render_jobs").unwrap();
    assert_eq!(names.last().map(String::as_str), Some("extra"), "{names:?}");
    assert!(at(&names, "revision") > at(&names, "snapshot"));
    assert_eq!(db.list_render_jobs().unwrap().len(), 2);
    drop(db);
}

/// `random_stamp` reads `SystemTime`, which panics on `wasm32-unknown-unknown`,
/// but it lives in `db`, which that target never builds: `db` exists only with the `sqlite`
/// feature, and both browser crates take this crate with `default-features = false`. The stamp
/// is in `1..=0x7FFF_FFFE` and the same for every connection to the file.
#[test]
fn the_library_stamp_is_native_only_and_in_range() {
    let lib = include_str!("../../lib.rs").replace("\r\n", "\n");
    assert!(
        lib.contains("#[cfg(feature = \"sqlite\")]\npub mod db;"),
        "db is gated by the sqlite feature"
    );
    for manifest in [
        include_str!("../../../../../apps/pleochroma-web/Cargo.toml"),
        include_str!("../../../../pleochroma-web-core/Cargo.toml"),
    ] {
        assert!(
            manifest
                .lines()
                .any(|line| line.starts_with("pleochroma-vault")
                    && line.contains("default-features = false")),
            "a browser crate takes the vault without its sqlite feature"
        );
    }
    let path = temp_db_path("random_stamp");
    let text = path.to_str().unwrap();
    let db = Database::new(Some(text)).expect("db");
    let stamp = db.library_stamp().unwrap();
    assert!((1..=0x7FFF_FFFE).contains(&stamp), "{stamp}");
    drop(db);
    let again = Database::new(Some(text)).expect("reopen");
    assert_eq!(again.library_stamp().unwrap(), stamp);
    drop(again);
}

/// Vault half (the unfiltered listing words "All" and the
/// empty text mean no filter): the in-memory search and the SQL search resolve a front end's shape and gear
/// text with one function, `filter_text`: the empty text and `"All"` mean no filter, any other
/// text restricts (and `"all"` is a text like any other).
#[test]
fn the_sql_and_the_in_memory_search_share_one_filter_text_rule() {
    use crate::local::search::filter_text as local;
    for text in ["", "All", "all", "Round", " 96 ", "ALL"] {
        assert_eq!(super::filter_text(text), local(text), "{text:?}");
    }
    assert_eq!(local(""), None);
    assert_eq!(local("All"), None);
    assert_eq!(local("all"), Some("all"));
    assert_eq!(local("Round"), Some("Round"));
}

/// A search box holding only blanks (or "All" between blanks) lists
/// everything, in the SQL search and in the in-memory search alike; other text is trimmed.
#[test]
fn blank_search_text_means_no_filter() {
    use crate::local::search::filter_text as local;
    for text in [" ", "\t", "  All  ", " \n "] {
        assert_eq!(local(text), None, "{text:?}");
        assert_eq!(super::filter_text(text), None, "{text:?}");
    }
    assert_eq!(local("  Round "), Some("Round"));
    assert_eq!(local(" 96 "), Some("96"));
    assert_eq!(super::filter_text(" 96 "), Some("96"));
}

/// A test that ends without a manual `drop` and `remove_file` still leaves no
/// file behind: `TempDbPath` removes the database files when it goes out of scope.
#[test]
fn a_temp_database_path_removes_its_files_when_it_drops() {
    let path = temp_db_path("temp_file_removal");
    let file = path.to_path_buf();
    let db = Database::new(Some(file.to_str().unwrap())).expect("create");
    assert!(file.exists());
    drop(db);
    drop(path);
    assert!(!file.exists(), "TempDbPath must remove the file");
}
