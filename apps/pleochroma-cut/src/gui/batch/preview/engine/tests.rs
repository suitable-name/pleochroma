//! A preview batch loses only the design whose resolve or save
//! panics, and goes on when threads are refused. A refused picture size
//! reaches the batch's result line.

use super::{
    BatchContext, DesignAccum, LaneShared, LiveProgress, LocalGpu, PreviewPipeline, Tally,
    build_items, local_lane::cut_off, run_batch_lanes, run_local_lane, test_lane::LaneParts,
};
use crate::{
    MainWindow,
    bridge::preview_render::SolidPreviewError,
    gui::{
        batch::{
            batch_queue::{LanePlan, WorkQueue},
            preview::{
                scan::scan_missing_preview_ids,
                wiring::{PreviewBatchOutcome, summary_line},
            },
            preview_cache::PreviewThumbnailCache,
            test_records::{design_file_text, store_design_file, store_titled_design_file},
        },
        editor::{GeometryFidelity, resolve_catalogue_planes},
    },
    harness_support::refuse_next_thread,
    settings::{LiveComputeTarget, WorkerSettings},
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_solid::raster::FrameSizeError;
use pleochroma_vault::{db::sqlite::Database, model::material_match::RiPresetCandidate};
use slint::Weak;
use std::{
    collections::{BTreeSet, HashMap},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

mod lanes;
mod refused;

/// The shared state of a batch over `ids` with `lanes` (local, remote), run by `body`; the
/// second value is what the batch's tally says afterwards.
pub(super) fn lane_run<R>(
    ctx: &BatchContext<'_>,
    ids: &[i64],
    lanes: (u32, u32),
    body: impl FnOnce(&LaneShared<'_>) -> R,
) -> (R, PreviewBatchOutcome) {
    let parts = LaneParts::new(ids);
    let result = body(&LaneShared {
        local_lane_total: lanes.0,
        remote_lane_total: lanes.1,
        ..parts.shared(ctx)
    });
    (result, PreviewBatchOutcome::from_tally(&parts.tally, 0, false))
}

/// The one built-in candidate the traced tests pick from.
pub(super) fn quartz() -> [RiPresetCandidate; 1] {
    [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }]
}

/// One refused start: the thread's name, the plan, the local and remote lanes, whether the
/// batch is solid, its designs, and the generated and failed counts expected.
type RefusedThreadCase<'a> = (
    Option<&'static str>,
    LanePlan,
    (u32, u32),
    bool,
    &'a [i64],
    (u32, u32),
);

/// A refused ticker, lane or dispatcher costs no design, and the batch returns.
#[test]
fn a_preview_batch_with_refused_threads_draws_every_design() {
    let (db, ids) = three_designs();
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let worker = WorkerSettings::default();
    let plan_of = |target, configured| {
        LanePlan::for_target(target, configured).expect("the plan has a side")
    };
    let local = plan_of(LiveComputeTarget::LocalOnly, false);
    let both = plan_of(LiveComputeTarget::Both, true);
    let remote = plan_of(LiveComputeTarget::RemoteOnly, true);
    let absent = [101, 102, 103];
    let rows: [RefusedThreadCase<'_>; 5] = [
        (Some("preview-lane"), local, (4, 0), true, &ids, (3, 0)),
        (Some("preview-ticker"), local, (4, 0), true, &ids, (3, 0)),
        (Some("preview-dispatcher"), both, (1, 1), true, &ids, (3, 0)),
        (Some("preview-dispatcher"), remote, (0, 2), false, &absent, (0, 3)),
        (None, local, (2, 0), true, &ids, (3, 0)),
    ];
    for (name, plan, lanes, solid, entries, expected) in rows {
        let ctx = BatchContext {
            material_candidates: &candidates,
            solid,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let fault = name.map(refuse_next_thread);
        let (lost, outcome) = lane_run(&ctx, entries, lanes, |shared| {
            let lost = run_batch_lanes(
                shared,
                &LocalGpu::new(),
                plan,
                Some(&worker),
                &Weak::<MainWindow>::default(),
                lanes.1,
            );
            assert_eq!(shared.queue.returns_open(), 0, "{name:?} {lanes:?}");
            lost
        });
        assert_eq!(lost, 0, "{name:?} {lanes:?}");
        assert!(
            fault.is_none_or(|fault| fault.reached()),
            "{name:?} {lanes:?}"
        );
        assert_eq!(
            (outcome.generated, outcome.failed),
            expected,
            "{name:?} {lanes:?}"
        );
    }
}

/// A panic in the resolve or in the save costs one design, and the summary names it.
#[test]
fn a_design_that_panics_fails_alone() {
    for in_save in [false, true] {
        let (db, ids) = three_designs();
        let second = ids[1];
        let resolve_hook = move |id: i64| assert!(id != second, "the resolve broke");
        let save_hook = move |id: i64| assert!(id != second, "the save broke");
        let candidates = quartz();
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            material_candidates: &candidates,
            solid: true,
            on_resolve: (!in_save).then_some(&resolve_hook as &(dyn Fn(i64) + Sync)),
            on_save: in_save.then_some(&save_hook as &(dyn Fn(i64) + Sync)),
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let parts = LaneParts::new(&ids);
        let shared = LaneShared {
            local_lane_total: 1,
            remote_lane_total: 0,
            ..parts.shared(&ctx)
        };
        run_local_lane(&shared, &Weak::<MainWindow>::default());
        let outcome = PreviewBatchOutcome::from_tally(&parts.tally, 0, false);
        assert_eq!(
            (outcome.generated, outcome.failed, outcome.partial),
            (2, 1, 0),
            "in the save: {in_save}"
        );
        assert!(
            parts
                .design_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        );
        let live = parts
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!((live.completed(), live.local_active), (3, 0));
        let expected = if in_save {
            format!("the previews of entry {second} could not be saved: the save broke")
        } else {
            format!("entry {second} could not be prepared: the resolve broke")
        };
        assert_eq!(ctx.unread_input.get(), Some(&expected));
    }
}

/// The resolve is guarded on the remote side too.
#[test]
fn a_remote_dispatcher_survives_a_design_that_panics() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let id = store_design_file(&db, "d.psdd", text.into_bytes());
    let db = Mutex::new(db);
    let hook = |_: i64| panic!("the resolve broke");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        on_resolve: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let worker = WorkerSettings::default();
    let plan = LanePlan::for_target(LiveComputeTarget::RemoteOnly, true)
        .expect("the plan has a side");
    let (lost, outcome) = lane_run(&ctx, &[id], (0, 1), |shared| {
        run_batch_lanes(
            shared,
            &LocalGpu::new(),
            plan,
            Some(&worker),
            &Weak::<MainWindow>::default(),
            1,
        )
    });
    assert_eq!(lost, 0);
    assert_eq!((outcome.generated, outcome.failed), (0, 1));
    assert!(
        ctx.unread_input
            .get()
            .is_some_and(|sentence| sentence.contains("the resolve broke"))
    );
}

/// The whole result line, part by part.
#[test]
fn the_summary_names_what_was_not_reached() {
    let line = |outcome: PreviewBatchOutcome| summary_line(&outcome, false);
    assert_eq!(
        line(PreviewBatchOutcome {
            generated: 12,
            not_reached: 88,
            cancelled: true,
            ..Default::default()
        }),
        "Generated previews for 12 designs, 88 not reached (cancelled)."
    );
    assert_eq!(
        line(PreviewBatchOutcome {
            generated: 1,
            not_reached: 4,
            lanes_lost: 1,
            ..Default::default()
        }),
        "Generated previews for 1 design, 4 not reached. Part of the batch stopped because of \
         an internal error. Run it again for the rest."
    );
    assert_eq!(
        line(PreviewBatchOutcome {
            generated: 12,
            failed: 2,
            partial: 1,
            angle_table: 3,
            not_reached: 88,
            cancelled: true,
            ..Default::default()
        }),
        "Generated previews for 12 designs, 2 failed, 1 with one view only (they are still \
         listed as missing), 3 from the angle table (no usable design file), 88 not reached \
         (cancelled)."
    );
    assert_eq!(
        line(PreviewBatchOutcome::default()),
        "Generated previews for 0 designs."
    );
    assert_eq!(
        line(PreviewBatchOutcome {
            generated: 1,
            lost_light: 3,
            ..Default::default()
        }),
        format!(
            "Generated previews for 1 design. 3 pictures: {}.",
            crate::bridge::solve_note::SOLVE_NOTE
        )
    );
}

/// Why the rest was not sent stands in the line only while something is left.
#[test]
fn the_summary_says_why_the_rest_was_not_sent() {
    let line = |not_reached| {
        summary_line(
            &PreviewBatchOutcome {
                not_reached,
                remote_over: Some("connection refused".into()),
                ..Default::default()
            },
            false,
        )
    };
    assert_eq!(
        line(10),
        "Generated previews for 0 designs, 10 not reached. The rest was not sent, because the \
         remote coordinator could not be used: connection refused."
    );
    assert_eq!(line(0), "Generated previews for 0 designs.");
}

/// Runs one local lane over two designs, with `hook` at every trace.
fn traced_two_designs(hook: &(dyn Fn() + Sync)) -> PreviewBatchOutcome {
    let (db, ids) = three_designs();
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_trace: Some(hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let ((), outcome) = lane_run(&ctx, &ids[..2], (1, 0), |shared| {
        run_local_lane(shared, &Weak::<MainWindow>::default());
    });
    outcome
}

/// A panic costs the lane one view, whatever its text says: no view is drawn twice.
#[test]
fn a_view_that_fails_for_its_own_reason_is_not_drawn_twice() {
    for message in ["bad scene", "wgpu: device lost"] {
        let traces = AtomicUsize::new(0);
        let hook = || {
            assert_ne!(traces.fetch_add(1, Ordering::SeqCst), 0, "{message}");
        };
        let outcome = traced_two_designs(&hook);
        assert_eq!(
            (outcome.generated, outcome.partial, outcome.failed),
            (1, 1, 0),
            "{message}"
        );
        assert_eq!(traces.load(Ordering::SeqCst), 4, "{message}");
    }
}

/// What one solid batch of one stored design left behind.
struct SolidBatch {
    outcome: PreviewBatchOutcome,
    front: Option<Vec<u8>>,
    top: Option<Vec<u8>>,
}

/// Runs the local lane of a solid batch over one stored design at `size`, with the batch's
/// Cancel raised from the start when `cancelled`.
fn solid_batch(size: u32, cancelled: bool) -> SolidBatch {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let id = store_design_file(&db, "d.psdd", text.into_bytes());
    let db = Mutex::new(db);
    let candidates = [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }];
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        preview_size: size,
        solid: true,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let parts = LaneParts::new(&[id]);
    parts.cancel.store(cancelled, Ordering::Relaxed);
    let shared = LaneShared {
        local_lane_total: 1,
        remote_lane_total: 0,
        ..parts.shared(&ctx)
    };
    run_local_lane(&shared, &Weak::<MainWindow>::default());
    let outcome =
        PreviewBatchOutcome::from_tally(&parts.tally, 0, parts.cancel.load(Ordering::Relaxed));
    let images = db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_preview_images(id)
        .expect("the preview row reads");
    SolidBatch {
        outcome,
        front: images.front,
        top: images.top,
    }
}

/// A library of three designs and their ids, in the order a batch takes them.
pub(super) fn three_designs() -> (Mutex<Database>, [i64; 3]) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let ids = ["a.psdd", "b.psdd", "c.psdd"].map(|name| {
        let text = design_file_text(MaterialSelection::none(), None, None);
        store_design_file(&db, name, text.into_bytes())
    });
    (Mutex::new(db), ids)
}

