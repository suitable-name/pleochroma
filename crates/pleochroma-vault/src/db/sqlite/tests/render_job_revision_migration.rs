//! The `render_jobs.revision` column: on a fresh database, added to a table from before it
//! existed (every job at 0), and idempotent however often the migration runs.

use super::{super::*, fixtures::temp_db_path};

/// `render_jobs` as a build before edit revisions wrote it: the same columns, without `revision`.
const OLD_RENDER_JOBS_SQL: &str = "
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
        snapshot TEXT NOT NULL
    );
    CREATE INDEX idx_render_jobs_position ON render_jobs (position, job_id);
    INSERT INTO render_jobs
        (position, kind, label, frames_total, output_path, created_at, updated_at,
         snapshot_version, snapshot)
    VALUES (1, 'still', 'old job', 1, 'old.png', 10, 10, 1, '{}');";

/// The `(name, not null, default)` of `render_jobs`'s columns in physical order.
fn render_job_columns(conn: &Connection) -> Vec<(String, i64, Option<String>)> {
    let mut stmt = conn.prepare("PRAGMA table_info(render_jobs)").unwrap();
    stmt.query_map([], |row| {
        Ok((
            row.get("name")?,
            row.get("notnull")?,
            row.get("dflt_value")?,
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

/// The position of `name` in `columns`.
fn position_of(columns: &[(String, i64, Option<String>)], name: &str) -> usize {
    columns
        .iter()
        .position(|(column, _, _)| column == name)
        .unwrap_or_else(|| panic!("no column {name}: {columns:?}"))
}

/// The `revision` column `NOT NULL DEFAULT 0`, in front of `snapshot`, in the table a fresh
/// library has.
#[test]
fn a_fresh_database_has_the_revision_column_before_the_snapshot_with_a_zero_default() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    let columns = render_job_columns(&db.conn);
    let revision = position_of(&columns, "revision");
    assert_eq!(
        columns[revision],
        ("revision".to_string(), 1, Some("0".to_string()))
    );
    assert!(revision < position_of(&columns, "snapshot"), "{columns:?}");
    assert_eq!(
        columns.last().map(|(name, _, _)| name.as_str()),
        Some("snapshot"),
        "the snapshot is the last column: {columns:?}"
    );
}

/// An old table gets the column appended with every existing job at 0, and a second open and a
/// direct re-run change nothing.
#[test]
fn an_old_render_jobs_table_gets_the_revision_column_and_keeps_its_jobs_at_zero() {
    let path = temp_db_path("render_job_revision");
    let path_text = path.to_str().unwrap();
    drop(Database::new(Some(path_text)).expect("create fresh db"));
    {
        let conn = Connection::open(&path).expect("open raw connection");
        conn.execute_batch("DROP TABLE render_jobs;")
            .expect("drop the current table");
        conn.execute_batch(OLD_RENDER_JOBS_SQL)
            .expect("write the old table");
    }

    let db = Database::new(Some(path_text)).expect("open + migrate");
    let columns = render_job_columns(&db.conn);
    let revision = position_of(&columns, "revision");
    assert_eq!(
        columns[revision],
        ("revision".to_string(), 1, Some("0".to_string()))
    );
    assert!(
        revision < position_of(&columns, "snapshot"),
        "the migration puts revision in front of the snapshot: {columns:?}"
    );
    let jobs: Vec<(String, i64)> = db
        .conn
        .prepare("SELECT label, revision FROM render_jobs")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(jobs, [("old job".to_string(), 0)]);

    db.add_render_job_revision().expect("re-run is a no-op");
    db.migrate_render_jobs_table().expect("re-run is a no-op");
    assert_eq!(render_job_columns(&db.conn), columns);
    drop(db);

    let reopened = Database::new(Some(path_text)).expect("second open changes nothing");
    assert_eq!(render_job_columns(&reopened.conn), columns);
    drop(reopened);
}

/// A database without the table (a read-only reader's file never opened by this build) is left
/// as it is by the column migration.
#[test]
fn the_revision_migration_does_nothing_when_the_table_is_absent() {
    let db = Database::new(Some(":memory:")).expect("create in-memory db");
    db.conn
        .execute_batch("DROP TABLE render_jobs;")
        .expect("drop the table");
    db.add_render_job_revision().expect("no table, no work");
    assert!(
        !Database::table_exists(&db.conn, "render_jobs").unwrap(),
        "the migration must not create the table"
    );
}
