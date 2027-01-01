//! Tests of the router's lane threads: a lane is booked before its thread runs, a thread that
//! ended without a report is reaped, a refused thread leaves nothing behind, and the manager
//! never dies silently.
//!
//! The router is built without its manager thread and driven by hand (`launch`, `reap`), so no
//! test depends on the timing of a pass.

mod capacity;

use super::{
    super::{
        lane::{LaneCommand, LaneEvent, LaneKind, LaneSink, LaneSpec, LaneThreads, PendingLane},
        manager::{Router, manager_loop_with},
        state::RouterState,
    },
    items,
};
use crate::{
    blocks::thread_start::{InlineThreads, RefusingThreads, SystemThreads, spawn_named},
    cli::ComputeMode,
    coordinator::{
        LaneKey, LaneTimeouts, LivenessConfig, OwnLaneSetup, OwnLaneSlot, Registry,
        job::{LoadBook, WorkerIdentity},
        lanes::fixtures::insert_batch_worker,
    },
    serve::{QueuedBatch, stream_hub::BatchSetup},
    test_support::{WAIT, server::wait_for},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::messages::{BatchRenderRequest, BatchReply};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};

fn worker(label: &str) -> LaneKey {
    LaneKey::Worker(WorkerIdentity::Fingerprint(
        crate::coordinator::test_fingerprint(label),
    ))
}

fn timeouts() -> LaneTimeouts {
    LaneTimeouts {
        first_event: Duration::from_secs(30),
        liveness: Duration::from_secs(8),
        cancel_wait: Duration::from_secs(10),
    }
}

/// A router with no machines and no manager thread, starting its threads through `threads`.
fn bare_router(threads: Arc<dyn LaneThreads>) -> Arc<Router> {
    Router::build(
        None,
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        threads,
    )
}

/// A lane of machine `key` whose thread runs `body`, which owns the lane's command channel.
fn pending(
    key: &LaneKey,
    body: impl FnOnce(mpsc::Receiver<LaneCommand>) + Send + 'static,
) -> PendingLane {
    let (cmd, commands) = mpsc::channel();
    PendingLane {
        key: key.clone(),
        spec: LaneSpec {
            kind: LaneKind::Remote,
            window: 8,
            max_pixels: 1_000_000,
            cmd: cmd.into(),
        },
        body: Box::new(move || body(commands)),
    }
}

/// Queues a batch of two pictures for a new viewer connection of `router`.
fn submit_two(router: &Router) {
    let (conn, _events) = router.open_session();
    router.submit(
        conn,
        QueuedBatch {
            request: BatchRenderRequest {
                request_id: 1,
                reply: BatchReply::FinalPng,
                items: items(&[1, 2]),
            },
            cancel: Arc::new(AtomicBool::new(false)),
        },
    );
}

fn has_lane(router: &Router, key: &LaneKey) -> bool {
    router.with_state(|state| state.has_lane(key))
}

fn queued(router: &Router) -> usize {
    router.with_state(|state| state.queued())
}

/// The lane is in the books before its thread runs, so the thread's very first event
/// (here a `Lost`, as when the worker closed the connection a moment before) is applied and
/// not dropped as an event of an unknown lane, and the machine can get a lane again. The thread
/// body runs inside the start call, so booking the lane after the start drops the event.
#[test]
fn a_lane_is_booked_before_its_thread_can_report() {
    let router = bare_router(Arc::new(InlineThreads));
    let key = worker("a");
    let (reported, done) = mpsc::channel();
    let (sink, who) = (Arc::clone(&router), key.clone());
    let lane = pending(&key, move |_commands| {
        sink.on_lane_event(
            &who,
            LaneEvent::Lost("the worker closed the connection".to_owned()),
        );
        reported.send(()).expect("the test waits for the report");
    });
    assert!(router.launch(lane));
    done.recv_timeout(WAIT).expect("the lane thread reports");
    assert!(
        !has_lane(&router, &key),
        "the early Lost was dropped and the dead lane stayed in the books"
    );
    assert!(router.launch(pending(&key, |_commands| {})));
    assert!(has_lane(&router, &key), "the machine gets a lane again");
    router.stop();
}

