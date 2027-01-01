//! The pass and the shared library handle it writes through.

use crate::{
    options::{MirrorCounts, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_vault::db::sqlite::Database;
use std::{
    sync::{Arc, Mutex, atomic::AtomicBool, mpsc},
    time::Duration,
};

/// Two remote designs.
fn transport() -> FakeTransport {
    let summaries = vec![
        design_summary(1, "One", "https://example.test/1", "v1"),
        design_summary(2, "Two", "https://example.test/2", "v1"),
    ];
    let designs = vec![
        design_record(1, "One", "https://example.test/1", "v1"),
        design_record(2, "Two", "https://example.test/2", "v1"),
    ];
    FakeTransport::new(summaries, designs)
}

/// One pass of [`transport`] into `db`, telling `after_row` about each design.
fn pass(db: &Arc<Mutex<Database>>, mut after_row: impl FnMut(usize)) -> MirrorCounts {
    let outcome = run_mirror_sync(
        db,
        &transport(),
        "remote-library:example.test:9443",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |progress| after_row(progress.processed),
    );
    match outcome {
        MirrorOutcome::Completed(counts) => counts,
        other => panic!("the pass completes: {other:?}"),
    }
}

/// The design library's lock: a pass over unchanged designs takes the shared lock for
/// none of them, so a window that asks between two designs gets it and keeps it. It fails (the
/// pass does not finish while the lock is held) when the next design is read through the
/// handle.
#[test]
fn a_pass_over_unchanged_designs_finishes_while_another_caller_holds_the_library() {
    let (db, path) = temp_db();
    assert_eq!(pass(&db, |_| {}).new_count, 2);
    let undisturbed = pass(&db, |_| {});
    assert_eq!(undisturbed.skipped_unchanged, 2);

    let (row_done, first_row) = mpsc::channel();
    let (go_on, may_go_on) = mpsc::channel();
    let (finished, counts) = mpsc::channel();
    let worker = std::thread::spawn({
        let db = Arc::clone(&db);
        move || {
            let counts = pass(&db, |processed| {
                if processed == 1 {
                    row_done.send(()).expect("the test listens");
                    may_go_on.recv().expect("the test answers");
                }
            });
            finished.send(counts)
        }
    });
    // The limits only end a failing run.
    let limit = Duration::from_secs(60);
    first_row.recv_timeout(limit).expect("the first design");
    let held = db
        .try_lock()
        .expect("the library is free between two designs");
    go_on.send(()).expect("the pass waits");
    let held_counts = counts.recv_timeout(limit);
    drop(held);
    worker.join().expect("the pass thread ends").ok();

    assert_eq!(held_counts, Ok(undisturbed));
    drop(db);
    std::fs::remove_file(&path).ok();
}
