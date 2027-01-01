//! Tests of the first-come-first-served wait for a worker, the registry's change
//! counter and subscriptions, and the connection a retired lane gives back.
//! The workers are fakes: loopback connections that never speak, registered in a
//! plain registry. No test sleeps to order events; a waiter reports each pass of its wait
//! through a channel, so a test acts only once the waiter has provably looked and waited.

use super::{
    JobConfig,
    acquire::{acquire_lanes_of, job_lanes, yield_check},
    late::{LaneTable, LateLanes},
    limits::{JobParkedBudget, lane_bytes, parked_bytes},
    plan::{JobPlan, WorkerPick},
    producer::{ChunkTarget, Job, SinkLane, ended_lane},
    served::LanesRun,
    waiting::{Eligible, WaitQueue, Waited, wait_for_workers},
};
use crate::coordinator::{
    Coordinator, JobLanes, JoinedWorkerLane, LaneNeed, LaneTimeouts, LivenessConfig, Registry,
    WorkerHandle, WorkerInfo,
};
use pleochroma_dispatch::{PoolEvent, SampleRange, WorkerLane};
use pleochroma_net::messages::{Backend, PayloadEncoding, RenderCapability, RequestIntent};
use std::{
    cell::Cell,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

/// How long a test waits for something that must happen (never for something that must not).
pub(super) const LONG: Duration = Duration::from_secs(10);

/// Registers one fake idle worker (rendering HDR when `hdr`) in `registry`; the far end of
/// its connection is returned and must be kept alive.
pub(super) fn add_worker(registry: &Registry, hdr: bool) -> TcpStream {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind a loopback listener");
    let near = TcpStream::connect(listener.local_addr().expect("a bound address"))
        .expect("connect to the listener");
    let far = listener.accept().expect("accept the connection").0;
    registry.insert(
        WorkerInfo {
            worker_id: registry.allocate_id(),
            capability: RenderCapability {
                backend: Backend::Cpu { threads: 1 },
                max_pixels: 1 << 20,
                min_cadence_ms: 100,
                hdr,
            },
            peer: None,
            label: None,
            fingerprint: None,
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        },
        Box::new(near),
        None,
    );
    far
}

pub(super) fn plain() -> LaneNeed {
    LaneNeed::pixels(100)
}

pub(super) fn take_any(registry: &Arc<Registry>) -> Option<WorkerHandle> {
    Registry::checkout(registry, |_| true)
}

/// What a request needing `need` could take while it waits.
pub(super) fn eligible_for(need: LaneNeed) -> Eligible {
    Arc::new(move |worker: &WorkerInfo| need.accepts(worker))
}

/// A waiting request on its own thread. It sends `()` on `passes` at every look it takes,
/// right after it read its cancel flag, so the test knows it has joined the queue and waited;
/// a flag the test raises after it saw a look is read by the next look. It checks out only
/// through the filter of its turn.
pub(super) fn waiter<'scope>(
    scope: &'scope thread::Scope<'scope, '_>,
    queue: &'scope WaitQueue,
    registry: &'scope Arc<Registry>,
    need: LaneNeed,
    cancel: &'scope AtomicBool,
) -> (
    thread::ScopedJoinHandle<'scope, Waited<WorkerHandle>>,
    mpsc::Receiver<()>,
) {
    let (passes, seen) = mpsc::channel();
    let handle = scope.spawn(move || {
        wait_for_workers(
            queue,
            registry,
            &eligible_for(need),
            move || {
                let cancelled = cancel.load(Ordering::Acquire);
                let _ = passes.send(());
                cancelled
            },
            |mine| Registry::checkout(registry, mine),
        )
    });
    (handle, seen)
}

/// Joins the waiter `handle` within [`LONG`]. When it is still waiting by then, every
/// waiter of the test is ended through its flag in `cancels` and a wake-up before the test
/// fails with `what`: a waiter left asleep would keep the test's thread scope, and the whole
/// test run, from ever ending.
pub(super) fn join_within<T>(
    handle: thread::ScopedJoinHandle<'_, T>,
    (cancels, registry): (&[&AtomicBool], &Registry),
    what: &str,
) -> T {
    let deadline = Instant::now() + LONG;
    while !handle.is_finished() {
        if Instant::now() > deadline {
            for cancel in cancels {
                cancel.store(true, Ordering::Release);
            }
            registry.wake();
            panic!("{what}: the waiter did not end within {LONG:?}");
        }
        // A bound on the wait, not an ordering of events.
        thread::sleep(Duration::from_millis(1));
    }
    handle.join().expect("the waiter ends without a panic")
}

