//! A local lane takes a whole design: it resolves it once, draws its views one after the other
//! and leaves the views a cancel kept it from.

use super::{
    BatchContext, LaneShared, lane_run, quartz, solid_batch, three_designs,
};
use crate::{
    MainWindow,
    bridge::preview_render::SolidPreviewError,
    gui::batch::preview::{
        engine::{run_local_lane, test_lane::LaneParts},
        wiring::PreviewBatchOutcome,
    },
};
use pleochroma_vault::db::sqlite::Database;
use slint::Weak;
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Runs one local lane to the end of the queue.
fn drain(shared: &LaneShared<'_>) {
    run_local_lane(shared, &Weak::<MainWindow>::default());
}

/// How many of the two pictures of each design in `ids` are stored.
fn stored(db: &Mutex<Database>, ids: &[i64]) -> usize {
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    ids.iter()
        .map(|&id| {
            let images = guard.get_preview_images(id).expect("the preview row reads");
            usize::from(images.front.is_some()) + usize::from(images.top.is_some())
        })
        .sum()
}

#[test]
fn a_local_lane_resolves_a_design_once_for_both_views() {
    for solid in [true, false] {
        let (db, ids) = three_designs();
        let candidates = quartz();
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let resolved = Mutex::new(Vec::new());
        let hook = |id: i64| {
            resolved
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(id);
        };
        let ctx = BatchContext {
            material_candidates: &candidates,
            preview_size: if solid { 32 } else { 8 },
            solid,
            on_resolve: Some(&hook),
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let ((), outcome) = lane_run(&ctx, &ids, (1, 0), drain);
        assert_eq!(
            *resolved.lock().unwrap_or_else(PoisonError::into_inner),
            ids,
            "solid {solid}"
        );
        assert_eq!(outcome.generated, 3, "solid {solid}");
        assert_eq!(stored(&db, &ids), 6, "solid {solid}");
    }
}

/// A design that does not resolve counts once and the others are drawn.
#[test]
fn a_design_a_lane_cannot_draw_counts_once() {
    let (db, ids) = three_designs();
    let second = ids[1];
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let hook = move |id: i64| assert!(id != second, "the resolve broke");
    let ctx = BatchContext {
        material_candidates: &candidates,
        solid: true,
        on_resolve: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let parts = LaneParts::new(&ids);
    drain(&LaneShared {
        local_lane_total: 1,
        remote_lane_total: 0,
        ..parts.shared(&ctx)
    });
    let outcome = PreviewBatchOutcome::from_tally(&parts.tally, 0, false);
    assert_eq!((outcome.generated, outcome.failed), (2, 1));
    let progress = parts
        .progress
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    assert_eq!(progress.completed(), 3);
}

/// A cancel raised in the first trace leaves the rest of the design and of the batch alone.
#[test]
fn a_cancel_leaves_the_views_that_were_not_begun() {
    let (db, ids) = three_designs();
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let parts = LaneParts::new(&ids);
    let cancel = Arc::clone(&parts.cancel);
    let traces = AtomicUsize::new(0);
    let hook = || {
        traces.fetch_add(1, Ordering::SeqCst);
        cancel.store(true, Ordering::SeqCst);
    };
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_trace: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    drain(&LaneShared {
        local_lane_total: 1,
        remote_lane_total: 0,
        ..parts.shared(&ctx)
    });
    let outcome = PreviewBatchOutcome::from_tally(&parts.tally, 0, false);
    assert_eq!(traces.load(Ordering::SeqCst), 1);
    assert_eq!(stored(&db, &ids), 0);
    assert_eq!(
        (outcome.generated, outcome.failed, outcome.partial),
        (0, 0, 0)
    );
}

#[test]
fn a_solid_batch_of_size_zero_counts_the_design_and_names_the_reason() {
    let batch = solid_batch(0, false);
    assert_eq!(batch.outcome.failed, 1);
    assert_eq!(batch.outcome.size_refused, Some(SolidPreviewError::Empty));
}
