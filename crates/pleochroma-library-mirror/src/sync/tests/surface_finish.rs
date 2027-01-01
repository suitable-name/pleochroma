//! Tests of the surface finish of a remote design in a mirror sync.
//!
//! A mirror sync reads the finish from the design file among the design's attachments, a later
//! revision replaces it, and a design whose file states none (or that has no design file) is
//! mirrored with no surface finish stored.

use super::record::{allow_inserts, refuse_inserts};
use crate::{
    options::{MirrorCounts, MirrorOptions, MirrorOutcome},
    sync::run_mirror_sync,
    testing::{FakeTransport, design_record_at, design_summary_at, temp_db},
};
use pleochroma_formats::native::{
    MaterialTable, NativeMeetConstraint, NativePreformShape, PreformTable, SurfaceColumns,
    TierTable,
    design::{self, DesignFile, ScheduleTable},
};
use pleochroma_net::library::AttachedFileMeta;
use pleochroma_vault::{db::sqlite::Database, model::surface_finish::StoredSurfaceFinish};
use std::sync::{Arc, Mutex, atomic::AtomicBool};

const URL: &str = "https://example.test/finished";

/// The text of a one-tier design file; the tier has a Commercial finish when `finished`.
fn design_text(finished: bool) -> Vec<u8> {
    let mut tier = TierTable::new(
        "C1",
        NativeMeetConstraint::ScaleReference { mast: 0.5 },
        Vec::new(),
    );
    tier.angle_deg = Some(41.0);
    tier.indices = Some(vec![0.0, 24.0, 48.0, 72.0]);
    if finished {
        tier = tier.with_surface(SurfaceColumns {
            surface: Some("Commercial".to_string()),
            ..SurfaceColumns::default()
        });
    }
    let schedule = ScheduleTable {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 4,
        mirror: true,
        refractive_index: 1.54,
        headers: Vec::new(),
        footnotes: Vec::new(),
        unknown: std::iter::empty().collect(),
    };
    let file = DesignFile::new(
        PreformTable::new(NativePreformShape::Block, 1.0, 1.0, 2.0),
        MaterialTable::new(None, None, None),
        schedule,
        None,
        vec![tier],
    );
    design::to_string(&file).expect("serializes").into_bytes()
}

/// Mirrors the design at `revision`; `file` is the design file attached to it, if any. No
/// design may fail.
fn sync(db: &Arc<Mutex<Database>>, revision: u32, file: Option<Vec<u8>>) {
    let counts = run(db, revision, file);
    assert_eq!(counts.failed, 0, "{counts:?}");
}

/// [`sync`] that returns what the pass counted.
fn run(db: &Arc<Mutex<Database>>, revision: u32, file: Option<Vec<u8>>) -> MirrorCounts {
    let mut record = design_record_at(1, "Finished Brilliant", URL, "v1", revision);
    let mut transport_files = Vec::new();
    if let Some(bytes) = file {
        record.attachments = vec![AttachedFileMeta {
            id: 100,
            name: "finished.psdd".to_string(),
            url: String::new(),
            size: bytes.len() as u64,
        }];
        transport_files.push(bytes);
    }
    let mut transport = FakeTransport::new(
        vec![design_summary_at(
            1,
            "Finished Brilliant",
            URL,
            "v1",
            revision,
        )],
        vec![record],
    );
    for bytes in transport_files {
        transport = transport.with_attachment(100, "finished.psdd", bytes);
    }
    let outcome = run_mirror_sync(
        db,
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
}

fn stored(db: &Arc<Mutex<Database>>) -> StoredSurfaceFinish {
    let guard = db.lock().unwrap();
    let id = guard
        .diagram_entry_id_for_url(URL)
        .unwrap()
        .expect("the design was mirrored");
    guard.diagram_surface_finish(id).unwrap()
}

#[test]
fn a_design_whose_finish_failed_is_retried_by_the_next_sync() {
    let (db, path) = temp_db();
    refuse_inserts(&path, "diagram_surface_finish");
    let counts = run(&db, 0, Some(design_text(true)));
    assert_eq!(counts.failed, 1);
    assert_eq!(
        db.lock().unwrap().diagram_entry_id_for_url(URL).unwrap(),
        None
    );

    allow_inserts(&path, "diagram_surface_finish");
    let counts = run(&db, 0, Some(design_text(true)));
    assert_eq!(counts.new_count, 1);
    assert_eq!(
        stored(&db).tiers[0].grade.surface.as_deref(),
        Some("Commercial")
    );
    drop(db);
    std::fs::remove_file(&path).ok();
}

#[test]
fn a_mirror_sync_reads_the_finish_from_the_attached_design_file_and_a_later_revision_replaces_it() {
    let (db, path) = temp_db();
    sync(&db, 0, Some(design_text(true)));
    let finish = stored(&db);
    assert_eq!(finish.tiers.len(), 1);
    assert_eq!(finish.tiers[0].grade.surface.as_deref(), Some("Commercial"));

    // The remote design was re-cut and its file now states no finish: replaced, not kept.
    sync(&db, 1, Some(design_text(false)));
    assert!(stored(&db).is_empty());

    // A design with no design file at all stores no finish.
    sync(&db, 2, Some(design_text(true)));
    assert!(!stored(&db).is_empty());
    sync(&db, 3, None);
    assert!(stored(&db).is_empty());

    std::fs::remove_file(&path).ok();
}
