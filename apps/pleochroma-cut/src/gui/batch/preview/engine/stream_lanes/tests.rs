//! Every view of the Stream pipeline is counted out of the queue on every exit, so a producer
//! never waits for a view nobody will finish. No GPU is needed.

use super::*;
use crate::{
    gui::batch::{
        preview::engine::{
            BatchContext, PreviewPipeline, build_items,
            progress::dialog_figures,
            test_lane::LaneParts,
            tests::{assert_a_cut_view_leaves_no_trace, lane_run, quartz, three_designs},
        },
        test_records::{design_file_text, store_design_file},
    },
    harness_support::refuse_next_thread,
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::{db::sqlite::Database, model::material_match::RiPresetCandidate};
use std::collections::BTreeSet;

/// Runs `body` with a `LaneShared` built as the batch builds it (an in-memory library, no
/// design), the way the remote lane's run tests do.
fn with_shared<R>(body: impl FnOnce(&LaneShared<'_>) -> R) -> R {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    with_library(db, &[], false, body)
}

/// [`with_shared`] over `db`, with the pick's `candidates` and the batch's cancel raised when
/// `cancelled`.
fn with_library<R>(
    db: Database,
    candidates: &[RiPresetCandidate],
    cancelled: bool,
    body: impl FnOnce(&LaneShared<'_>) -> R,
) -> R {
    let db = Mutex::new(db);
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let parts = LaneParts::new(&[]);
    parts.cancel.store(cancelled, Ordering::Relaxed);
    let shared = LaneShared {
        remote_lane_total: 0,
        pipeline: PreviewPipeline::Stream,
        ..parts.shared(&ctx)
    };
    body(&shared)
}

/// A view the cancel cut off while a producer traced it on the CPU counts
/// as neither made nor failed. Fails when `render_on_cpu` finishes it: the design is then saved
/// with one view and counted as partial.
#[test]
fn a_view_cut_off_in_a_stream_producer_leaves_no_trace() {
    assert_a_cut_view_leaves_no_trace(&|shared| {
        // The GPU is never acquired, so the one producer renders every view itself.
        run_stream_lanes(
            shared,
            &LocalGpu::new(),
            &Weak::default(),
            1,
            &AtomicU32::new(0),
        );
    });
}

/// The same for a view the GPU declined, traced by a CPU worker. Fails when
/// `run_cpu_worker` finishes the cut view, or does not count it out.
#[test]
fn a_view_cut_off_in_a_cpu_worker_leaves_no_trace() {
    assert_a_cut_view_leaves_no_trace(&|shared| {
        let hub = Hub::new();
        thread::scope(|scope| {
            let consumer = hub.post.consumer(Consumer::Cpu);
            let worker_hub = &hub;
            scope.spawn(move || run_cpu_worker(shared, worker_hub, &Weak::default(), consumer));
            let _close = CloseOnDrop(&hub.post);
            while let Some(item) = shared.queue.claim_local() {
                let resolved =
                    resolve_design(shared.ctx, item.entry_id, shared.cancel).expect("the design resolves");
                let job = resolved.job(shared.ctx);
                let PreparedView { scene, .. } =
                    preview_render::prepare_view(&job, item.view).expect("a valid camera");
                let pending = Pending {
                    item,
                    revision: resolved.revision,
                    scene,
                    back: shared.queue.may_return(),
                };
                post_cpu(shared, &hub, &Weak::default(), pending);
            }
        });
        assert_eq!(shared.queue.returns_open(), 0);
    });
}

/// A material choice the cancel cut off leaves the views of the design alone; a design that
/// cannot be resolved without a cancel counts as failed.
#[test]
fn a_cancel_during_the_material_choice_leaves_no_view_of_the_stream_behind() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let id = store_design_file(&db, "unnamed.psdd", text.into_bytes());
    let candidates = preview_render::ri_candidates();
    with_library(db, &candidates, true, |shared| {
        produce_design(shared, &Hub::new(), &Weak::default(), &build_items(&[id]));
        assert_eq!(shared.tally.failed.load(Ordering::Relaxed), 0);
        assert_eq!(shared.tally.generated.load(Ordering::Relaxed), 0);
        assert!(
            shared
                .design_state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .is_empty()
        );
    });

    with_shared(|shared| {
        produce_design(shared, &Hub::new(), &Weak::default(), &build_items(&[404]));
        assert_eq!(shared.tally.failed.load(Ordering::Relaxed), 1);
    });
}

/// A panic while a view is finished (a failed save) still counts it
/// out and leaves the worker alive: `finish_open_item` is the wrapper `finish_pending` records
/// every view through, so the producers stop waiting for it.
#[test]
fn an_open_item_is_released_and_the_worker_lives_when_its_save_panics() {
    // Returns normally: the panic is caught inside, as in the encode and CPU workers' loops.
    finish_open_item(|| panic!("the save failed"));

    let (db, ids) = three_designs();
    let id = ids[0];
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let hook = |_: i64| panic!("the save failed");
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_save: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    lane_run(&ctx, &[], (0, 0), |shared| {
        for (left, item) in [1, 0].into_iter().zip(build_items(&[id])) {
            let pending = pending_view(shared, item);
            finish_pending(shared, &Weak::default(), pending, Some(vec![1]));
            assert_eq!(shared.queue.returns_open(), 0, "views still to come: {left}");
        }
    });
}

/// A producer that ends, whatever ended it, is counted out, so the router does not wait for it.
#[test]
fn a_producer_is_counted_out_when_it_panics() {
    let hub = Hub::new();
    assert_eq!(hub.producers_alive.load(Ordering::Acquire), 0);
    let _other = AliveGuard::enter(&hub.producers_alive);
    let ended = panic::catch_unwind(AssertUnwindSafe(|| {
        let _alive = AliveGuard::enter(&hub.producers_alive);
        assert_eq!(hub.producers_alive.load(Ordering::Acquire), 2);
        panic!("the producer died");
    }));
    assert!(ended.is_err());
    assert_eq!(hub.producers_alive.load(Ordering::Acquire), 1);
}

/// A router that cannot open a stream (no GPU, and no producer left to wait for it) ends and
/// publishes `Unavailable`, so every producer renders on the CPU instead of waiting for a stream
/// that is not coming.
#[test]
fn a_router_that_cannot_open_the_stream_leaves_the_producers_on_the_cpu() {
    with_shared(|shared| {
        let hub = Hub::new();
        assert!(matches!(
            *hub.link.lock().unwrap_or_else(PoisonError::into_inner),
            Link::Opening
        ));
        let ui_weak = Weak::default();
        let end = RouterEnd {
            shared,
            hub: &hub,
            ui_weak: &ui_weak,
        };
        run_router(end, &LocalGpu::new());
        assert!(matches!(
            *hub.link.lock().unwrap_or_else(PoisonError::into_inner),
            Link::Unavailable
        ));
        assert!(hub.submitter().is_none());
        assert_eq!(shared.queue.returns_open(), 0);
    });
}

/// Whichever thread of the pipeline is refused, the batch ends and no picture fails.
#[test]
fn a_stream_batch_with_a_refused_thread_ends_and_draws_every_design() {
    for name in [
        Some("preview-encoder"),
        Some("preview-processor"),
        Some("preview-router"),
        Some("preview-producer"),
        None,
    ] {
        let (db, ids) = three_designs();
        let candidates = quartz();
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            material_candidates: &candidates,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let fault = name.map(refuse_next_thread);
        let lost = AtomicU32::new(0);
        let ((), outcome) = lane_run(&ctx, &ids[..2], (3, 0), |shared| {
            run_stream_lanes(
                shared,
                &LocalGpu::new(),
                &Weak::default(),
                3,
                &lost,
            );
        });
        assert_eq!(
            (outcome.generated, outcome.failed, outcome.partial),
            (2, 0, 0),
            "{name:?}"
        );
        assert_eq!(lost.load(Ordering::Relaxed), 0, "{name:?}");
        assert!(fault.is_none_or(|fault| fault.reached()), "{name:?}");
    }
}

/// The stream view of `item`, as a producer prepares it.
fn pending_view<'q>(shared: &LaneShared<'q>, item: PreviewItem) -> Pending<'q> {
    let resolved = resolve_design(shared.ctx, item.entry_id, shared.cancel)
        .expect("the design resolves");
    let job = resolved.job(shared.ctx);
    let PreparedView { scene, .. } =
        preview_render::prepare_view(&job, item.view).expect("a valid camera");
    Pending {
        item,
        revision: resolved.revision,
        scene,
        back: shared.queue.may_return(),
    }
}

