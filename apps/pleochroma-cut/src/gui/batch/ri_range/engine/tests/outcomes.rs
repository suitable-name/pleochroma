//! What becomes of a design of the batch: the reasons of its failures and the answers of the
//! remote.

use super::{super::super::remote::fetch_range_remote, *};
use crate::{
    gui::batch::{remote_peer::Shortfall, scripted_clock::ScriptedClock},
    settings::WorkerSettings,
};
use std::time::Duration;

/// A library in a file with one Sapphire design called "Oval 7".
struct FileLibrary {
    db: Mutex<Database>,
    angle_table_entries: Mutex<BTreeSet<i64>>,
    path: std::path::PathBuf,
    entry_id: i64,
    _folder: tempfile::TempDir,
}

impl FileLibrary {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let path = folder.path().join("vault.sqlite");
        let library = Database::new(Some(path.to_str().expect("a UTF-8 path")))
            .expect("the database opens");
        let selection = MaterialSelection {
            name: Some("Sapphire".to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let entry_id =
            store_titled_design_file(&library, "Oval 7", "oval.psdd", text.into_bytes());
        Self {
            db: Mutex::new(library),
            angle_table_entries: Mutex::new(BTreeSet::new()),
            path,
            entry_id,
            _folder: folder,
        }
    }

    /// Runs `sql` through a second connection.
    fn alter(&self, sql: &str) {
        rusqlite::Connection::open(&self.path)
            .expect("a second connection opens")
            .execute_batch(sql)
            .expect("the change applies");
    }

    fn ctx(&self) -> BatchContext<'_> {
        BatchContext::for_tests(&self.db, &self.angle_table_entries)
    }
}

/// The batch of one design over `fetch`, with a scripted clock.
fn scripted_batch(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    fetch: &RangeFetch<'_>,
    clock: &ScriptedClock,
) -> ((u32, u32), Progress) {
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    run_remote_batch(
        ctx,
        entry_id,
        fetch,
        LaneClock {
            now: &now,
            wait: &wait,
        },
    )
}

#[test]
fn a_dispatcher_of_the_ri_batch_stores_what_the_second_answer_brings() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = sapphire_design(&db);
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let calls = AtomicU32::new(0);
    let fetch = |_: &ResolvedDesign, _: &AtomicBool| {
        if calls.fetch_add(1, Ordering::Relaxed) == 0 {
            RemoteReply::Short(Shortfall::Busy("x".into()))
        } else {
            RemoteReply::Range(RiRangeResult {
                request_id: 1,
                n_low: Some(1.63),
                n_high: None,
                threshold_version: THRESHOLD_VERSION,
            })
        }
    };
    let clock = ScriptedClock::new();

    let (counts, _) = scripted_batch(&ctx, entry_id, &fetch, &clock);

    assert_eq!(counts, (1, 0));
    assert_eq!(calls.load(Ordering::Relaxed), 2);
    assert_eq!(clock.waits(), [Duration::from_secs(15)]);
    let stored = stored_range(&db, entry_id).expect("a row is stored");
    assert_eq!(stored.n_low, Some(1.63));
}

#[test]
fn an_attempt_of_the_ri_batch_leaves_nothing_on_the_remote() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = sapphire_design(&db);
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let panics = |_: &ResolvedDesign, _: &AtomicBool| -> RemoteReply { panic!("boom") };

    let (counts, progress) = scripted_batch(&ctx, entry_id, &panics, &ScriptedClock::new());

    assert_eq!(counts, (0, 1));
    assert_eq!(progress.remote.in_flight(), 0);
}

/// A lost request is sent once by one attempt; the peer closes without an answer.
#[test]
fn a_remote_batch_sends_one_request_for_a_design() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = sapphire_design(&db);
    let peer = TlsPeer::start(true);
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let worker: &WorkerSettings = peer.worker();
    let fetch = |design: &ResolvedDesign, cancel: &AtomicBool| {
        fetch_range_remote(worker, design, cancel)
    };

    let step = process_remote_entry(&ctx, &fetch, entry_id, &AtomicBool::new(false), |_| {});

    assert!(
        matches!(
            &step,
            RemoteStep::Short { short: Shortfall::Lost(_), title } if title == "Stored Design"
        ),
        "{step:?}"
    );
    assert!(preview_material(&db, entry_id).is_some());
    assert!(stored_range(&db, entry_id).is_none());
    assert_eq!(peer.received(), vec!["ri range"], "one request in all");
}