/// Blocks until the waiter behind `seen` has looked `times` times.
pub(super) fn looked(seen: &mpsc::Receiver<()>, times: usize) {
    for pass in 1..=times {
        seen.recv_timeout(LONG)
            .unwrap_or_else(|_| panic!("the waiter never reached look {pass}"));
    }
}

/// A request that finds the only connection in use waits, looks again whenever
/// the registry changes, and runs on the connection once it is free again; it does not fail.
/// (The viewer is heartbeated meanwhile by the emitter, whose heartbeat over a silent
/// producer `stream_emit::tests::liveness` pins.)
#[test]
fn a_request_that_finds_every_connection_busy_waits_and_then_runs() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let busy = take_any(&registry).expect("the one connection is idle");
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (waiting, seen) = waiter(scope, &queue, &registry, plain(), &cancel);
        // One look, then it sleeps until the registry changes.
        looked(&seen, 1);
        assert_eq!(queue.len(), 1, "the request waits in the queue");
        assert!(!waiting.is_finished(), "it did not fail");
        drop(busy);
        let waited = join_within(waiting, (&[&cancel], &registry), "the connection came back");
        assert!(
            matches!(waited, Waited::Got(_)),
            "it runs on the connection"
        );
    });
    assert_eq!(queue.len(), 0, "a request that runs leaves the queue");
}

/// With three requests waiting for one connection, they run in the order they
/// came, each when the connection comes back; a request never overtakes an earlier one.
#[test]
fn waiting_requests_are_served_first_come_first_served() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let busy = take_any(&registry).expect("the one connection is idle");
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        // Each request is started only after the one before it has joined the queue.
        let mut waiters = Vec::new();
        for want in 1..=3 {
            let (handle, seen) = waiter(scope, &queue, &registry, plain(), &cancel);
            looked(&seen, 1);
            assert_eq!(queue.len(), want);
            waiters.push((handle, seen));
        }
        drop(busy);
        for (turn, (handle, seen)) in waiters.into_iter().enumerate() {
            let what = format!("request {} waits for its turn", turn + 1);
            let Waited::Got(connection) = join_within(handle, (&[&cancel], &registry), &what)
            else {
                panic!("request {} did not get its turn", turn + 1);
            };
            assert_eq!(
                queue.len(),
                2 - turn,
                "the ones behind it are still waiting after request {}",
                turn + 1
            );
            // Nobody behind it got the connection in between: it is still checked out.
            assert!(registry.workers().iter().all(|(_, idle)| !idle));
            drop(seen);
            drop(connection);
        }
    });
}

/// A waiting request ends on its own cancel and gives its place up; the
/// connection it never got stays with whoever has it.
#[test]
fn a_waiting_request_ends_on_its_own_cancel_and_leaves_the_queue() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let _busy = take_any(&registry).expect("the one connection is idle");
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (waiting, seen) = waiter(scope, &queue, &registry, plain(), &cancel);
        looked(&seen, 1);
        // What the producer's cancel hook does after the emitter raised the flag. The wait
        // has no time limit of its own: only this wake-up can end it, so a waiter that
        // returned `Cancelled` was woken by it, not by a recheck.
        cancel.store(true, Ordering::Release);
        registry.wake();
        let waited = join_within(waiting, (&[&cancel], &registry), "the cancel woke it");
        assert!(matches!(waited, Waited::Cancelled), "it ends as cancelled");
        assert_eq!(
            seen.try_iter().count(),
            1,
            "one look after the wake-up, the last"
        );
    });
    assert_eq!(queue.len(), 0);
}