/// A lane thread that panics reports nothing; reaping it takes its lane out of the
/// books and puts what it held back in the queue. Fails when the manager pass does not reap.
#[test]
fn a_panicking_lane_thread_is_lost_when_reaped_and_its_items_are_placed_again() {
    let router = bare_router(Arc::new(SystemThreads));
    let key = worker("a");
    submit_two(&router);
    let lane = pending(&key, |commands| {
        let _held = commands;
        panic!("the lane thread breaks");
    });
    assert!(router.launch(lane));
    assert_eq!(queued(&router), 0, "the lane took both pictures");
    assert!(
        wait_for(WAIT, || {
            router.pass();
            !has_lane(&router, &key)
        }),
        "the lane of a panicked thread stayed in the books"
    );
    assert_eq!(queued(&router), 2, "the pictures wait for another lane");
    router.stop();
}

/// A thread the system refuses leaves no lane in the books and no picture on it; the
/// next try starts the lane.
#[test]
fn a_refused_lane_thread_leaves_no_lane_in_the_books_and_the_next_try_starts_it() {
    let router = bare_router(Arc::new(RefusingThreads::first(1)));
    let key = worker("a");
    submit_two(&router);
    assert!(!router.launch(pending(&key, |_commands| {})));
    assert!(
        !has_lane(&router, &key),
        "a lane without a thread is booked"
    );
    assert_eq!(queued(&router), 2, "the pictures went back to the queue");

    let (release, hold) = mpsc::channel::<()>();
    let lane = pending(&key, move |_commands| {
        let _ = hold.recv();
    });
    assert!(router.launch(lane));
    assert!(has_lane(&router, &key));
    assert_eq!(queued(&router), 0);
    release
        .send(())
        .expect("the lane thread waits for the signal");
    router.stop();
}

/// A refused thread of the own lane leaves the manager able to pass again: the pictures stay
/// queued and the next pass starts the lane.
#[test]
fn a_refused_own_lane_thread_leaves_the_queue_and_the_next_pass_starts_it() {
    let own = OwnLaneSetup {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 1,
        compute_mode: ComputeMode::OnlyCpu,
    };
    let router = Router::build(
        None,
        Some((
            Arc::new(OwnLaneSlot::new(Some(own))),
            Arc::new(BatchSetup::default()),
        )),
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(RefusingThreads::first(1)),
    );
    submit_two(&router);
    router.pass();
    assert!(
        !has_lane(&router, &LaneKey::Own),
        "an own lane without a thread is booked"
    );
    assert_eq!(queued(&router), 2, "the pictures stay queued");
    router.pass();
    assert!(has_lane(&router, &LaneKey::Own), "the next pass retries");
    assert_eq!(queued(&router), 0);
    router.stop();
}

/// A router whose manager thread the system refuses is an error, not a router that
/// can never serve.
#[test]
fn a_router_whose_manager_thread_is_refused_is_an_error() {
    let refused = Router::start(
        None,
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(RefusingThreads::always()),
    );
    let why = refused.err().expect("the refused manager is an error");
    assert!(why.contains("batch router thread did not start"), "{why}");

    let started = Router::start(
        None,
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(SystemThreads),
    )
    .expect("the system starts the manager");
    started.stop();
}

