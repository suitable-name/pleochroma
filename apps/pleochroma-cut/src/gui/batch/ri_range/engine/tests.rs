use super::*;

mod outcomes;

use crate::{
    bridge::preview_render::ri_candidates,
    gui::{
        batch::{
            remote_phases::tls_peer::TlsPeer,
            test_records::{design_file_text, store_design_file, store_titled_design_file},
        },
        editor::{GeometryFidelity, resolve_catalogue_planes},
    },
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_editor::ri_range::test_ranges;
use pleochroma_vault::model::{
    detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, file::AttachedFile,
};

/// The index of a quartz-like stone, as stored.
const N0_E4: i64 = 15_446;

fn row(version: i64, hash: i64) -> StoredRiRange {
    StoredRiRange {
        entry_id: 1,
        planes_hash: hash,
        threshold_version: version,
        n_low: Some(1.63),
        n_high: None,
        n0_e4: Some(N0_E4),
    }
}

/// A traced range with the given bounds and nothing else.
fn local_range(n_low: Option<f64>, n_high: Option<f64>) -> RiRange {
    test_ranges::range(1.77, n_low, n_high)
}

fn bounds() -> RangeBounds {
    RangeBounds {
        n_low: Some(1.63),
        n_high: None,
        threshold_version: THRESHOLD_VERSION,
    }
}

/// A stored Sapphire design, the file every resolve test reads.
fn sapphire_design(db: &Mutex<Database>) -> i64 {
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "sapphire.psdd",
        text.into_bytes(),
    )
}

fn preview_material(db: &Mutex<Database>, entry_id: i64) -> Option<String> {
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .get_preview_material(entry_id)
        .expect("the lookup runs")
}

/// A range from the previous threshold version is traced again even with the design's
/// own hash and index. The next pass reuses the result for the current version.
/// Fails on a skip rule that ignores the version.
#[test]
fn a_stored_range_of_an_older_version_is_recomputed() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = sapphire_design(&db);
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let Resolve::Ready(design) = resolve_entry(&ctx, entry_id, &AtomicBool::new(false)) else {
        panic!("the design resolves");
    };
    let previous_version = THRESHOLD_VERSION.checked_sub(1).expect("a previous threshold version");
    let old = StoredRiRange {
        entry_id,
        planes_hash: design.hash,
        threshold_version: i64::from(previous_version),
        n_low: Some(1.01),
        n_high: None,
        n0_e4: Some(design.n0_e4),
    };
    assert!(
        db.lock()
            .expect("the database lock is never poisoned in a test")
            .put_ri_range_at_stamp(&old, design.stamp)
            .expect("the old row is written")
    );
    let cancel = AtomicBool::new(false);
    assert_eq!(process_entry(&ctx, entry_id, &cancel), Outcome::Computed);
    let stored = stored_range(&db, entry_id).expect("a row is stored");
    assert_eq!(stored.threshold_version, i64::from(THRESHOLD_VERSION));
    assert_eq!(stored.planes_hash, design.hash);
    assert_eq!(stored.n0_e4, old.n0_e4);
    assert_ne!(stored.n_low.map(f64::to_bits), old.n_low.map(f64::to_bits));
    assert_eq!(process_entry(&ctx, entry_id, &cancel), Outcome::UpToDate);
    let reused = stored_range(&db, entry_id).expect("the current-version row is kept");
    assert_eq!(reused.threshold_version, i64::from(THRESHOLD_VERSION));
    assert_eq!(reused.planes_hash, stored.planes_hash);
    assert_eq!(reused.n0_e4, stored.n0_e4);
    assert_eq!(reused.n_low.map(f64::to_bits), stored.n_low.map(f64::to_bits));
    assert_eq!(
        reused.n_high.map(f64::to_bits),
        stored.n_high.map(f64::to_bits)
    );
}

