//! A design and its mirror record are stored together, and what the tests use to refuse one write
//! of the library.

use crate::{
    options::{MirrorCounts, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

const URL: &str = "https://example.test/1";

/// Makes every insert into `table` of the library file at `path` fail.
pub(super) fn refuse_inserts(path: &Path, table: &str) {
    run_sql(
        path,
        &format!(
            "CREATE TRIGGER refuse_{table} BEFORE INSERT ON {table}
             BEGIN SELECT RAISE(ABORT, 'refused'); END;"
        ),
    );
}

/// Takes back [`refuse_inserts`].
pub(super) fn allow_inserts(path: &Path, table: &str) {
    run_sql(path, &format!("DROP TRIGGER refuse_{table};"));
}

fn run_sql(path: &Path, sql: &str) {
    rusqlite::Connection::open(path)
        .expect("a second connection")
        .execute_batch(sql)
        .expect("the statement runs");
}

fn sync(db: &Arc<Mutex<Database>>, transport: &FakeTransport) -> MirrorCounts {
    let outcome = run_mirror_sync(
        db,
        transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    counts
}

#[test]
fn a_design_whose_record_failed_is_retried_by_the_next_sync() {
    let (db, path) = temp_db();
    let transport = FakeTransport::new(
        vec![design_summary(1, "First", URL, "v1")],
        vec![design_record(1, "First", URL, "v1")],
    );

    refuse_inserts(&path, "library_mirror_state");
    let counts = sync(&db, &transport);
    assert_eq!((counts.failed, counts.new_count), (1, 0));
    assert_eq!(
        db.lock().unwrap().diagram_entry_id_for_url(URL).unwrap(),
        None
    );

    allow_inserts(&path, "library_mirror_state");
    let counts = sync(&db, &transport);
    assert_eq!(
        (
            counts.new_count,
            counts.local_conflicts_skipped,
            counts.failed
        ),
        (1, 0, 0)
    );

    assert_eq!(sync(&db, &transport).skipped_unchanged, 1);
    drop(db);
    std::fs::remove_file(&path).ok();
}
