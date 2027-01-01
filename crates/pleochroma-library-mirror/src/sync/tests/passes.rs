//! Whole passes over a catalogue: a repeated or changed one, a cancel, failed fetches and
//! several pages.

use crate::{
    options::{MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{DesignRecord, DesignSummary};
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn a_second_sync_of_an_unchanged_catalogue_skips_every_design_and_makes_no_fetch_design_calls() {
    let (db, path) = temp_db();
    let summary = design_summary(1, "Round Brilliant", "https://example.test/1", "v1");
    let record = design_record(1, "Round Brilliant", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], vec![record]);

    let first = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(first, MirrorOutcome::Completed(c) if c.new_count == 1));
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 1);

    let second = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = second else {
        panic!("expected Completed, got {second:?}");
    };
    assert_eq!(counts.skipped_unchanged, 1);
    assert_eq!(counts.new_count, 0);
    assert_eq!(counts.updated_count, 0);
    // The whole point: a no-op resync makes exactly one more Search and ZERO
    // FetchDesign/FetchAttachment calls beyond the first sync's.
    assert_eq!(transport.search_calls.load(Ordering::Relaxed), 2);
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 1);
    assert_eq!(transport.fetch_attachment_calls.load(Ordering::Relaxed), 0);

    std::fs::remove_file(&path).ok();
}

#[test]
fn a_changed_design_is_refetched_and_updated_in_place() {
    let (db, path) = temp_db();
    let summary_v1 = design_summary(1, "Round Brilliant", "https://example.test/1", "v1");
    let record_v1 = design_record(1, "Round Brilliant", "https://example.test/1", "v1");
    let transport_v1 = FakeTransport::new(vec![summary_v1], vec![record_v1]);
    let _ = run_mirror_sync(
        &db,
        &transport_v1,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );

    // The remote design's L/W ratio changed, so the summary hash moves (see `design_summary`).
    // The ratio is a number: the catalogue's REAL column stores text that is not one as NULL.
    let summary_v2 = design_summary(1, "Round Brilliant", "https://example.test/1", "1.35");
    let record_v2 = design_record(1, "Round Brilliant", "https://example.test/1", "1.35");
    let transport_v2 = FakeTransport::new(vec![summary_v2], vec![record_v2]);

    let outcome = run_mirror_sync(
        &db,
        &transport_v2,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.updated_count, 1);
    assert_eq!(counts.new_count, 0);

    let guard = db.lock().unwrap();
    let items = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter::default(),
        )
        .unwrap();
    assert_eq!(
        items.len(),
        1,
        "must update the existing row, not add a second one"
    );
    assert_eq!(items[0].lw_ratio.as_deref(), Some("1.35"));
    drop(guard);
    std::fs::remove_file(&path).ok();
}

