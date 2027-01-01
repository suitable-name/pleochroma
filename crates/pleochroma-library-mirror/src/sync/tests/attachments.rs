//! Which attachments a mirror sync fetches: the size cap and the design-files-only content.

use crate::{
    options::{MirrorContent, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_net::library::AttachedFileMeta;
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn an_oversized_attachment_is_skipped_but_the_design_is_still_saved() {
    let (db, path) = temp_db();
    let mut record = design_record(1, "Round Brilliant", "https://example.test/1", "v1");
    record.attachments = vec![
        AttachedFileMeta {
            id: 100,
            name: "huge.pdf".to_string(),
            url: String::new(),
            size: 1000,
        },
        AttachedFileMeta {
            id: 101,
            name: "small.pdf".to_string(),
            url: String::new(),
            size: 5,
        },
    ];
    let summary = design_summary(1, "Round Brilliant", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![summary], vec![record])
        .with_attachment(100, "huge.pdf", vec![0u8; 1000])
        .with_attachment(101, "small.pdf", vec![9, 9, 9, 9, 9]);

    let options = MirrorOptions {
        max_attachment_bytes: 500,
        ..MirrorOptions::default()
    };
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        options,
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.new_count, 1, "the design itself must still be saved");
    assert_eq!(counts.attachments_fetched, 1);
    assert_eq!(counts.attachments_skipped_too_large, 1);
    assert_eq!(
        transport.fetch_attachment_calls.load(Ordering::Relaxed),
        1,
        "the oversized attachment's bytes must never even be requested"
    );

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
    assert_eq!(full.attached_files.len(), 1);
    assert_eq!(full.attached_files[0].name, "small.pdf");
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// The two design files a phone-style sync keeps are the native file and the `.asc`; the diagram
/// image and every other attachment stay on the remote and are counted.
#[test]
fn design_files_only_keeps_design_files_and_drops_the_image() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let mut record = design_record(1, "Round Brilliant", url, "v1");
    record.diagram_image_name = Some("diagram.png".to_string());
    record.diagram_image_data = Some(vec![7u8; 64]);
    record.attachments = vec![
        AttachedFileMeta {
            id: 100,
            name: "schedule.pdf".to_string(),
            url: String::new(),
            size: 5,
        },
        AttachedFileMeta {
            id: 101,
            name: "round.asc".to_string(),
            url: String::new(),
            size: 4,
        },
        AttachedFileMeta {
            id: 102,
            name: "round.PSDD".to_string(),
            url: String::new(),
            size: 3,
        },
    ];
    let summary = design_summary(1, "Round Brilliant", url, "v1");
    let transport = FakeTransport::new(vec![summary], vec![record])
        .with_attachment(100, "schedule.pdf", vec![1; 5])
        .with_attachment(101, "round.asc", b"asc!".to_vec())
        .with_attachment(102, "round.PSDD", vec![2; 3]);

    let options = MirrorOptions {
        content: MirrorContent::DesignFilesOnly,
        ..MirrorOptions::default()
    };
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        options,
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.new_count, 1);
    assert_eq!(counts.attachments_fetched, 2);
    assert_eq!(counts.attachments_skipped_by_content, 1);
    assert_eq!(counts.attachments_skipped_too_large, 0);
    assert_eq!(
        transport.fetch_attachment_calls.load(Ordering::Relaxed),
        2,
        "the PDF must never even be requested"
    );

    let guard = db.lock().unwrap();
    let id = guard.diagram_entry_id_for_url(url).unwrap().unwrap();
    let full = guard.get_diagram_full(id).unwrap().unwrap();
    let mut names: Vec<&str> = full
        .attached_files
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, vec!["round.PSDD", "round.asc"]);
    assert_eq!(full.diagram_image_name, None);
    assert_eq!(full.diagram_image_data, None);
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// With `skip_designs_over_cap`, a design whose design file is over the cap is not written and
/// has no mirror state, so a later sync (with the file now small enough) takes it. Without the
/// flag the design is saved without its file.
#[test]
fn a_design_with_an_oversized_design_file_is_skipped_and_counted_when_asked() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let mut record = design_record(1, "Round Brilliant", url, "v1");
    record.attachments = vec![AttachedFileMeta {
        id: 100,
        name: "round.psdd".to_string(),
        url: String::new(),
        size: 1000,
    }];
    let summary = design_summary(1, "Round Brilliant", url, "v1");
    let transport = FakeTransport::new(vec![summary], vec![record]).with_attachment(
        100,
        "round.psdd",
        vec![0u8; 1000],
    );

    let options = MirrorOptions {
        max_attachment_bytes: 500,
        content: MirrorContent::DesignFilesOnly,
        skip_designs_over_cap: true,
    };
    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        options,
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = outcome else {
        panic!("expected Completed, got {outcome:?}");
    };
    assert_eq!(counts.designs_skipped_too_large, 1);
    assert_eq!(counts.new_count, 0);
    assert_eq!(counts.failed, 0);
    assert_eq!(counts.attachments_skipped_too_large, 0);
    assert_eq!(
        transport.fetch_attachment_calls.load(Ordering::Relaxed),
        0,
        "the oversized file must never be requested"
    );
    {
        let guard = db.lock().unwrap();
        assert_eq!(guard.get_total_count().unwrap(), 0);
        assert_eq!(
            guard.get_mirror_state(url).unwrap(),
            None,
            "no mirror state, so the next sync looks at it again"
        );
    }

    // The next sync looks at it again (one more FetchDesign) and skips it again.
    let again = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        options,
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(again, MirrorOutcome::Completed(c) if c.designs_skipped_too_large == 1));
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 2);

    // Without the flag the design is saved, just without its file.
    let lenient = MirrorOptions {
        skip_designs_over_cap: false,
        ..options
    };
    let saved = run_mirror_sync(
        &db,
        &transport,
        "remote-library:w",
        lenient,
        &AtomicBool::new(false),
        |_| {},
    );
    let MirrorOutcome::Completed(counts) = saved else {
        panic!("expected Completed, got {saved:?}");
    };
    assert_eq!(counts.new_count, 1);
    assert_eq!(counts.designs_skipped_too_large, 0);
    assert_eq!(counts.attachments_skipped_too_large, 1);

    std::fs::remove_file(&path).ok();
}