/// A waiting request does not poll. With nothing changing in the registry, it looks
/// once and sleeps; it does not look again until something wakes it (a flag set without a
/// wake-up goes unseen, which is exactly why the cancel hook calls the wake-up).
#[test]
fn a_waiting_request_does_not_look_again_until_something_wakes_it() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let _busy = take_any(&registry).expect("the one connection is idle");
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (waiting, seen) = waiter(scope, &queue, &registry, plain(), &cancel);
        looked(&seen, 1);
        // A wake-up is the only thing that makes it look: one wake-up, one look.
        registry.wake();
        looked(&seen, 1);
        cancel.store(true, Ordering::Release);
        registry.wake();
        assert!(matches!(
            join_within(waiting, (&[&cancel], &registry), "the cancel woke it"),
            Waited::Cancelled
        ));
        assert_eq!(
            seen.try_iter().count(),
            1,
            "the one look of the last wake-up"
        );
    });
}

/// When the last worker that could take the request leaves, the waiting request
/// ends at once with "no workers" (the producer answers `ALL_WORKERS_LOST`); a registry
/// change wakes it, it does not sit out a timeout.
#[test]
fn a_waiting_request_ends_when_the_last_worker_leaves() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let busy = take_any(&registry).expect("the one connection is idle");
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (waiting, seen) = waiter(scope, &queue, &registry, plain(), &cancel);
        looked(&seen, 1);
        busy.discard("test: the worker's stream broke");
        let waited = join_within(waiting, (&[&cancel], &registry), "the worker left");
        assert!(matches!(waited, Waited::NoWorkers), "it ends: no workers");
    });
    assert_eq!(registry.workers().len(), 0);
    assert_eq!(queue.len(), 0);
}

/// A request waits only for workers that could take it: with no registered worker that
/// accepts its need it fails at once instead of waiting.
#[test]
fn a_request_no_registered_worker_can_take_does_not_wait() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let needs_hdr = LaneNeed {
        pixels: 100,
        hdr: true,
    };
    let waited = wait_for_workers(
        &queue,
        &registry,
        &eligible_for(needs_hdr),
        || false,
        |mine| Registry::checkout(&registry, mine),
    );
    assert!(matches!(waited, Waited::NoWorkers), "it fails at once");
    assert!(
        take_any(&registry).is_some(),
        "the plain worker was not taken"
    );
    assert_eq!(queue.len(), 0, "and the request left the queue");
}

/// A request is not held up by an earlier one that needs something else: the earlier request
/// waits for a worker that renders HDR (busy), the later one takes the idle plain worker.
#[test]
fn a_request_behind_one_that_needs_something_else_is_not_held_up() {
    let registry = Registry::new(LivenessConfig::default());
    let _hdr_far = add_worker(&registry, true);
    let hdr_busy = Registry::checkout(&registry, |worker| worker.capability.hdr)
        .expect("the HDR worker is idle");
    let _plain_far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let hdr = LaneNeed {
            pixels: 100,
            hdr: true,
        };
        let (earlier, seen) = waiter(scope, &queue, &registry, hdr, &cancel);
        looked(&seen, 1);
        let later = wait_for_workers(
            &queue,
            &registry,
            &eligible_for(plain()),
            || false,
            |mine| Registry::checkout(&registry, mine),
        );
        let Waited::Got(taken) = later else {
            panic!("the later request runs");
        };
        assert!(!taken.info().capability.hdr, "on the plain worker");
        assert!(!earlier.is_finished(), "the HDR request still waits");
        cancel.store(true, Ordering::Release);
        drop(hdr_busy);
        let _ = join_within(
            earlier,
            (&[&cancel], &registry),
            "the HDR request was cancelled",
        );
    });
}

/// A running job's feed leaves a worker to a request that waits for it, and takes it again
/// once nobody waits: `wants` is what the feed asks.
#[test]
fn a_worker_a_waiting_request_could_use_is_left_to_it() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let info = registry.workers().remove(0).0;
    let queue = WaitQueue::default();
    assert!(!queue.wants(&info), "nobody waits");
    let place = queue.join(&registry, eligible_for(plain()));
    assert!(queue.wants(&info));
    let hdr = LaneNeed {
        pixels: 100,
        hdr: true,
    };
    drop(place);
    let other = queue.join(&registry, eligible_for(hdr));
    assert!(
        !queue.wants(&info),
        "a request that needs HDR cannot use it"
    );
    drop(other);
    assert!(!queue.wants(&info), "a place given up wants nothing");
}

/// Waiters on the registry's change counter are woken by a request leaving the queue: the
/// counter moves, so the next one in line looks again.
#[test]
fn leaving_the_queue_moves_the_registry_counter() {
    let registry = Registry::new(LivenessConfig::default());
    let queue = WaitQueue::default();
    let place = queue.join(&registry, eligible_for(plain()));
    let before = registry.generation();
    drop(place);
    assert!(registry.generation() > before);
}

