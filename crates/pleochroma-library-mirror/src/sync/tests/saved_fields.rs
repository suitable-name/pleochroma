//! What a mirror sync stores for a new design.

use crate::{
    options::{MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::AttachedFileMeta;
use std::sync::atomic::AtomicBool;

#[test]
fn a_new_design_is_saved_with_its_attachment() {
    let (db, path) = temp_db();
    let mut record = design_record(1, "Round Brilliant", "https://example.test/1", "v1");
    record.attachments = vec![AttachedFileMeta {
        id: 100,
        name: "schedule.pdf".to_string(),
        url: "https://example.test/schedule.pdf".to_string(),
        size: 5,
    }];
    let summary = design_summary(1, "Round Brilliant", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], vec![record]).with_attachment(
        100,
        "schedule.pdf",
        vec![1, 2, 3, 4, 5],
    );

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
    assert_eq!(counts.new_count, 1);
    assert_eq!(counts.attachments_fetched, 1);
    assert_eq!(counts.attachment_bytes_fetched, 5);

    let guard = db.lock().unwrap();
    let full = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter::default(),
        )
        .unwrap();
    assert_eq!(full.len(), 1);
    let entry_id = full[0].id;
    let record = guard.get_diagram_full(entry_id).unwrap().unwrap();
    assert_eq!(record.attached_files.len(), 1);
    assert_eq!(record.attached_files[0].content, vec![1, 2, 3, 4, 5]);
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// `source_citation`, `pdf_file`, `gem_file` and `shape_category` must survive a mirror sync into
/// the local `diagram_details` row. `save_diagram_detail` replaces that row on every sync, so an
/// unmapped field in `sync::design::build_detail` would be blanked.
#[test]
fn a_synced_designs_citation_and_shape_category_fields_are_saved_locally() {
    let (db, path) = temp_db();
    let mut record = design_record(1, "Competition Entry", "https://example.test/1", "v1");
    record.source_citation = Some("Lapidary Journal, May 1994, p95".to_string());
    record.pdf_file = Some("2002SSCMasters.pdf".to_string());
    record.gem_file = Some("USFG-SSC-2020-Novice-1.gem".to_string());
    record.shape_category = Some("5".to_string());
    let summary = design_summary(1, "Competition Entry", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], vec![record]);

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(outcome, MirrorOutcome::Completed(c) if c.new_count == 1));

    let guard = db.lock().unwrap();
    let items = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter::default(),
        )
        .unwrap();
    let full = guard.get_diagram_full(items[0].id).unwrap().unwrap();
    assert_eq!(
        full.source_citation.as_deref(),
        Some("Lapidary Journal, May 1994, p95")
    );
    assert_eq!(full.pdf_file.as_deref(), Some("2002SSCMasters.pdf"));
    assert_eq!(full.gem_file.as_deref(), Some("USFG-SSC-2020-Novice-1.gem"));
    assert_eq!(full.shape_category.as_deref(), Some("5"));
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// The tool of a concave row and the concave counts come from the record, not from the summary,
/// the tool line or the row's index text.
#[test]
fn a_synced_concave_designs_tool_and_counts_are_read_from_the_record() {
    let (db, path) = temp_db();
    let mut record = design_record(1, "Dimpled Round", "https://example.test/1", "v1");
    record.angle_settings[0].tool = Some("Ball 6mm".to_string());
    record.angle_settings[0].tool_line = Some("Ball 6 mm, stroke 2 mm".to_string());
    record.concave_tiers = 1;
    record.concave_facets = 4;
    // The summary of a planar design (its count of concave tiers is 0): the sync must not use it.
    let summary = design_summary(1, "Dimpled Round", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], vec![record]);

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(outcome, MirrorOutcome::Completed(c) if c.new_count == 1));

    let guard = db.lock().unwrap();
    let concave = guard
        .search_diagrams(
            "",
            None,
            None,
            &pleochroma_vault::model::filter::RangeFilter {
                has_concave: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(concave.len(), 1, "the design is stored as a concave one");
    let full = guard.get_diagram_full(concave[0].id).unwrap().unwrap();
    assert_eq!(
        full.angle_settings[0].tool.as_deref(),
        Some("Ball 6mm"),
        "the whole tool name, not the first word of the tool line"
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}