/// An unreadable frosting fails the record, and the summary names the frosting in the words of
/// the preview and tilt batches.
#[test]
fn an_unreadable_frosting_is_named_as_the_reason() {
    use crate::gui::batch::frosting_scan::test_faults::{Library, SideInput};

    let library = Library::with_prior_results();
    library.make_unreadable(SideInput::Frosting);
    let (_, angle_table_entries) = empty_ctx_parts();
    let ctx = BatchContext::for_tests(&library.db, &angle_table_entries);
    assert!(matches!(
        resolve_entry(&ctx, library.entry_id, &AtomicBool::new(false)),
        Resolve::Failed
    ));
    let said = ctx.failures.summary();
    assert!(said.contains("the frosting could not be read"), "{said}");
}

/// A second range of a design replaces the stored one.
#[test]
fn a_second_range_replaces_the_stored_one() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = sapphire_design(&db);
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let stamp = stamp_of(&db, entry_id);
    assert_eq!(
        store_range(&ctx, entry_id, "Sapphire", 77, N0_E4, stamp, bounds()),
        Outcome::Computed
    );
    let other = RangeBounds {
        n_low: Some(1.2),
        n_high: Some(2.9),
        threshold_version: THRESHOLD_VERSION,
    };
    assert_eq!(
        store_range(&ctx, entry_id, "Sapphire", 78, N0_E4 + 1, stamp, other),
        Outcome::Computed
    );
    assert_eq!(
        stored_range(&db, entry_id),
        Some(stored_row(entry_id, 78, N0_E4 + 1, other))
    );
}

/// A fetch for a test that must not send anything.
fn unasked(_: &ResolvedDesign, _: &AtomicBool) -> RemoteReply {
    panic!("no request is sent")
}

/// Runs the remote dispatcher of a one-design batch over `fetch` and returns the computed and
/// failed counts and the progress it left.
fn run_remote_batch(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    fetch: &RangeFetch<'_>,
    clock: LaneClock<'_>,
) -> ((u32, u32), Progress) {
    let queue = WorkQueue::new([entry_id]);
    let tally = Tally::default();
    let progress = Mutex::new(Progress::default());
    let cancel = AtomicBool::new(false);
    let remote_peer = RemotePeer::new(false);
    let shared = LaneShared {
        ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel: &cancel,
        peer: &remote_peer,
        fetch: Some(fetch),
        clock,
        design_total: 1,
        local_lane_total: 0,
        remote_lane_total: 1,
    };
    let plan = LanePlan::for_target(crate::settings::LiveComputeTarget::RemoteOnly, true)
        .expect("the plan has a side");
    run_lanes(&shared, plan, &Weak::default());
    let counts = tally.counts();
    let progress = progress.into_inner().expect("no lane holds the progress");
    ((counts.computed, counts.failed), progress)
}

/// The batch thread works through the queue when its helpers are refused.
#[test]
fn refused_lanes_leave_no_design_of_an_ri_batch_unclaimed() {
    let fetch = |_: &ResolvedDesign, _: &AtomicBool| RemoteReply::Cancelled;
    for (name, plan, local, remote) in [
        (
            "ri-lane",
            LanePlan::for_target(crate::settings::LiveComputeTarget::LocalOnly, false)
                .expect("the plan has a side"),
            3,
            0,
        ),
        (
            "ri-dispatcher",
            LanePlan::for_target(crate::settings::LiveComputeTarget::RemoteOnly, true)
                .expect("the plan has a side"),
            0,
            2,
        ),
        (
            "ri-dispatcher",
            LanePlan::for_target(crate::settings::LiveComputeTarget::Both, true)
                .expect("the plan has a side"),
            1,
            1,
        ),
    ] {
        let (db, angle_table_entries) = empty_ctx_parts();
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);
        let queue = WorkQueue::new([101, 102, 103]);
        let tally = Tally::default();
        let progress = Mutex::new(Progress::default());
        let cancel = AtomicBool::new(false);
        let remote_peer = RemotePeer::new(plan.fallback_to_local);
        let shared = LaneShared {
            ctx: &ctx,
            queue: &queue,
            tally: &tally,
            progress: &progress,
            cancel: &cancel,
            peer: &remote_peer,
            fetch: Some(&fetch),
            clock: LaneClock::real(),
            design_total: 3,
            local_lane_total: local,
            remote_lane_total: remote,
        };
        let fault = crate::harness_support::refuse_next_thread(name);
        let lost = run_lanes(&shared, plan, &Weak::default());
        assert_eq!(lost, 0, "{name} {local} {remote}");
        assert_eq!(tally.counts().computed, 0);
        assert_eq!(tally.counts().gone, 3, "{name}");
        assert_eq!(tally.counts().failed, 0, "{name}");
        assert!(queue.claim_local().is_none(), "{name}");
        assert!(fault.reached(), "{name}");
    }
}