/// A connection that comes back idle between a
/// later request's look and its checkout goes to the earlier request that could take it. The
/// later request's checkout finds the connection idle and leaves it; it looks again (the
/// check-in moved the registry counter) and goes on waiting, and the earlier request may
/// take it. A turn judged on the idle workers read before the checkout (none were idle, so
/// nobody earlier could use one) let the later request take it.
#[test]
fn a_connection_that_comes_back_during_a_later_requests_look_goes_to_the_earlier_one() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let queue = WaitQueue::default();
    let mut busy = Some(take_any(&registry).expect("the one connection is idle"));
    let earlier = queue.join(&registry, eligible_for(plain()));
    let looks = Cell::new(0_u32);
    let mut checkouts = 0_u32;
    let waited = wait_for_workers(
        &queue,
        &registry,
        &eligible_for(plain()),
        || {
            looks.set(looks.get() + 1);
            // The second look ends the later request: it has shown that it waits.
            looks.get() > 1
        },
        |mine| {
            checkouts += 1;
            // The connection comes back idle between the look and the checkout.
            drop(busy.take());
            Registry::checkout(&registry, mine)
        },
    );
    assert!(
        matches!(waited, Waited::Cancelled),
        "the later request did not take it"
    );
    assert_eq!(
        (looks.get(), checkouts),
        (2, 1),
        "one checkout, then a look after the check-in"
    );
    let (info, idle) = registry.workers().remove(0);
    assert!(idle, "the connection is still idle");
    assert!(earlier.may_take(&info), "it is the earlier request's turn");
    assert!(
        Registry::checkout(&registry, |worker| earlier.may_take(worker)).is_some(),
        "the earlier request takes it"
    );
}

/// A job never takes a worker it excluded (one that refused its HDR map),
/// and a request whose only worker it excluded does not wait for that worker: no registered
/// worker could take it, so it ends empty-handed at once (the producer then answers
/// `ALL_WORKERS_LOST`). A take by the bare need checked the excluded worker out.
#[test]
fn a_job_never_takes_or_waits_for_a_worker_it_excluded() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let job = job_over(&registry);
    let shared = job_lanes(&job);
    let (refuser, _idle) = registry.workers().remove(0);
    shared.exclude(refuser.worker_id);
    let lanes = acquire_lanes_of(&job, 4, &|| false, &shared);
    assert!(lanes.is_empty(), "the excluded worker is not taken");
    assert!(take_any(&registry).is_some(), "it is still idle");
    assert_eq!(
        job.coordinator.waiting.len(),
        0,
        "the request left the queue"
    );
}

/// The change counter moves for every registration, removal and connection that
/// comes back idle, a wait returns at once when it moved since the last look, and a wait on
/// an unchanged counter ends at its bound with the counter as it was.
#[test]
fn the_registry_counter_moves_for_registration_removal_and_check_in() {
    let registry = Registry::new(LivenessConfig::default());
    let start = registry.generation();
    assert_eq!(registry.wait_changed(start, Duration::ZERO), start);
    let _far = add_worker(&registry, false);
    let registered = registry.generation();
    assert!(registered > start, "registration");
    assert_eq!(
        registry.wait_changed(start, LONG),
        registered,
        "a counter that moved since the look ends the wait at once"
    );
    let handle = take_any(&registry).expect("idle");
    assert_eq!(registry.generation(), registered, "a check-out is no news");
    drop(handle);
    let idle_again = registry.generation();
    assert!(idle_again > registered, "a connection idle again");
    let handle = take_any(&registry).expect("idle");
    handle.discard("test: gone");
    assert!(registry.generation() > idle_again, "removal");
}

/// A capacity subscription leaves the registry when it is dropped, however many
/// there were, and a live one still hears the changes. The old registry kept the sender of
/// every connection and job until the next worker joined or left.
#[test]
fn a_dropped_subscription_leaves_the_registry() {
    let registry = Registry::new(LivenessConfig::default());
    let live = registry.subscribe();
    for _ in 0..100 {
        drop(registry.subscribe());
    }
    assert_eq!(registry.subscriber_count(), 1, "only the live one is left");
    let _far = add_worker(&registry, false);
    assert_eq!(
        live.recv_timeout(LONG)
            .expect("a change reaches it")
            .workers,
        1
    );
    drop(live);
    assert_eq!(registry.subscriber_count(), 0);
}

