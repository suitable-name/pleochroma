//! What a mirror sync leaves alone: designs that exist only locally, and designs the user has
//! deleted.

use crate::{
    options::{MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record, design_summary, temp_db},
};
use pleochroma_vault::model::{
    detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[test]
fn a_local_only_design_survives_a_mirror_sync() {
    let (db, path) = temp_db();
    // A design that exists only locally (a user's `.asc` import), under a `local://` URL.
    let local_entry_id = {
        let guard = db.lock().unwrap();
        guard
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "My Own Trichecker".to_string(),
                    url: "local://my_trichecker.asc".to_string(),
                    design_id: String::new(),
                },
                pleochroma_vault::local::LOCAL_SOURCE_ID,
            )
            .unwrap()
    };
    {
        let guard = db.lock().unwrap();
        guard
            .save_diagram_detail(
                &FacetingDiagramDetail {
                    shape: Some("Trichecker".to_string()),
                    attached_files: vec![AttachedFile {
                        name: "my_trichecker.asc".to_string(),
                        url: String::new(),
                        content: b"a real user file".to_vec(),
                    }],
                    ..FacetingDiagramDetail::default()
                },
                local_entry_id,
            )
            .unwrap();
    }

    let remote_summary = design_summary(1, "Round Brilliant", "https://example.test/1", "v1");
    let remote_design = design_record(1, "Round Brilliant", "https://example.test/1", "v1");
    let transport = FakeTransport::new(vec![remote_summary], vec![remote_design]);

    let outcome = run_mirror_sync(
        &db,
        &transport,
        "remote-library:example.test:9443",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(outcome, MirrorOutcome::Completed(c) if c.new_count == 1));

    // The local-only design is completely untouched: still there, same title, same
    // attachment content -- sync never deleted or altered it.
    let guard = db.lock().unwrap();
    let local_full = guard.get_diagram_full(local_entry_id).unwrap().unwrap();
    assert_eq!(local_full.title, "My Own Trichecker");
    assert_eq!(local_full.url, "local://my_trichecker.asc");
    assert_eq!(local_full.attached_files.len(), 1);
    assert_eq!(local_full.attached_files[0].content, b"a real user file");
    // And the remote design was actually added alongside it -- total count is both.
    assert_eq!(guard.get_total_count().unwrap(), 2);
    drop(guard);

    std::fs::remove_file(&path).ok();
}

