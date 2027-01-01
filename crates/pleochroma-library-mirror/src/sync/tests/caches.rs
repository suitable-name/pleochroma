//! What a sync does with the cached pictures of a design it updates.

use crate::{
    options::{MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::{DesignRecord, DesignSummary};
use std::sync::atomic::AtomicBool;

/// The pictures of the old geometry are gone after the design is updated.
#[test]
fn an_updated_design_loses_the_pictures_of_its_old_geometry() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let sync = |summary: DesignSummary, record: DesignRecord| {
        let transport = FakeTransport::new(vec![summary], vec![record]);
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
        counts
    };
    sync(
        design_summary(1, "Round Brilliant", url, "v1"),
        design_record(1, "Round Brilliant", url, "v1"),
    );
    let id = {
        let guard = db.lock().unwrap();
        let id = guard.diagram_entry_id_for_url(url).unwrap().unwrap();
        let revision = guard.entry_updated_at(id).unwrap();
        assert!(
            guard
                .save_preview_images(id, Some(&[1]), None, 5, "fp", revision)
                .unwrap()
        );
        drop(guard);
        id
    };

    // The remote design's L/W ratio changed, so the summary hash moves.
    let counts = sync(
        design_summary(1, "Round Brilliant", url, "1.35"),
        design_record(1, "Round Brilliant", url, "1.35"),
    );
    assert_eq!(counts.updated_count, 1);

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_preview_images(id).unwrap().generated_at, None);
    drop(guard);
    std::fs::remove_file(&path).ok();
}