/// A pass that was requested before the manager goes to sleep ends the sleep at once,
/// however long the interval, and is answered. Fails when the wait does not check the pending
/// request first (the sleep lasts an hour) or when the request is not cleared.
#[test]
fn a_pending_pass_request_skips_the_manager_sleep() {
    let router = bare_router(Arc::new(SystemThreads));
    router.with_state(RouterState::request_pass);
    let (slept, done) = mpsc::channel();
    let sleeper = Arc::clone(&router);
    let thread = spawn_named("pause-test", move || {
        sleeper.pause_for(Duration::from_secs(3600));
        let _ = slept.send(());
    })
    .expect("the system starts the test thread");
    done.recv_timeout(WAIT)
        .expect("a pending request skips the sleep");
    thread.join().expect("the sleeper ends");
    assert!(!router.with_state(|state| state.pass_requested()));
    router.stop();
}

/// A batch submitted while the manager sleeps wakes it through the manager's
/// notification and its request is consumed once. Fails when `submit` does not notify (the
/// count stays, and the sleeper stays asleep), or the woken sleep leaves the request set. The
/// count tells the notification from a spurious wake.
#[test]
fn a_submit_wakes_the_sleeping_manager_through_its_notification() {
    let router = bare_router(Arc::new(SystemThreads));
    let (conn, _events) = router.open_session();
    let (asleep, enrolled) = mpsc::channel();
    let (slept, done) = mpsc::channel();
    let sleeper = Arc::clone(&router);
    let thread = spawn_named("pause-wake-test", move || {
        sleeper.pause_with(Duration::from_secs(3600), |wake, state, limit, waiting| {
            let mut told = Some(asleep);
            crate::blocks::lock::wait_timeout_while(wake, state, limit, |state| {
                let still = waiting(state);
                // Sent under the state mutex, so a submit that follows finds the sleeper
                // enrolled on the condition variable.
                if still && let Some(told) = told.take() {
                    let _ = told.send(());
                }
                still
            })
            .0
        });
        let _ = slept.send(());
    })
    .expect("the system starts the test thread");
    enrolled.recv_timeout(WAIT).expect("the manager sleeps");
    let before = router.notified();
    router.submit(
        conn,
        QueuedBatch {
            request: BatchRenderRequest {
                request_id: 1,
                reply: BatchReply::FinalPng,
                items: items(&[1]),
            },
            cancel: Arc::new(AtomicBool::new(false)),
        },
    );
    let notified = router.notified() - before;
    let woke = done.recv_timeout(WAIT);
    if woke.is_err() {
        // Ends the sleeper before the failure is reported.
        router.with_state(RouterState::request_pass);
        router.wake_manager();
    }
    thread.join().expect("the sleeper ends");
    woke.expect("the submit ends the sleep");
    assert_eq!(notified, 1, "submit notifies the manager");
    assert!(!router.with_state(|state| state.pass_requested()));
    // Consumed once: the next sleep finds nothing pending.
    router.pause_with(Duration::from_secs(1), |_, mut state, _, waiting| {
        assert!(waiting(&mut state), "no request is left");
        state
    });
    router.stop();
}

/// A submit or a stop made while the manager is not asleep is still pending when it
/// goes to sleep, so that sleep ends at once. Fails when `submit` or `stop` leaves no request
/// for the predicate.
#[test]
fn a_submit_or_a_stop_made_during_a_pass_ends_the_next_sleep() {
    let router = bare_router(Arc::new(SystemThreads));
    submit_two(&router);
    router.pause_with(Duration::from_secs(3600), |_, mut state, _, asleep| {
        assert!(!asleep(&mut state), "the submit is pending");
        state
    });
    router.stop();
    router.pause_with(Duration::from_secs(3600), |_, mut state, _, asleep| {
        assert!(!asleep(&mut state), "the stop is pending");
        state
    });
}

/// With no request the manager sleeps for exactly the interval it was given and is
/// ended by its time alone. The wait is replaced, so no time passes. Fails when the interval
/// is shortened on the way to the wait, or the predicate would not keep the sleeper asleep.
#[test]
fn an_unrequested_manager_sleep_lasts_its_interval() {
    let router = bare_router(Arc::new(SystemThreads));
    let interval = Duration::from_millis(1234);
    let mut waited = None;
    router.pause_with(interval, |_, mut state, limit, waiting| {
        waited = Some((limit, waiting(&mut state)));
        state
    });
    assert_eq!(waited, Some((interval, true)));
    router.stop();
}