/// A row of the current version and hash is current; another version or hash is stale.
#[test]
fn a_row_is_current_only_for_its_version_geometry_and_index() {
    let version = i64::from(THRESHOLD_VERSION);
    assert!(is_current(&row(version, 7), 7, N0_E4));
    assert!(
        !is_current(&row(version, 7), 8, N0_E4),
        "the geometry changed"
    );
    assert!(
        !is_current(&row(version + 1, 7), 7, N0_E4),
        "the thresholds changed"
    );
    assert!(
        !is_current(&row(version - 1, 7), 7, N0_E4),
        "an older version"
    );
    assert!(
        !is_current(&row(version, 7), 7, n0_key(1.77)),
        "the design is shown in another material"
    );
    let old = StoredRiRange {
        n0_e4: None,
        ..row(version, 7)
    };
    assert!(!is_current(&old, 7, N0_E4), "a row stored without an index");
}

/// The stored hash keeps all 64 bits.
#[test]
fn the_stored_hash_keeps_every_bit() {
    assert_eq!(stored_hash(0), 0);
    assert_eq!(stored_hash(u64::MAX), -1);
    assert_eq!(stored_hash(1 << 63).cast_unsigned(), 1 << 63);
}

/// A range traced here and the same range answered by a worker make the same vault row.
#[test]
fn a_remote_range_is_stored_as_the_same_row_as_a_local_one() {
    for (n_low, n_high) in [(Some(1.63), Some(2.31)), (Some(1.63), None), (None, None)] {
        let local = RangeBounds::from(&local_range(n_low, n_high));
        let remote = RangeBounds::from(&RiRangeResult {
            request_id: 1,
            n_low,
            n_high,
            threshold_version: THRESHOLD_VERSION,
        });
        assert_eq!(local, remote);
        assert_eq!(
            stored_row(9, -5, N0_E4, local),
            stored_row(9, -5, N0_E4, remote)
        );
    }
    let row = stored_row(
        9,
        -5,
        N0_E4,
        RangeBounds::from(&local_range(Some(1.63), Some(2.31))),
    );
    assert_eq!(row.entry_id, 9);
    assert_eq!(row.planes_hash, -5);
    assert_eq!(row.threshold_version, i64::from(THRESHOLD_VERSION));
    assert_eq!((row.n_low, row.n_high), (Some(1.63), Some(2.31)));
    assert_eq!(row.n0_e4, Some(N0_E4));
    assert!(
        is_current(&row, -5, N0_E4),
        "the skip rule reads what was stored"
    );
    assert!(!is_current(&row, -6, N0_E4));
    assert!(!is_current(&row, -5, N0_E4 + 1));
}

fn empty_ctx_parts() -> (Mutex<Database>, Mutex<BTreeSet<i64>>) {
    (
        Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens")),
        Mutex::new(BTreeSet::new()),
    )
}

fn stamp_of(db: &Mutex<Database>, entry_id: i64) -> Option<i64> {
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .entry_updated_at(entry_id)
        .expect("the stamp reads")
}

