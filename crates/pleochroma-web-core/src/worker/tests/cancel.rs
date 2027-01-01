//! Cancellation of running Worker jobs: the cancel watch, the cancel URL and the cancel marks.

use super::*;

/// A browser that refuses the synchronous request must not end every search at its first
/// look: the sweep runs on, and a `Cancel` that reaches the Worker still stops it.
#[test]
fn a_sweep_whose_probe_is_unavailable_runs_on_until_a_cancel_message_names_it() {
    use crate::solve::TiltParams;
    let mut handler = init(WorkerRole::Solve);
    let now = Cell::new(0.0);
    let clock = || {
        now.set(now.get() + 150.0);
        now.get()
    };
    assert_eq!(
        handler.handle(
            ToWorker::WatchCancel {
                job_id: 1,
                url: "blob:tilt".to_string()
            },
            &clock
        ),
        None
    );
    let mark = Arc::clone(&handler.cancel_mark);
    let emitted = Cell::new(0);
    let asked = Cell::new(0);
    let probe = |_: &str| {
        asked.set(asked.get() + 1);
        CancelProbe::Unavailable
    };
    // A `Cancel` for job 1 reaches the Worker while the third report is being posted.
    let emit = |_: FromWorker| {
        emitted.set(emitted.get() + 1);
        if emitted.get() == 3 {
            mark.fetch_max(2, Ordering::Relaxed);
        }
    };
    let reply = handler.handle_probed(
        ToWorker::Solve {
            job_id: 1,
            design_toml: String::new(),
            request: SolveRequest::Tilt {
                params: TiltParams::from_scene(&spec(None)),
            },
        },
        &clock,
        &emit,
        &probe,
    );
    let Some(FromWorker::SolveResult { response, .. }) = reply else {
        panic!("expected the sweep's result, got {reply:?}");
    };
    assert_eq!(*response, SolveResponse::Cancelled);
    assert_eq!(
        asked.get(),
        1,
        "an unavailable probe is asked once, then retired"
    );
    assert!(
        emitted.get() >= 3,
        "the sweep ran past the unavailable probe, not stopped by it"
    );
}

/// A cancel that arrives while jobs are queued skips every job up to its id; the mark only
/// grows, so an older cancel never lowers it.
#[test]
fn cancel_messages_raise_a_mark_that_only_grows() {
    let mut handler = init(WorkerRole::Solve);
    let clock = ticking_clock();
    assert_eq!(handler.cancel_mark.load(Ordering::Relaxed), 0);
    assert_eq!(handler.handle(ToWorker::Cancel { job_id: 4 }, &clock), None);
    assert_eq!(handler.cancel_mark.load(Ordering::Relaxed), 5);
    assert_eq!(handler.handle(ToWorker::Cancel { job_id: 2 }, &clock), None);
    assert_eq!(
        handler.cancel_mark.load(Ordering::Relaxed),
        5,
        "an older cancel never lowers it"
    );
    assert_eq!(
        handler.handle(ToWorker::Cancel { job_id: u64::MAX }, &clock),
        None
    );
    assert_eq!(handler.cancel_mark.load(Ordering::Relaxed), u64::MAX);
}