/// A view handed back by a queue without a worker is encoded or traced by the thread that has
/// it.
#[test]
fn a_picture_without_an_encoder_or_a_processor_worker_is_finished_by_its_holder() {
    for cancelled in [false, true] {
        let (db, ids) = three_designs();
        let id = ids[0];
        let candidates = quartz();
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            material_candidates: &candidates,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };
        let (open, outcome) = lane_run(&ctx, &[id], (1, 0), |shared| {
            let hub = Hub::new();
            let ui_weak = Weak::default();
            let mut views = build_items(&[id])
                .into_iter()
                .map(|item| pending_view(shared, item));
            let front = views.next().expect("a front view");
            let top = views.next().expect("a top view");
            shared.cancel.store(cancelled, Ordering::Relaxed);
            post_cpu(shared, &hub, &ui_weak, front);
            if !cancelled {
                post_encode(shared, &hub, &ui_weak, top, vec![glam::Vec3::ZERO; 64]);
            }
            shared.queue.returns_open()
        });
        let images = db
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_preview_images(id)
            .expect("the preview row reads");
        if cancelled {
            assert_eq!(open, 1);
            assert_eq!(
                (outcome.generated, outcome.failed, outcome.partial),
                (0, 0, 0)
            );
            assert_eq!((images.front, images.top), (None, None));
        } else {
            assert_eq!(open, 0);
            assert_eq!((outcome.generated, outcome.failed), (1, 0));
            for bytes in [images.front, images.top] {
                let png = bytes.expect("both views are stored");
                let image = image::load_from_memory(&png).expect("a stored picture decodes");
                assert_eq!((image.width(), image.height()), (8, 8));
            }
        }
    }
}