/// What `lane` leaves behind in a cancelled traced batch and in the run after it.
///
/// Three designs, two views each: the first is traced, both views of the second fail, and the
/// batch is cancelled while the second view of the third is being traced. `lane` runs the
/// shared queue to its end.
pub(super) fn assert_a_cut_view_leaves_no_trace(lane: &dyn Fn(&LaneShared<'_>)) {
    let (db, ids) = three_designs();
    let [done, failed, cut] = ids;
    let candidates = [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }];
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let cancel = AtomicBool::new(false);
    let traces = AtomicUsize::new(0);
    let hook = || match traces.fetch_add(1, Ordering::SeqCst) + 1 {
        3 | 4 => panic!("this view's trace fails"),
        6 => cancel.store(true, Ordering::SeqCst),
        _ => {}
    };
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_trace: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let cache = PreviewThumbnailCache::for_tests();
    let run = |entries: &[i64]| {
        let queue = WorkQueue::new(build_items(entries));
        let design_state: Mutex<HashMap<i64, DesignAccum>> = Mutex::new(HashMap::new());
        let (tally, progress) = (Tally::default(), Mutex::new(LiveProgress::default()));
        lane(&LaneShared {
            ctx: &ctx,
            queue: &queue,
            design_state: &design_state,
            tally: &tally,
            progress: &progress,
            cancel: &cancel,
            design_total: 3,
            local_lane_total: 1,
            remote_lane_total: 0,
            remote_batch_size: 10,
            pipeline: PreviewPipeline::Lanes,
            sit_out_toasted: AtomicBool::new(false),
        remote_over: std::sync::OnceLock::new(),
            thumbnail_cache: &cache,
        });
        (
            tally.generated.load(Ordering::Relaxed),
            tally.failed.load(Ordering::Relaxed),
            tally.partial.load(Ordering::Relaxed),
        )
    };
    let stored = |id| {
        let images = db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_preview_images(id)
            .expect("the preview row reads");
        (images.front.is_some(), images.top.is_some())
    };
    let outdated = || {
        let mut listed = scan_missing_preview_ids(&db, ctx.preview_size, ctx.preview_spp);
        listed.sort_unstable();
        listed
    };
    assert_eq!(outdated(), ids, "control: nothing has a picture yet");

    assert_eq!(
        run(&ids),
        (1, 1, 0),
        "(generated, failed, partial): the cut design is in none"
    );
    assert_eq!(
        traces.load(Ordering::SeqCst),
        6,
        "the cancel landed in a trace"
    );
    assert_eq!(stored(done), (true, true), "control: the finished design");
    assert_eq!(stored(failed), (false, false), "control: the failed design");
    assert_eq!(
        stored(cut),
        (false, false),
        "nothing of the cut design is stored"
    );
    assert_eq!(outdated(), [failed, cut]);

    cancel.store(false, Ordering::SeqCst);
    assert_eq!(run(&[cut]), (1, 0, 0), "the next run makes it");
    assert_eq!(stored(cut), (true, true));
    assert_eq!(outdated(), [failed]);
}