#[test]
fn cancelling_mid_sync_leaves_earlier_designs_committed_and_the_rest_untouched() {
    let (db, path) = temp_db();
    let summaries = vec![
        design_summary(1, "First", "https://example.test/1", "v1"),
        design_summary(2, "Second", "https://example.test/2", "v1"),
        design_summary(3, "Third", "https://example.test/3", "v1"),
    ];
    let designs = vec![
        design_record(1, "First", "https://example.test/1", "v1"),
        design_record(2, "Second", "https://example.test/2", "v1"),
        design_record(3, "Third", "https://example.test/3", "v1"),
    ];
    let transport = FakeTransport::new(summaries, designs);
    let cancel = AtomicBool::new(false);

    let mut processed_count = 0;
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &cancel,
        |progress| {
            processed_count = progress.processed;
            // Cancel right after the first design commits, before the second is
            // ever looked at.
            if progress.processed == 1 {
                cancel.store(true, Ordering::Relaxed);
            }
        },
    );
    assert_eq!(processed_count, 1);
    let MirrorOutcome::Cancelled(counts) = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    assert_eq!(counts.new_count, 1);

    let guard = db.lock().unwrap();
    // Exactly one design landed -- the second and third were never even fetched
    // (FetchDesign was called exactly once), so nothing about them exists locally,
    // not even a half-written row.
    assert_eq!(guard.get_total_count().unwrap(), 1);
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 1);
    assert_eq!(*transport.fetched_entry_ids.borrow(), vec![1]);
    drop(guard);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_failed_fetch_is_counted_and_never_marked_synced() {
    let (db, path) = temp_db();
    // The summary claims entry_id 1, but the transport's `designs` map has nothing
    // for it -- simulating a design that vanished between Search and FetchDesign.
    let summary = design_summary(1, "Ghost", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], Vec::new());

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.failed, 1);
    assert_eq!(counts.new_count, 0);

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_total_count().unwrap(), 0);
    assert_eq!(
        guard.get_mirror_state("https://example.test/1").unwrap(),
        None
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// A mid-sync connection drop that could not be recovered: the reconnect attempt also failed,
/// which `FakeTransport::with_fetch_design_failure` scripts as a transport error. The sync must
/// not abort. It counts that design as failed, leaves it as it was locally (so the next sync
/// retries it), and still fetches and saves every other design. A recoverable drop never
/// reaches this function: the caller's held session reconnects and retries first.
#[test]
fn a_design_whose_connection_could_not_be_recovered_is_skipped_but_the_rest_of_the_sync_completes()
{
    let (db, path) = temp_db();
    let summaries = vec![
        design_summary(1, "First", "https://example.test/1", "v1"),
        design_summary(2, "Second", "https://example.test/2", "v1"),
        design_summary(3, "Third", "https://example.test/3", "v1"),
    ];
    let designs = vec![
        design_record(1, "First", "https://example.test/1", "v1"),
        design_record(2, "Second", "https://example.test/2", "v1"),
        design_record(3, "Third", "https://example.test/3", "v1"),
    ];
    let transport = FakeTransport::new(summaries, designs).with_fetch_design_failure(2);

    let mut processed_count = 0;
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |progress| processed_count = progress.processed,
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!(
            "an unrecoverable connection drop for ONE design must not abort the whole \
             sync, got {outcome:?}"
        );
    };
    assert_eq!(
        processed_count, 3,
        "every design was still examined, including after the drop"
    );
    assert_eq!(counts.total_found, 3);
    assert_eq!(
        counts.new_count, 2,
        "designs 1 and 3 still land despite design 2's failure"
    );
    assert_eq!(counts.failed, 1);

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_total_count().unwrap(), 2);
    let items = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter::default(),
        )
        .unwrap();
    let titles: std::collections::HashSet<&str> = items.iter().map(|i| i.title.as_str()).collect();
    assert!(titles.contains("First"));
    assert!(titles.contains("Third"));
    assert!(
        !titles.contains("Second"),
        "the design whose connection could not be recovered must never be half-saved, \
         titles were: {titles:?}"
    );
    assert_eq!(
        guard.get_mirror_state("https://example.test/2").unwrap(),
        None,
        "never marked synced, so the next sync retries it -- same as any other failed fetch"
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_multi_page_mirror_reaches_designs_beyond_the_first_page() {
    let (db, path) = temp_db();
    let entries: Vec<(i64, &str)> = vec![
        (1, "First"),
        (2, "Second"),
        (3, "Third"),
        (4, "Fourth"),
        (5, "Fifth"),
    ];
    let summaries: Vec<DesignSummary> = entries
        .iter()
        .map(|(id, title)| design_summary(*id, title, &format!("https://example.test/{id}"), "v1"))
        .collect();
    let designs: Vec<DesignRecord> = entries
        .iter()
        .map(|(id, title)| design_record(*id, title, &format!("https://example.test/{id}"), "v1"))
        .collect();
    // 5 designs at 2 rows per SearchPage reply: pages of [1,2], [3,4], [5] -- the
    // last page is short, so exactly 3 round trips, not 5 and not 1.
    let transport = FakeTransport::new(summaries, designs).with_page_size(2);

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(
        counts.total_found, 5,
        "every design across every page must be counted, not just the first page's"
    );
    assert_eq!(counts.new_count, 5);
    assert_eq!(transport.search_calls.load(Ordering::Relaxed), 3);
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 5);

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_total_count().unwrap(), 5);
    let items = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter::default(),
        )
        .unwrap();
    let titles: std::collections::HashSet<&str> = items.iter().map(|i| i.title.as_str()).collect();
    // The whole point: "Fourth" and "Fifth" sat past the first page and must have
    // actually landed locally, not just been counted.
    assert!(titles.contains("Fourth"), "titles were: {titles:?}");
    assert!(titles.contains("Fifth"), "titles were: {titles:?}");
    drop(guard);
    std::fs::remove_file(&path).ok();
}