/// Every end of the router, a panic included, frees the producers.
#[test]
fn a_router_that_ends_or_dies_hands_its_views_back() {
    let (db, ids) = three_designs();
    let id = ids[0];
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    for dies in [false, true] {
        lane_run(&ctx, &[], (0, 0), |shared| {
            let hub = Hub::new();
            for (stream_id, item) in (0_u64..).zip(build_items(&[id])) {
                hub.book.register(stream_id, pending_view(shared, item));
            }
            hub.set_link(Link::Opening);
            let ui_weak = Weak::default();
            let end = RouterEnd {
                shared,
                hub: &hub,
                ui_weak: &ui_weak,
            };
            if dies {
                let died = panic::catch_unwind(AssertUnwindSafe(move || {
                    let _end = end;
                    panic!("the router died");
                }));
                assert!(died.is_err());
            } else {
                drop(end);
            }
            assert!(matches!(
                *hub.link.lock().unwrap_or_else(PoisonError::into_inner),
                Link::Unavailable
            ));
            assert_eq!(hub.book.in_stream(), 0);
            assert_eq!(shared.queue.returns_open(), 0);
            for view in build_items(&[id]) {
                let claimed = shared.queue.claim_local().expect("a view handed back");
                assert_eq!((claimed.entry_id, claimed.view), (view.entry_id, view.view));
            }
        });
    }
}

/// A panic while a design is resolved costs that design only, and its producer goes on.
#[test]
fn a_stream_producer_survives_a_design_that_panics() {
    let (db, ids) = three_designs();
    let second = ids[1];
    let hook = move |id: i64| assert!(id != second, "the resolve broke");
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_resolve: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let lost = AtomicU32::new(0);
    let ((), outcome) = lane_run(&ctx, &ids, (1, 0), |shared| {
        run_stream_lanes(
            shared,
            &LocalGpu::new(),
            &Weak::default(),
            1,
            &lost,
        );
    });
    assert_eq!((outcome.generated, outcome.failed), (2, 1));
    assert_eq!(lost.load(Ordering::Relaxed), 0);
}