/// A view the cancel cut off on the local lane counts as neither made nor failed, and nothing of
/// its design is stored. Fails when the lane finishes it: the design is then saved with one view
/// and counted as partial. It holds what the module doc of `gui::batch::preview` says about
/// Cancel.
#[test]
fn a_view_cut_off_on_the_local_lane_leaves_no_trace() {
    assert_a_cut_view_leaves_no_trace(&|shared| {
        run_local_lane(shared, &Weak::<MainWindow>::default());
    });
}

/// Cut off is a view without a picture while the cancel is raised: the one decision every local
/// path asks.
#[test]
fn a_view_without_a_picture_is_cut_off_only_while_the_cancel_is_raised() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let queue = WorkQueue::new(build_items(&[]));
    let design_state: Mutex<HashMap<i64, DesignAccum>> = Mutex::new(HashMap::new());
    let (tally, progress) = (Tally::default(), Mutex::new(LiveProgress::default()));
    let cancel = AtomicBool::new(false);
    let cache = PreviewThumbnailCache::for_tests();
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        design_state: &design_state,
        tally: &tally,
        progress: &progress,
        cancel: &cancel,
        design_total: 0,
        local_lane_total: 1,
        remote_lane_total: 0,
        remote_batch_size: 10,
        pipeline: PreviewPipeline::Lanes,
        sit_out_toasted: AtomicBool::new(false),
        remote_over: std::sync::OnceLock::new(),
        thumbnail_cache: &cache,
    };
    let picture = vec![1];
    for (cancelled, drawn, expected) in [
        (true, None, true),
        (false, None, false),
        (true, Some(&picture), false),
        (false, Some(&picture), false),
    ] {
        cancel.store(cancelled, Ordering::Relaxed);
        assert_eq!(cut_off(&shared, drawn), expected, "{cancelled} {drawn:?}");
    }
}