/// A chunk traced in row groups stops at the first look that finds its URL revoked,
/// answers `ChunkAborted`, and a watch serves one chunk only.
#[test]
fn a_chunk_whose_cancel_url_is_revoked_is_aborted_and_the_watch_serves_one_chunk() {
    const SPP: u32 = 90;
    assert!(
        crate::render::slice_count(24, SPP) >= 2,
        "the chunk must span several row groups for this test to look between them"
    );
    let mut handler = init(WorkerRole::Render);
    let now = Cell::new(0.0);
    // Every reading is 150 ms later: the first look between row groups is due.
    let clock = || {
        now.set(now.get() + 150.0);
        now.get()
    };
    assert_eq!(
        handler.handle(
            ToWorker::SetScene {
                scene_id: 1,
                spec: spec(None)
            },
            &clock
        ),
        None
    );
    let chunk = |spp| ToWorker::TraceChunk {
        scene_id: 1,
        first_pixel: 0,
        stride: 1,
        sample_offset: 0,
        spp,
    };
    let watch = || ToWorker::WatchCancel {
        job_id: 1,
        url: "blob:chunk".to_string(),
    };
    let asked = Cell::new(0);
    let probe_with = |answer: CancelProbe| {
        let asked = &asked;
        move |url: &str| {
            assert_eq!(url, "blob:chunk");
            asked.set(asked.get() + 1);
            answer
        }
    };

    // Revoked: aborted at the first look, before any tracing.
    assert_eq!(
        handler.handle_probed(watch(), &clock, &|_| {}, &probe_with(CancelProbe::Revoked)),
        None
    );
    assert_eq!(
        handler.handle_probed(
            chunk(SPP),
            &clock,
            &|_| {},
            &probe_with(CancelProbe::Revoked)
        ),
        Some(FromWorker::ChunkAborted {
            scene_id: 1,
            first_pixel: 0,
            sample_offset: 0
        })
    );
    assert_eq!(asked.get(), 1);
    assert_eq!(handler.cancel_watch, None, "the watch is used up");

    // Live: traced in full, the same bits as an unwatched trace.
    assert_eq!(
        handler.handle_probed(watch(), &clock, &|_| {}, &probe_with(CancelProbe::Live)),
        None
    );
    let Some(FromWorker::ChunkResult { sums, .. }) =
        handler.handle_probed(chunk(SPP), &clock, &|_| {}, &probe_with(CancelProbe::Live))
    else {
        panic!("expected a chunk result");
    };
    assert!(asked.get() >= 2, "the live URL was looked at");
    let scene = OwnedScene::build(&spec(None), None).expect("builds");
    let direct =
        handle_trace_chunk(&scene, scene.plane_soa(), 0, 1, 0, SPP).expect("a valid frame");
    let bits =
        |sums: &[[f32; 3]]| -> Vec<u32> { sums.iter().flatten().map(|v| v.to_bits()).collect() };
    let direct: Vec<[f32; 3]> = direct.into_iter().map(<[f32; 3]>::from).collect();
    assert_eq!(bits(&sums), bits(&direct));

    // No watch now: the next chunk is not asked about anything.
    let before = asked.get();
    assert!(matches!(
        handler.handle_probed(chunk(1), &clock, &|_| {}, &probe_with(CancelProbe::Revoked)),
        Some(FromWorker::ChunkResult { .. })
    ));
    assert_eq!(asked.get(), before);
}

#[test]
fn a_tilt_sweep_streams_progress_and_stops_when_its_cancel_url_is_revoked() {
    use crate::solve::TiltParams;
    let mut handler = init(WorkerRole::Solve);
    // Every clock reading is 150 ms later, so every progress hook may probe and report.
    let now = Cell::new(0.0);
    let clock = || {
        now.set(now.get() + 150.0);
        now.get()
    };
    assert_eq!(
        handler.handle(
            ToWorker::WatchCancel {
                job_id: 1,
                url: "blob:tilt".to_string()
            },
            &clock
        ),
        None
    );
    let emitted = std::cell::RefCell::new(Vec::new());
    let asked = Cell::new(0);
    let probe = |url: &str| {
        assert_eq!(url, "blob:tilt");
        asked.set(asked.get() + 1);
        if asked.get() >= 4 {
            CancelProbe::Revoked
        } else {
            CancelProbe::Live
        }
    };
    let reply = handler.handle_probed(
        ToWorker::Solve {
            job_id: 1,
            design_toml: String::new(),
            request: SolveRequest::Tilt {
                params: TiltParams::from_scene(&spec(None)),
            },
        },
        &clock,
        &|message| emitted.borrow_mut().push(message),
        &probe,
    );
    let Some(FromWorker::SolveResult {
        job_id: 1,
        response,
        ..
    }) = reply
    else {
        panic!("expected the sweep's result, got {reply:?}");
    };
    assert_eq!(*response, SolveResponse::Cancelled);
    assert_eq!(
        asked.get(),
        4,
        "the sweep stops at the first look that says so"
    );
    let emitted = emitted.into_inner();
    assert!(emitted.len() >= 2, "{emitted:?}");
    match &emitted[0] {
        FromWorker::Progress {
            job_id: 1,
            message,
            fraction: Some(fraction),
        } => {
            assert!(message.starts_with("Tilt sweep: axis 1 of 4"), "{message}");
            assert!(*fraction < 0.01);
        }
        other => panic!("expected progress, got {other:?}"),
    }
}