/// The processor's work of the Stream pipeline shows as busy threads.
#[test]
fn a_producer_on_the_processor_counts_as_busy() {
    let (db, ids) = three_designs();
    let id = ids[0];
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let parts = LaneParts::new(&[id]);
    let progress = &parts.progress;
    let seen: Mutex<Vec<(u32, bool)>> = Mutex::new(Vec::new());
    let hook = || {
        let live = progress.lock().unwrap_or_else(PoisonError::into_inner);
        let figures = (live.local_active, live.card.is_some());
        drop(live);
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(figures);
    };
    let ctx = BatchContext {
        material_candidates: &candidates,
        on_trace: Some(&hook),
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    let shared = LaneShared {
        local_lane_total: 1,
        remote_lane_total: 0,
        pipeline: PreviewPipeline::Stream,
        ..parts.shared(&ctx)
    };
    run_stream_lanes(
        &shared,
        &LocalGpu::new(),
        &Weak::default(),
        1,
        &AtomicU32::new(0),
    );
    let taken = |seen: &Mutex<Vec<(u32, bool)>>| {
        std::mem::take(&mut *seen.lock().unwrap_or_else(PoisonError::into_inner))
    };
    assert_eq!(taken(&seen), [(1, false), (1, false)]);

    let front = build_items(&[id]).remove(0);
    let pending = pending_view(&shared, front);
    trace_pending(&shared, &Weak::default(), pending);
    assert_eq!(shared.queue.returns_open(), 0);
    assert_eq!(taken(&seen), [(1, false)]);
    let live = progress.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!((live.local_active, live.card), (0, None));
}

/// A view that is in the stream keeps the producers waiting, and each of its ends wakes them.
#[test]
fn a_producer_waits_for_the_views_of_the_stream_without_looking() {
    #[derive(Debug, Clone, Copy)]
    enum End {
        HandedBack,
        Finished,
        Cancelled,
    }

    let (db, ids) = three_designs();
    let id = ids[0];
    let candidates = quartz();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    for (end, drawn) in [(End::HandedBack, 1), (End::Finished, 0), (End::Cancelled, 0)] {
        let ((), outcome) = lane_run(&ctx, &[id], (1, 0), |shared| {
            let hub = Hub::new();
            hub.set_link(Link::Unavailable);
            let views: Vec<_> = std::iter::from_fn(|| shared.queue.claim_local()).collect();
            for (stream_id, item) in (0_u64..).zip(views) {
                hub.book.register(stream_id, pending_view(shared, item));
            }
            thread::scope(|scope| {
                let alive = AliveGuard::enter(&hub.producers_alive);
                let producer_hub = &hub;
                scope.spawn(move || {
                    run_producer(shared, producer_hub, &Weak::default(), alive);
                });
                while shared.queue.waits() == 0 {
                    thread::yield_now();
                }
                if matches!(end, End::HandedBack) {
                    requeue_leftovers(shared, &hub);
                } else {
                    if matches!(end, End::Cancelled) {
                        shared.cancel.store(true, Ordering::Relaxed);
                    }
                    drop(hub.book.retire(0));
                    drop(hub.book.retire(1));
                }
            });
            assert_eq!(shared.queue.returns_open(), 0, "{end:?}");
        });
        assert_eq!(outcome.generated, drawn, "{end:?}");
    }
}

/// No figure of the card outlives the stream.
#[test]
fn a_router_that_ends_takes_the_cards_figures_with_it() {
    with_shared(|shared| {
        set_card(
            shared.progress,
            Some(LocalLoad {
                active: 7,
                busy_percent: 93,
            }),
        );
        let hub = Hub::new();
        let ui_weak = Weak::default();
        drop(RouterEnd {
            shared,
            hub: &hub,
            ui_weak: &ui_weak,
        });
        let live = shared
            .progress
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        assert_eq!(live.card, None);
        assert!(!dialog_figures(&live, 4).0);
    });
}

/// The first sign of a lost device sets the hub's flag, so the loss is logged once, and ends
/// the link to the stream.
#[test]
fn a_lost_card_is_logged_once_and_ends_the_link() {
    with_shared(|shared| {
        let hub = Hub::new();
        assert!(!hub.card_lost.load(Ordering::Relaxed));
        for call in 1..=2 {
            mark_lost(shared, &hub);
            assert!(hub.card_lost.load(Ordering::Relaxed), "call {call}");
        }
        assert!(matches!(
            *hub.link.lock().unwrap_or_else(PoisonError::into_inner),
            Link::Unavailable
        ));
        assert!(hub.card_lost.swap(true, Ordering::Relaxed), "only the first call logs");
    });
}

/// The clock changes an open card only.
#[test]
fn a_lost_card_does_not_come_back_with_the_next_tick() {
    with_shared(|shared| {
        let load = |active, busy_percent| LocalLoad {
            active,
            busy_percent,
        };
        let read = || {
            let live = shared
                .progress
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            (live.card, live.prepared_waiting)
        };
        let hub = Hub::new();
        set_card(shared.progress, Some(LocalLoad::default()));
        note_card(shared.progress, load(7, 93), 2);
        assert_eq!(read(), (Some(load(7, 93)), 2));
        mark_lost(shared, &hub);
        mark_lost(shared, &hub);
        note_card(shared.progress, load(6, 90), 1);
        assert_eq!(read(), (None, 1));
        assert!(hub.card_lost.load(Ordering::Relaxed));
        assert!(matches!(
            *hub.link.lock().unwrap_or_else(PoisonError::into_inner),
            Link::Unavailable
        ));
    });
}
