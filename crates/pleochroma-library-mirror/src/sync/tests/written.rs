//! Which local rows the progress of a sync names as written.

use crate::{
    options::{MirrorOptions, MirrorProgress},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{DesignRecord, DesignSummary};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

/// The summary and record of the design `id` with `extra` in its searchable fields.
fn design(id: i64, title: &str, extra: &str) -> (DesignSummary, DesignRecord) {
    let url = format!("https://example.test/{id}");
    (
        design_summary(id, title, &url, extra),
        design_record(id, title, &url, extra),
    )
}

/// The progress of one pass over `transport`.
fn pass(db: &Arc<Mutex<Database>>, transport: &FakeTransport) -> Vec<MirrorProgress> {
    let mut seen = Vec::new();
    let _ = run_mirror_sync(
        db,
        transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |progress| seen.push(progress),
    );
    seen
}

#[test]
fn a_sync_names_every_row_it_wrote() {
    let (db, path) = temp_db();
    let (summaries, records): (Vec<_>, Vec<_>) =
        [design(1, "First", "1.1"), design(2, "Second", "1.2")]
            .into_iter()
            .unzip();
    let first = pass(&db, &FakeTransport::new(summaries, records));
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|progress| progress.written.is_some()));

    let (summaries, records): (Vec<_>, Vec<_>) = [
        design(1, "First", "1.5"),
        design(2, "Second", "1.2"),
        design(3, "Third", "1.3"),
        design(4, "Fourth", "1.4"),
    ]
    .into_iter()
    .unzip();
    let transport = FakeTransport::new(summaries, records).with_fetch_design_failure(4);
    let second: Vec<(String, Option<i64>)> = pass(&db, &transport)
        .into_iter()
        .map(|progress| (progress.current_title, progress.written))
        .collect();

    let id_of = |n: i64| {
        let url = format!("https://example.test/{n}");
        let id = db.lock().unwrap().diagram_entry_id_for_url(&url).unwrap();
        assert!(id.is_some(), "design {n} is stored");
        id
    };
    assert_eq!(
        second,
        [
            ("First".to_string(), id_of(1)),
            ("Second".to_string(), None),
            ("Third".to_string(), id_of(3)),
            ("Fourth".to_string(), None),
        ]
    );
    std::fs::remove_file(&path).ok();
}