/// A design whose stone cannot be rebuilt is skipped, not failed, and the summary names it, in
/// a traced and in a solid batch.
#[test]
fn a_design_that_cannot_be_rebuilt_is_skipped_and_named() {
    for solid in [false, true] {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let selection = MaterialSelection {
            name: Some("Sapphire".to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let good = store_titled_design_file(&db, "Good", "good.psdd", text.into_bytes());
        let broken =
            store_titled_design_file(&db, "Broken", "broken.asc", b"not a schedule".to_vec());
        let full = db
            .get_diagram_full(broken)
            .expect("the record reads")
            .expect("the record exists");
        let planes = resolve_catalogue_planes(&full);
        let GeometryFidelity::Approximate(reason) = planes.fidelity() else {
            panic!("the broken design has no exact geometry");
        };
        let db = Mutex::new(db);
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            preview_size: 16,
            preview_spp: 4,
            solid,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let queue = WorkQueue::new(build_items(&[good, broken]));
        let design_state: Mutex<HashMap<i64, DesignAccum>> = Mutex::new(HashMap::new());
        let (tally, progress) = (Tally::default(), Mutex::new(LiveProgress::default()));
        let cancel = AtomicBool::new(false);
        let cache = PreviewThumbnailCache::for_tests();
        let shared = LaneShared {
            ctx: &ctx,
            queue: &queue,
            design_state: &design_state,
            tally: &tally,
            progress: &progress,
            cancel: &cancel,
            design_total: 2,
            local_lane_total: 1,
            remote_lane_total: 0,
            remote_batch_size: 10,
            pipeline: PreviewPipeline::Lanes,
            sit_out_toasted: AtomicBool::new(false),
        remote_over: std::sync::OnceLock::new(),
            thumbnail_cache: &cache,
        };
        run_local_lane(&shared, &Weak::<MainWindow>::default());
        assert_eq!(tally.generated.load(Ordering::Relaxed), 1, "solid {solid}");
        assert_eq!(tally.failed.load(Ordering::Relaxed), 0, "solid {solid}");
        assert_eq!(
            ctx.skipped.summary(),
            format!(
                " Skipped 1 design: 1 whose stone cannot be rebuilt exactly (first: \"Broken\": {}).",
                reason.trim_end_matches('.')
            )
        );
    }
}

/// A solid batch at a size the rasterizer refuses counts the design failed,
/// stores no picture and says the rejected dimensions in its result line. Fails while the
/// refusal is only logged: the line is then "... 0 designs, 1 failed." with no reason.
#[test]
fn a_refused_picture_size_is_counted_and_said_in_the_batch_result() {
    let batch = solid_batch(u32::MAX, false);
    assert_eq!(
        batch.outcome.size_refused,
        Some(SolidPreviewError::Size(FrameSizeError {
            width: u32::MAX,
            height: u32::MAX,
        }))
    );
    assert_eq!((batch.outcome.generated, batch.outcome.failed), (0, 1));
    assert_eq!((batch.front, batch.top), (None, None));
    let line = summary_line(&batch.outcome, true);
    assert!(
        line.contains("1 failed")
            && line.contains("cannot be drawn")
            && line.contains("4294967295 x 4294967295"),
        "{line}"
    );
}

/// The control and the other outcomes. A supported size stores two pictures
/// of that size with no reason; a zero size is its own refusal; a cancelled batch counts
/// nothing and names no size.
#[test]
fn a_supported_size_a_zero_size_and_a_cancel_are_distinct_outcomes() {
    let drawn = solid_batch(48, false);
    assert_eq!((drawn.outcome.generated, drawn.outcome.failed), (1, 0));
    assert_eq!(drawn.outcome.size_refused, None);
    for bytes in [drawn.front, drawn.top] {
        let png = bytes.expect("both views are stored");
        let image = image::load_from_memory(&png).expect("a stored picture decodes");
        assert_eq!((image.width(), image.height()), (48, 48));
    }
    assert_eq!(
        summary_line(&drawn.outcome, true),
        "Generated solid previews for 1 design."
    );

    let zero = solid_batch(0, false);
    assert_eq!(zero.outcome.size_refused, Some(SolidPreviewError::Empty));
    assert_eq!((zero.outcome.generated, zero.outcome.failed), (0, 1));

    let cancelled = solid_batch(u32::MAX, true);
    assert_eq!(cancelled.outcome.size_refused, None);
    assert_eq!(
        (cancelled.outcome.generated, cancelled.outcome.failed),
        (0, 0)
    );
    assert!(cancelled.outcome.cancelled);
}

/// Fails if a picture that lost light is dropped, or not counted on the
/// batch's summary line.
#[test]
fn a_picture_that_lost_light_is_kept_and_counted_on_the_summary_line() {
    let mut failures = pleochroma::optics::raytracer::FieldSolveFailures::NONE;
    failures.record(3);
    let mut lost = pleochroma::optics::raytracer::FrameSolveReport::default();
    lost.record(0, failures);
    let tally = Tally::default();
    let clean = pleochroma::optics::raytracer::FrameSolveReport::default();
    assert_eq!(tally.traced_picture((vec![1], clean)), vec![1]);
    let quiet = summary_line(&PreviewBatchOutcome::from_tally(&tally, 0, false), false);
    assert!(
        !quiet.contains(crate::bridge::solve_note::SOLVE_NOTE),
        "{quiet}"
    );
    assert_eq!(tally.traced_picture((vec![2], lost)), vec![2]);
    let outcome = PreviewBatchOutcome::from_tally(&tally, 0, false);
    assert_eq!(outcome.lost_light, 1);
    let line = summary_line(&outcome, false);
    assert!(
        line.ends_with(&format!(
            " 1 picture: {}.",
            crate::bridge::solve_note::SOLVE_NOTE
        )),
        "{line}"
    );
}

#[test]
fn a_traced_preview_batch_counts_an_untraceable_design_as_skipped() {
    use crate::gui::batch::test_records::{UNTRACEABLE_SUMMARY, store_design_with_index};

    let db = Database::new(Some(":memory:")).expect("database");
    let good = store_design_with_index(&db, "Good", MaterialSelection::none(), Some("1.54"));
    let skipped = store_design_with_index(&db, "Skipped", MaterialSelection::none(), None);
    let db = Mutex::new(db);
    let entries = Mutex::new(BTreeSet::new());
    let candidates = [RiPresetCandidate { name: "Quartz".to_owned(), refractive_index: 1.544 }];
    let ctx = BatchContext {
        material_candidates: &candidates,
        preview_size: 16,
        preview_spp: 4,
        ..BatchContext::for_tests(&db, &entries)
    };
    let queue = WorkQueue::new(build_items(&[good, skipped]));
    let tally = Tally::default();
    let progress = Mutex::new(LiveProgress::default());
    let design_state = Mutex::new(HashMap::new());
    let cancel = AtomicBool::new(false);
    let cache = PreviewThumbnailCache::for_tests();
    let shared = LaneShared {
        ctx: &ctx, queue: &queue, design_state: &design_state, tally: &tally, progress: &progress,
        cancel: &cancel, design_total: 2, local_lane_total: 1, remote_lane_total: 0,
        remote_batch_size: 10, pipeline: PreviewPipeline::Lanes,
        sit_out_toasted: AtomicBool::new(false),
        remote_over: std::sync::OnceLock::new(), thumbnail_cache: &cache,
    };
    run_local_lane(&shared, &Weak::default());
    let outcome = PreviewBatchOutcome::from_finished(&ctx, &tally, 0, false);
    assert_eq!((outcome.generated, outcome.failed), (1, 0));
    assert!(summary_line(&outcome, false).ends_with(UNTRACEABLE_SUMMARY));
}