fn stored_range(db: &Mutex<Database>, entry_id: i64) -> Option<StoredRiRange> {
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .ri_range(entry_id)
        .expect("the lookup runs")
}

/// `store_range` writes the row `stored_row` describes, with the geometry hash and the
/// threshold version, so the next run skips the design and an edit does not.
#[test]
fn store_range_writes_the_vault_row_for_the_hash_and_version() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = db
        .lock()
        .expect("the database lock is never poisoned in a test")
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Stored".to_string(),
                url: "local://stored.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let stamp = stamp_of(&db, entry_id);
    assert_eq!(
        store_range(&ctx, entry_id, "Stored", 77, N0_E4, stamp, bounds()),
        Outcome::Computed
    );
    let stored = stored_range(&db, entry_id).expect("a row was stored");
    assert_eq!(stored, stored_row(entry_id, 77, N0_E4, bounds()));
    assert!(is_current(&stored, 77, N0_E4));
    assert!(
        !is_current(&stored, 78, N0_E4),
        "an edited design is traced again"
    );
    assert!(
        !is_current(&stored, 77, N0_E4 + 100),
        "a design in another material is traced again"
    );
    // A design that is not in the vault cannot be stored and nothing is written.
    assert_ne!(
        store_range(&ctx, 999_999, "", 77, N0_E4, None, bounds()),
        Outcome::Computed
    );
    assert!(stored_range(&db, 999_999).is_none());
}

/// A range traced for a design that was reimported meanwhile (its
/// revision stamp moved) is refused, so the new import never carries the old geometry's range;
/// with the stamp it was resolved at the same write goes through.
#[test]
fn store_range_refuses_a_design_reimported_after_it_was_resolved() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let entry_id = db
        .lock()
        .expect("the database lock is never poisoned in a test")
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: "Reimported".to_string(),
                url: "local://reimported.asc".to_string(),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves");
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let resolved_at = stamp_of(&db, entry_id);
    // The reimport of the same id.
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .save_diagram_detail(&FacetingDiagramDetail::default(), entry_id)
        .expect("the detail saves");
    assert_ne!(stamp_of(&db, entry_id), resolved_at, "the stamp moved");
    assert_eq!(
        store_range(&ctx, entry_id, "Reimported", 77, N0_E4, resolved_at, bounds()),
        Outcome::Stale
    );
    assert!(stored_range(&db, entry_id).is_none(), "nothing was stored");
    let current = stamp_of(&db, entry_id);
    assert_eq!(
        store_range(&ctx, entry_id, "Reimported", 77, N0_E4, current, bounds()),
        Outcome::Computed
    );
}

/// The RI-range resolve goes through the checked material path and
/// carries the stamp AFTER the material's own writes, so its range is stored, while a reimport
/// between the resolve and the store leaves the vault without the old range.
#[test]
fn resolve_entry_carries_the_stamp_after_its_material_writes_and_a_reimport_voids_it() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    let entry_id = store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "sapphire.psdd",
        text.into_bytes(),
    );
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let Resolve::Ready(design) = resolve_entry(&ctx, entry_id, &AtomicBool::new(false)) else {
        panic!("the design resolves");
    };
    assert_eq!(
        design.stamp,
        stamp_of(&db, entry_id),
        "the stamp is the one after the material's own write"
    );
    assert_eq!(
        design.n0_e4,
        n0_key(f64::from(design.material.dispersion.n_d()))
    );
    assert_eq!(
        store_range(
            &ctx,
            entry_id,
            &design.title,
            design.hash,
            design.n0_e4,
            design.stamp,
            bounds()
        ),
        Outcome::Computed
    );
    let first = stored_range(&db, entry_id).expect("a row was stored");

    // Reimport the same id with another material, then release the old work.
    let ruby = design_file_text(
        MaterialSelection {
            name: Some("Ruby".to_string()),
            ..MaterialSelection::none()
        },
        Some(9.0),
        None,
    );
    db.lock()
        .expect("the database lock is never poisoned in a test")
        .save_diagram_detail(
            &FacetingDiagramDetail {
                attached_files: vec![AttachedFile {
                    name: "sapphire.psdd".to_string(),
                    url: String::new(),
                    content: ruby.into_bytes(),
                }],
                ..FacetingDiagramDetail::default()
            },
            entry_id,
        )
        .expect("the reimport saves");
    let other = RangeBounds {
        n_low: Some(1.2),
        n_high: Some(2.9),
        threshold_version: THRESHOLD_VERSION,
    };
    assert_eq!(
        store_range(
            &ctx,
            entry_id,
            &design.title,
            design.hash,
            design.n0_e4,
            design.stamp,
            other
        ),
        Outcome::Stale
    );
    assert_eq!(
        stored_range(&db, entry_id),
        Some(first),
        "the old work changed nothing"
    );
}