/// A chunk target that takes nothing.
pub(super) struct Nowhere;

impl ChunkTarget for Nowhere {
    fn add_chunk(
        &self,
        _done: u32,
        _sum: &[glam::Vec3],
        _lost: pleochroma_net::messages::LostLight,
    ) {
    }
}

/// A job over `registry` that takes every worker and starts with none.
pub(super) fn job_over(registry: &Arc<Registry>) -> Job {
    job_over_with(registry, 1 << 30)
}

/// [`job_over`] with a memory budget of `cap` bytes.
fn job_over_with(registry: &Arc<Registry>, cap: u64) -> Job {
    Job {
        coordinator: Arc::new(Coordinator::new(Some(Arc::clone(registry)), None, 0, cap)),
        viewer: Arc::from("laptop"),
        rates: Arc::default(),
        scene: crate::test_support::tiny_scene(),
        range: SampleRange::new(0, 4).expect("a valid range"),
        intent: RequestIntent::Batch,
        plan: JobPlan {
            own: false,
            workers: WorkerPick::All,
            fifo: true,
            whole_image: false,
            pool: JobConfig::default().batch,
        },
        asset: None,
        contribution: None,
        lanes_run: Arc::new(LanesRun::default()),
    }
}

/// A job's late-lane feed leaves nothing behind in the registry. The old feed
/// subscribed once per job (several a second for a live view) and the registry kept every
/// sender until the worker set changed.
#[test]
fn a_jobs_late_lane_feed_leaves_no_subscriber_in_the_registry() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let job = job_over(&registry);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    for _ in 0..50 {
        let target: Arc<dyn ChunkTarget> = Arc::new(Nowhere);
        let parked = Arc::new(JobParkedBudget::new(0));
        let feed = LateLanes::for_job(&job, &shared, &table, &mut Vec::new(), (target, parked));
        assert!(feed.is_some(), "a job over joined workers has a feed");
    }
    assert_eq!(registry.subscriber_count(), 0);
}

/// The late-lane feed of `job` over `(shared, table)` with `parked` as its allowance.
pub(super) fn feed_over<'a>(
    job: &'a Job,
    (shared, table): (&'a Arc<JobLanes>, &'a LaneTable),
    parked: &Arc<JobParkedBudget>,
) -> LateLanes<'a> {
    let target: Arc<dyn ChunkTarget> = Arc::new(Nowhere);
    LateLanes::for_job(
        job,
        shared,
        table,
        &mut Vec::new(),
        (target, Arc::clone(parked)),
    )
    .expect("a job over joined workers has a feed")
}

/// With no idle worker nothing is charged; with a worker but a
/// budget that refuses, the checked-out handle is dropped (the worker is idle again) and
/// nothing is charged; with room, the worker comes with exactly its frames and its frame of
/// the parked allowance, and both go back when the lane's frames are dropped.
#[test]
fn take_one_charges_only_for_a_worker_it_checked_out_and_only_when_it_fits() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let table = LaneTable::default();
    let parked = Arc::new(JobParkedBudget::new(0));
    let ctx = (&shared, &table);

    // No idle worker: nothing to reserve for.
    let roomy = job_over(&registry);
    let (width, height) = (roomy.scene.width, roomy.scene.height);
    let allowance = parked_bytes(width, height, 0);
    let busy = take_any(&registry).expect("the one connection is idle");
    let asked = roomy.coordinator.budget().reserve_attempts();
    assert!(feed_over(&roomy, ctx, &parked).take_one().is_none());
    assert_eq!(
        roomy.coordinator.budget().in_use(),
        0,
        "nobody idle: no charge"
    );
    assert_eq!(
        roomy.coordinator.budget().reserve_attempts(),
        asked,
        "nobody idle: the budget is not even asked, so nothing is charged and given back"
    );
    drop(busy);

    // A worker but a budget with no room: the handle is dropped, nothing is charged.
    let tight = job_over_with(&registry, 1);
    assert!(feed_over(&tight, ctx, &parked).take_one().is_none());
    assert_eq!(
        tight.coordinator.budget().in_use(),
        0,
        "a refused lane costs nothing"
    );
    assert_eq!(
        parked.allowance(),
        0,
        "and adds nothing to the parked allowance"
    );
    let back = take_any(&registry);
    assert!(back.is_some(), "the refused worker was checked back in");
    drop(back);

    // Both: the worker is out, charged its frames after the checkout.
    let (handle, frames) = feed_over(&roomy, ctx, &parked)
        .take_one()
        .expect("a worker and room");
    assert_eq!(
        roomy.coordinator.budget().in_use(),
        lane_bytes(width, height, 1) + allowance
    );
    assert_eq!(
        parked.allowance(),
        allowance,
        "the lane adds its frame to the allowance"
    );
    assert_eq!(parked.parked(), 0, "nothing is parked yet");
    assert!(
        take_any(&registry).is_none(),
        "the worker is held by the lane"
    );
    drop((handle, frames));
    assert_eq!(roomy.coordinator.budget().in_use(), 0);
    assert_eq!(
        parked.allowance(),
        0,
        "the allowance goes back with the lane"
    );
}