/// Like [`a_local_only_design_survives_a_mirror_sync`], but the remote design's `url` equals an
/// existing local row's url, as a worker serving its own `local://` imports can produce. The
/// local row must survive untouched, and the attempt is counted as `local_conflicts_skipped`,
/// never as `new_count`, `updated_count` or `failed`.
#[test]
fn a_remote_design_colliding_with_an_unmirrored_local_urls_identity_is_left_untouched() {
    let (db, path) = temp_db();
    let collision_url = "local://collide.asc";
    let local_entry_id = {
        let guard = db.lock().unwrap();
        guard
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Local Original".to_string(),
                    url: collision_url.to_string(),
                    design_id: String::new(),
                },
                pleochroma_vault::local::LOCAL_SOURCE_ID,
            )
            .unwrap()
    };
    {
        let guard = db.lock().unwrap();
        guard
            .save_diagram_detail(
                &FacetingDiagramDetail {
                    attached_files: vec![AttachedFile {
                        name: "collide.asc".to_string(),
                        url: String::new(),
                        content: b"original local bytes".to_vec(),
                    }],
                    ..FacetingDiagramDetail::default()
                },
                local_entry_id,
            )
            .unwrap();
    }

    let remote_summary = design_summary(1, "Remote Version", collision_url, "v1");
    let remote_design = design_record(1, "Remote Version", collision_url, "v1");
    let transport = FakeTransport::new(vec![remote_summary], vec![remote_design]);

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
    assert_eq!(counts.local_conflicts_skipped, 1);
    assert_eq!(counts.new_count, 0);
    assert_eq!(counts.updated_count, 0);
    assert_eq!(counts.failed, 0);

    let guard = db.lock().unwrap();
    assert_eq!(
        guard.get_total_count().unwrap(),
        1,
        "the collision must never be inserted as a second row"
    );
    let local_full = guard.get_diagram_full(local_entry_id).unwrap().unwrap();
    assert_eq!(local_full.title, "Local Original");
    assert_eq!(local_full.attached_files.len(), 1);
    assert_eq!(
        local_full.attached_files[0].content,
        b"original local bytes"
    );
    assert_eq!(
        guard.get_mirror_state(collision_url).unwrap(),
        None,
        "a skipped conflict must never be marked as synced"
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// Local delete wins after the remote design changes too: a tombstoned url is skipped before any
/// fetch, even when its versions have moved.
#[test]
fn a_locally_deleted_design_is_not_resurrected_when_the_remote_changes() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let first = run_mirror_sync(
        &db,
        &FakeTransport::new(
            vec![design_summary(1, "Round Brilliant", url, "v1")],
            vec![design_record(1, "Round Brilliant", url, "v1")],
        ),
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(first, MirrorOutcome::Completed(c) if c.new_count == 1));

    {
        let guard = db.lock().unwrap();
        let id = guard.diagram_entry_id_for_url(url).unwrap().unwrap();
        guard.delete_diagram_entry(id).unwrap();
    }

    // The remote design changed: its summary hash no longer matches the stored one.
    let transport = FakeTransport::new(
        vec![design_summary(1, "Round Brilliant", url, "v2-updated")],
        vec![design_record(1, "Round Brilliant", url, "v2-updated")],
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
    assert_eq!(counts.new_count, 0);
    assert_eq!(counts.updated_count, 0);
    assert_eq!(counts.failed, 0);
    assert_eq!(counts.orphaned_mirror_states, 1);
    assert_eq!(counts.skipped_deleted, 1);
    assert_eq!(
        transport.fetch_design_calls.load(Ordering::Relaxed),
        0,
        "a tombstoned design must not even be fetched"
    );

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_total_count().unwrap(), 0);
    assert_eq!(guard.diagram_entry_id_for_url(url).unwrap(), None);
    let state = guard.get_mirror_state(url).unwrap().unwrap();
    assert!(state.deleted_locally, "the tombstone must survive the pass");
    drop(guard);
    std::fs::remove_file(&path).ok();
}

/// The tombstone is checked again under the write lock: a design the user deletes while its
/// files are being fetched is not re-created, and its tombstone stays.
#[test]
fn a_design_deleted_while_it_is_fetched_is_not_recreated() {
    let (db, path) = temp_db();
    let url = "https://example.test/1";
    let first = run_mirror_sync(
        &db,
        &FakeTransport::new(
            vec![design_summary(1, "Round Brilliant", url, "v1")],
            vec![design_record(1, "Round Brilliant", url, "v1")],
        ),
        "remote-library:w",
        MirrorOptions::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(first, MirrorOutcome::Completed(c) if c.new_count == 1));

    // The remote design changed, so the second pass fetches it. The user deletes it from the
    // library at the moment the design is fetched, after the pass has decided to update it.
    let deleter: Arc<Mutex<_>> = Arc::clone(&db);
    let transport = FakeTransport::new(
        vec![design_summary(1, "Round Brilliant", url, "v2-updated")],
        vec![design_record(1, "Round Brilliant", url, "v2-updated")],
    )
    .with_on_fetch_design(Box::new(move |_| {
        let guard = deleter.lock().unwrap();
        let id = guard.diagram_entry_id_for_url(url).unwrap().unwrap();
        guard.delete_diagram_entry(id).unwrap();
    }));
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
    assert_eq!(transport.fetch_design_calls.load(Ordering::Relaxed), 1);
    assert_eq!(counts.skipped_deleted, 1);
    assert_eq!(counts.updated_count, 0);
    assert_eq!(counts.new_count, 0);
    assert_eq!(counts.failed, 0);

    let guard = db.lock().unwrap();
    assert_eq!(guard.get_total_count().unwrap(), 0);
    assert_eq!(
        guard.diagram_entry_id_for_url(url).unwrap(),
        None,
        "the deleted design must not come back"
    );
    let state = guard.get_mirror_state(url).unwrap().unwrap();
    assert!(
        state.deleted_locally,
        "the tombstone must not be reset by the sync"
    );
    drop(guard);
    std::fs::remove_file(&path).ok();
}