/// A cancel during the material choice ends both paths as cancelled: nothing is counted and no
/// title is reported.
#[test]
fn a_cancel_during_the_material_choice_counts_no_ri_range_as_failed() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let text = design_file_text(MaterialSelection::none(), None, None);
    let entry_id = store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "unnamed.psdd",
        text.into_bytes(),
    );
    let candidates = ri_candidates();
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let queue = WorkQueue::new([entry_id]);
    let tally = Tally::default();
    let progress = Mutex::new(Progress::default());
    let cancel = AtomicBool::new(true);
    let remote_peer = RemotePeer::new(false);
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel: &cancel,
        peer: &remote_peer,
        fetch: None,
        clock: LaneClock::real(),
        design_total: 1,
        local_lane_total: 0,
        remote_lane_total: 1,
    };

    assert_eq!(process_entry(&ctx, entry_id, &cancel), Outcome::Cancelled);
    let mut titled = false;
    let step = process_remote_entry(&ctx, &unasked, entry_id, &cancel, |_| titled = true);
    assert!(matches!(step, RemoteStep::Unsent(Outcome::Cancelled)));
    assert!(!titled);
    shared.tally.account(Outcome::Cancelled);

    assert_eq!(
        tally.counts(),
        crate::gui::batch::design_tally::Counts::default()
    );
}

/// A design whose stone cannot be rebuilt is skipped, not failed, and the summary names it.
#[test]
fn a_design_that_cannot_be_rebuilt_is_skipped_and_named() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let (good, broken, full) = {
        let guard = db.lock().expect("the database lock is not poisoned");
        let text = design_file_text(selection, Some(9.0), None);
        let good = store_titled_design_file(&guard, "Good", "good.psdd", text.into_bytes());
        let broken = store_titled_design_file(
            &guard,
            "Broken",
            "broken.asc",
            b"not a schedule".to_vec(),
        );
        let full = guard
            .get_diagram_full(broken)
            .expect("the record reads")
            .expect("the record exists");
        drop(guard);
        (good, broken, full)
    };
    let planes = resolve_catalogue_planes(&full);
    let GeometryFidelity::Approximate(reason) = planes.fidelity() else {
        panic!("the broken design has no exact geometry");
    };
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let queue = WorkQueue::new([good, broken]);
    let tally = Tally::default();
    let progress = Mutex::new(Progress::default());
    let cancel = AtomicBool::new(false);
    let remote_peer = RemotePeer::new(false);
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel: &cancel,
        peer: &remote_peer,
        fetch: None,
        clock: LaneClock::real(),
        design_total: 2,
        local_lane_total: 1,
        remote_lane_total: 0,
    };

    run_local_lane(&shared, &Weak::default());

    let counts = tally.counts();
    assert_eq!((counts.computed, counts.failed, counts.skipped), (1, 0, 1));
    assert_eq!(counts.completed(), 2);
    assert_eq!(
        ctx.skipped.summary(),
        format!(
            " Skipped 1 design: 1 whose stone cannot be rebuilt exactly (first: \"Broken\": {}).",
            reason.trim_end_matches('.')
        )
    );
}