/// A lane asks to yield only while a request waits for a worker
/// like its own; the pool then ends it between chunks (`LaneYielded`, covered in the dispatch
/// crate's `yielding` tests), the producer gives the connection back on that event, and the
/// waiting request runs on it. The wrapper the pool really holds (`SinkLane`) forwards the
/// question.
#[test]
fn a_lane_yields_its_connection_to_a_waiting_request_at_the_chunk_end() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let coordinator = Arc::new(Coordinator::new(
        Some(Arc::clone(&registry)),
        None,
        0,
        1 << 30,
    ));
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let lane = Arc::new(
        JoinedWorkerLane::new(
            take_any(&registry).expect("idle"),
            Arc::clone(&registry),
            shared,
        )
        .with_yield_check(yield_check(&coordinator)),
    );
    let in_pool = SinkLane {
        inner: Arc::clone(&lane) as Arc<dyn WorkerLane>,
        target: Arc::new(Nowhere),
    };
    assert!(
        !in_pool.should_yield(),
        "nobody waits: the lane keeps its worker"
    );
    let table = LaneTable::default();
    table.keep_joined(0, Arc::clone(&lane));
    let cancel = AtomicBool::new(false);
    thread::scope(|scope| {
        let (waiting, seen) = waiter(scope, &coordinator.waiting, &registry, plain(), &cancel);
        looked(&seen, 1);
        assert!(
            in_pool.should_yield(),
            "a request waits for a worker like this one"
        );
        // The pool ends the lane at the chunk end and reports it; the producer's event
        // closure gives the connection back.
        let event = PoolEvent::LaneYielded {
            lane: 0,
            chunks: 1,
            samples: 10,
        };
        let ended = ended_lane(&event).expect("a yield ends a lane");
        assert!(table.release_connection(ended), "the connection goes back");
        let waited = join_within(waiting, (&[&cancel], &registry), "the lane yielded");
        assert!(
            matches!(waited, Waited::Got(_)),
            "the waiting request runs on it"
        );
    });
    assert!(
        !in_pool.should_yield(),
        "nobody waits any more: the lane would not yield again"
    );
}

/// A retired or ended lane gives its worker connection back at once, so another
/// request can use the worker for the rest of the run; ending it twice, or ending a lane
/// that holds none, gives nothing back the second time.
#[test]
fn an_ended_lane_gives_its_connection_back_to_the_registry() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
    let handle = take_any(&registry).expect("idle");
    let lane = Arc::new(JoinedWorkerLane::new(
        handle,
        Arc::clone(&registry),
        Arc::clone(&shared),
    ));
    let table = LaneTable::default();
    table.keep_joined(3, Arc::clone(&lane));
    assert!(
        registry.workers().iter().all(|(_, idle)| !idle),
        "the lane holds the worker"
    );
    assert!(!table.release_connection(4), "no lane there");
    assert!(table.release_connection(3), "its connection goes back");
    assert!(
        registry.workers().iter().all(|(_, idle)| *idle),
        "the worker is idle again while the pool still holds the lane"
    );
    assert!(!table.release_connection(3), "released once");
    assert!(!lane.release(), "a lane that holds none gives nothing back");
    assert!(take_any(&registry).is_some(), "another request can take it");
}