#[test]
fn an_unreadable_record_is_named_and_a_deleted_design_is_no_failure() {
    let library = FileLibrary::new();
    library.alter("PRAGMA foreign_keys = OFF; DROP TABLE diagram_details;");
    let ctx = library.ctx();
    let cancel = AtomicBool::new(false);

    assert_eq!(
        process_entry(&ctx, library.entry_id, &cancel),
        Outcome::Failed
    );
    let step = process_remote_entry(&ctx, &unasked, library.entry_id, &cancel, |_| {});
    assert_eq!(step, RemoteStep::Unsent(Outcome::Failed));
    let summary = ctx.failures.summary();
    assert!(
        summary.starts_with(" Failed: 2 could not be read (first: "),
        "{summary}"
    );
}

#[test]
fn every_failure_of_a_design_has_its_kind() {
    let cancel = AtomicBool::new(false);

    let library = FileLibrary::new();
    library.alter(
        "CREATE TRIGGER no_ranges BEFORE INSERT ON ri_ranges \
         BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
    );
    let ctx = library.ctx();
    let stamp = stamp_of(&library.db, library.entry_id);
    let saved = store_range(&ctx, library.entry_id, "Oval 7", 77, N0_E4, stamp, bounds());
    assert_eq!(saved, Outcome::Failed);
    let summary = ctx.failures.summary();
    assert!(
        summary.starts_with(" Failed: 1 could not be saved (first: \"Oval 7\": "),
        "{summary}"
    );
    // The reason is the whole error chain: the trigger's message and SQLite's code.
    assert!(
        summary.ends_with("disk full: Error code 1811: constraint failed)."),
        "{summary}"
    );

    let library = FileLibrary::new();
    library.alter("DROP TABLE diagram_previews;");
    let ctx = library.ctx();
    assert_eq!(
        process_entry(&ctx, library.entry_id, &cancel),
        Outcome::Failed
    );
    let summary = ctx.failures.summary();
    assert!(
        summary.contains("1 got no material (first: \"Oval 7\": "),
        "{summary}"
    );

    let library = FileLibrary::new();
    let ctx = library.ctx();
    let refuses = |_: &ResolvedDesign, _: &AtomicBool| {
        RemoteReply::Short(Shortfall::Refused("too thin".into()))
    };
    let (counts, _) = scripted_batch(&ctx, library.entry_id, &refuses, &ScriptedClock::new());
    assert_eq!(counts, (0, 1));
    assert_eq!(
        ctx.failures.summary(),
        " Failed: 1 failed on the remote coordinator (first: \"Oval 7\": too thin)."
    );

    let internal = " Failed: 1 stopped by an internal error (first: boom).";
    let library = FileLibrary::new();
    let ctx = library.ctx();
    let panics = |_: &ResolvedDesign, _: &AtomicBool| -> RemoteReply { panic!("boom") };
    let (counts, _) = scripted_batch(&ctx, library.entry_id, &panics, &ScriptedClock::new());
    assert_eq!(counts, (0, 1));
    assert_eq!(ctx.failures.summary(), internal);

    let ctx = library.ctx();
    let dead = settle_local(&ctx, library.entry_id, || panic!("boom"));
    assert_eq!(dead, Outcome::Failed);
    assert_eq!(ctx.failures.summary(), internal);
    let alive = settle_local(&ctx, library.entry_id, || Outcome::Computed);
    assert_eq!(alive, Outcome::Computed);
}

#[test]
fn a_stored_range_that_cannot_be_read_does_not_stop_the_design() {
    let library = FileLibrary::new();
    library.alter("DROP TABLE ri_ranges; CREATE TABLE ri_ranges (entry_id INTEGER);");
    let ctx = library.ctx();
    let resolved = resolve_entry(&ctx, library.entry_id, &AtomicBool::new(false));
    assert!(matches!(resolved, Resolve::Ready(_)));
    assert_eq!(ctx.failures.summary(), "");

    let library = FileLibrary::new();
    let ctx = library.ctx();
    assert_eq!(
        process_entry(&ctx, library.entry_id, &AtomicBool::new(true)),
        Outcome::Cancelled
    );
    assert_eq!(ctx.failures.summary(), "");
}