/// An entry that is not in the vault any more is no failure and stores nothing.
#[test]
fn a_deleted_design_is_finished_and_stores_nothing() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let cancel = AtomicBool::new(false);
    assert_eq!(process_entry(&ctx, 999_999, &cancel), Outcome::Gone);
    assert_eq!(ctx.failures.summary(), "");
    assert!(stored_range(&db, 999_999).is_none());
}

/// The remote path resolves through the same function, so a deleted design is settled without
/// the remote being asked or the local lanes being given a retry.
#[test]
fn a_deleted_design_is_finished_on_the_remote_path_too() {
    let (db, angle_table_entries) = empty_ctx_parts();
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let cancel = AtomicBool::new(false);
    let mut titled = false;
    let step = process_remote_entry(&ctx, &unasked, 999_999, &cancel, |_| titled = true);
    assert_eq!(step, RemoteStep::Unsent(Outcome::Gone));
    assert_eq!(ctx.failures.summary(), "");
    assert!(stored_range(&db, 999_999).is_none());
    assert!(!titled, "nothing resolved, so no title and nothing sent");
}

#[test]
fn an_ri_range_batch_counts_an_untraceable_design_as_skipped() {
    use crate::gui::batch::test_records::{UNTRACEABLE_SUMMARY, store_design_with_index};

    let (db, entries) = empty_ctx_parts();
    let (good, skipped) = {
        let guard = db.lock().expect("database");
        (
            store_design_with_index(&guard, "Good", MaterialSelection::none(), Some("1.54")),
            store_design_with_index(&guard, "Skipped", MaterialSelection::none(), None),
        )
    };
    let candidates = [RiPresetCandidate { name: "Quartz".to_owned(), refractive_index: 1.544 }];
    let ctx = BatchContext { material_candidates: &candidates, ..BatchContext::for_tests(&db, &entries) };
    let queue = WorkQueue::new([good, skipped]);
    let tally = Tally::default();
    let progress = Mutex::new(Progress::default());
    let cancel = AtomicBool::new(false);
    let remote_peer = RemotePeer::new(false);
    let shared = LaneShared {
        ctx: &ctx, queue: &queue, tally: &tally, progress: &progress, cancel: &cancel,
        peer: &remote_peer, fetch: None, clock: LaneClock::real(),
        design_total: 2, local_lane_total: 1, remote_lane_total: 0,
    };

    let Resolve::Ready(stone) = resolve_entry(&ctx, good, &cancel) else { panic!("Quartz resolves") };
    let saved = store_range(&ctx, good, "Good", stone.hash, stone.n0_e4, stone.stamp, RangeBounds {
        n_low: Some(1.4), n_high: Some(1.7), threshold_version: THRESHOLD_VERSION,
    });
    assert_eq!(saved, Outcome::Computed);
    shared.tally.account(saved);
    assert!(matches!(resolve_entry(&ctx, skipped, &cancel), Resolve::Skipped));
    assert_eq!(process_entry(&ctx, skipped, &cancel), Outcome::Skipped);
    shared.tally.account(Outcome::Skipped);
    let counts = tally.counts();
    assert_eq!((counts.computed, counts.failed, counts.skipped), (1, 0, 1));
    assert_eq!(counts.completed(), 2);

    let report = crate::gui::batch::design_tally::DesignReport {
        what: "RI ranges",
        counts,
        design_total: 2,
        details: ctx.skipped.summary(),
        ..Default::default()
    };
    assert_eq!(
        report.line(),
        format!("Computed RI ranges for 1 design.{UNTRACEABLE_SUMMARY}")
    );
    assert!(stored_range(&db, skipped).is_none());
}
