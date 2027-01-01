//! The library copy holds one revision of linked rows while another
//! connection commits and checkpoints during the copy, and never writes to the original.

use crate::support::{Ctx, library_source::copy_database_observed};
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
};

/// Linked rows per table, many enough that the middle of the copy lies inside the row transfer.
const ROWS: i64 = 400;

/// What a database holds: the distinct revisions and the row count of parent and child.
type Revision = (String, i64, String, i64);

/// The complete state before the commit.
fn before() -> Revision {
    ("old".to_owned(), ROWS, "old".to_owned(), ROWS)
}

/// The complete state after the commit.
fn after() -> Revision {
    ("new".to_owned(), ROWS + 1, "new".to_owned(), ROWS + 1)
}

/// A WAL library with linked rows and two queued jobs, its rows still in the `-wal` file.
fn seed(source: &Path) -> rusqlite::Result<Connection> {
    let db = Connection::open(source)?;
    db.execute_batch(&format!(
        "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; PRAGMA foreign_keys=ON; \
         CREATE TABLE parent(id INTEGER PRIMARY KEY, revision TEXT NOT NULL); \
         CREATE TABLE child(id INTEGER PRIMARY KEY, \
             parent_id INTEGER NOT NULL REFERENCES parent(id), revision TEXT NOT NULL); \
         CREATE TABLE render_jobs(id INTEGER PRIMARY KEY); \
         BEGIN; \
         WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {ROWS}) \
             INSERT INTO parent SELECT i, 'old' FROM n; \
         INSERT INTO child SELECT id, id, 'old' FROM parent; \
         INSERT INTO render_jobs VALUES (7), (8); \
         COMMIT;"
    ))?;
    Ok(db)
}

/// One transaction that changes both tables, followed by a checkpoint.
fn commit(writer: &Connection) -> rusqlite::Result<()> {
    writer.execute_batch(&format!(
        "BEGIN IMMEDIATE; \
         UPDATE parent SET revision = 'new'; \
         UPDATE child SET revision = 'new'; \
         INSERT INTO parent VALUES ({next}, 'new'); \
         INSERT INTO child VALUES ({next}, {next}, 'new'); \
         COMMIT; \
         PRAGMA wal_checkpoint(PASSIVE);",
        next = ROWS + 1
    ))
}

fn revision(db: &Connection) -> rusqlite::Result<Revision> {
    db.query_row(
        "SELECT (SELECT group_concat(DISTINCT revision) FROM parent), \
                (SELECT COUNT(*) FROM parent), \
                (SELECT group_concat(DISTINCT revision) FROM child), \
                (SELECT COUNT(*) FROM child)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )
}

fn jobs(db: &Connection) -> rusqlite::Result<Vec<i64>> {
    db.prepare("SELECT id FROM render_jobs ORDER BY id")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Integrity and foreign keys of the copy: `("ok", 0)` when both hold.
fn health(db: &Connection) -> rusqlite::Result<(String, usize)> {
    let integrity = db.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    let broken = db
        .prepare("PRAGMA foreign_key_check")?
        .query_map([], |_| Ok(()))?
        .count();
    Ok((integrity, broken))
}

/// Copies with a progress callback on the source; `on_call` gets the number of each call.
fn copy_counting(
    source: &Path,
    target: &Path,
    calls: &Arc<AtomicUsize>,
    mut on_call: impl FnMut(usize) + Send + 'static,
) -> Result<(), String> {
    let calls = Arc::clone(calls);
    copy_database_observed(source, target, move |connection| {
        connection
            .progress_handler(
                1,
                Some(move || {
                    on_call(calls.fetch_add(1, Ordering::SeqCst) + 1);
                    false
                }),
            )
            .map_err(|e| e.to_string())
    })
}

fn check_overlapped_copy(ctx: &mut Ctx<'_>) -> Result<(), String> {
    let text = |e: rusqlite::Error| e.to_string();
    let source = ctx.scratch_file("revision-source.sqlite");
    let quiet = ctx.scratch_file("revision-quiet.sqlite");
    let target = ctx.scratch_file("revision-target.sqlite");
    let writer = seed(&source).map_err(text)?;

    // The quiescent control also counts how long one copy of this data runs.
    let total = Arc::new(AtomicUsize::new(0));
    copy_counting(&source, &quiet, &total, |_| ())?;
    let total = total.load(Ordering::SeqCst);
    let quiet_copy = Connection::open(&quiet).map_err(text)?;
    ctx.expect(
        revision(&quiet_copy).map_err(text)? == before(),
        "harness-infra",
        "a quiet copy must hold the rows as they are",
    );
    ctx.expect(
        total > usize::try_from(ROWS).unwrap_or(usize::MAX),
        "harness-infra",
        format!("the copy ran too few steps to be interrupted: {total}"),
    );

    // The same copy, with a commit and a checkpoint half way through it.
    let half = total / 2;
    let (sender, committed) = mpsc::sync_channel::<Result<(), String>>(1);
    copy_counting(&source, &target, &Arc::default(), move |call| {
        if call == half {
            // The receiver outlives the copy, and the capacity holds this one message.
            sender
                .try_send(commit(&writer).map_err(|e| e.to_string()))
                .ok();
        }
    })?;
    let overlap = committed.try_recv();
    ctx.expect(
        overlap == Ok(Ok(())),
        "harness-infra",
        format!("the commit must happen during the copy: {overlap:?}"),
    );

    let copy = Connection::open(&target).map_err(text)?;
    let held = revision(&copy).map_err(text)?;
    ctx.expect(
        held == before(),
        "harness-infra",
        format!("the copy must hold the one revision it started from, got {held:?}"),
    );
    let healthy = health(&copy).map_err(text)?;
    ctx.expect(
        healthy == ("ok".to_owned(), 0),
        "harness-infra",
        format!("the copy fails its integrity or foreign key check: {healthy:?}"),
    );
    ctx.expect(
        jobs(&copy).map_err(text)?.is_empty(),
        "harness-infra",
        "queued jobs of the original stayed in the copy",
    );

    copy.execute_batch("UPDATE parent SET revision = 'copy'")
        .map_err(text)?;
    let original = Connection::open(&source).map_err(text)?;
    let kept = (
        revision(&original).map_err(text)?,
        jobs(&original).map_err(text)?,
    );
    ctx.expect(
        kept == (after(), vec![7, 8]),
        "harness-infra",
        format!("the original must keep its commit and both queued jobs, got {kept:?}"),
    );
    Ok(())
}

/// A copy that mixes revisions, or that deletes jobs in the original, is a finding.
pub(super) fn library_copy_holds_one_revision_under_writes(ctx: &mut Ctx<'_>) {
    let checked = check_overlapped_copy(ctx);
    ctx.expect(
        checked.is_ok(),
        "harness-infra",
        format!("the overlapped copy check could not run: {checked:?}"),
    );
}