/// An item event wakes nobody; the end of a lane does.
#[test]
fn only_an_event_that_ends_a_lane_asks_for_a_pass() {
    let router = bare_router(Arc::new(SystemThreads));
    let key = worker("a");
    let (release, hold) = mpsc::channel::<()>();
    assert!(router.launch(pending(&key, move |_commands| {
        let _ = hold.recv();
    })));
    router.with_state(RouterState::clear_pass_request);
    let before = router.notified();
    router.on_lane_event(
        &key,
        LaneEvent::Item(
            pleochroma_net::messages::StreamEvent::Progress(pleochroma_net::messages::Progress {
                request_id: 0,
                samples_done: 5,
                rows_done: 0,
            }),
            None,
        ),
    );
    assert!(!router.with_state(|state| state.pass_requested()));
    assert_eq!(router.notified(), before, "an item event notifies nobody");
    router.on_lane_event(&key, LaneEvent::Lost("gone".to_owned()));
    assert!(router.with_state(|state| state.pass_requested()));
    release
        .send(())
        .expect("the lane thread waits for the signal");
    router.stop();
}

/// A credit grant counts its connection until it is dropped; the share the next
/// connection gets is divided among the grants that are held.
#[test]
fn a_credit_grant_divides_the_credits_until_it_is_dropped() {
    let router = bare_router(Arc::new(SystemThreads));
    let first = router.grant_credits();
    assert_eq!(first.credits(), 10);
    let second = router.grant_credits();
    assert_eq!(second.credits(), 5);
    drop(second);
    let third = router.grant_credits();
    assert_eq!(third.credits(), 5, "the dropped grant is not counted");
    drop(third);
    drop(first);
    assert_eq!(router.grant_credits().credits(), 10);
    router.stop();
}

/// "too large" is judged against every machine that can take batches, not against the
/// lanes that happen to be open. The picture waits while the big machine is busy elsewhere.
#[test]
fn the_largest_picture_is_judged_against_every_machine_not_the_open_lanes() {
    let registry = Registry::new(LivenessConfig::default());
    let (_, mut big) = insert_batch_worker(&registry, Some("big"), (100_000, 4));
    let (_small, _small_far) = insert_batch_worker(&registry, Some("small"), (10_000, 4));
    let busy = Registry::checkout(&registry, |info| worker("big").is_worker(info))
        .expect("the big machine is idle and can be taken");
    let router = Router::build(
        Some(Arc::clone(&registry)),
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(SystemThreads),
    );
    let (conn, events) = router.open_session();
    router.submit(conn, capacity::large_batch());
    router.pass();
    assert!(
        has_lane(&router, &worker("small")),
        "the small machine got a lane"
    );
    assert!(
        !has_lane(&router, &worker("big")),
        "the big machine is busy and got none"
    );
    assert_eq!(queued(&router), 1);
    assert!(events.try_recv().is_err(), "the picture must not fail");
    drop(busy);
    router.pass();
    assert!(has_lane(&router, &worker("big")));
    assert_eq!(queued(&router), 0);
    capacity::finish_large(&mut big, &events);
    router.stop();
    assert!(events.try_recv().is_err(), "late viewer event");
}

/// A pass of the manager that panics is survived: the manager runs the next pass.
#[test]
fn the_manager_goes_on_after_a_pass_that_panics() {
    let router = bare_router(Arc::new(SystemThreads));
    let passes = AtomicU32::new(0);
    manager_loop_with(&Arc::downgrade(&router), |router| {
        assert!(
            passes.fetch_add(1, Ordering::SeqCst) != 0,
            "the first pass breaks"
        );
        router.stop();
    });
    assert_eq!(
        passes.load(Ordering::SeqCst),
        2,
        "the loop ended with the panic"
    );
}
