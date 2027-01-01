//! A fan-out request and a whole-image request wait for a joined connection in the one
//! first-come-first-served queue: whichever came first gets the connection when it
//! frees. The only worker is busy; the test frees it, and the order of arrival decides.

use super::{
    JobConfig,
    acquire::job_lanes,
    place::place_whole_image,
    plan::{JobPlan, WorkerPick},
    producer::Job,
    served::LanesRun,
    waiting::{WaitQueue, Waited},
    waiting_tests::{LONG, add_worker, join_within, looked, plain, take_any, waiter},
};
use crate::coordinator::{Coordinator, LivenessConfig, Registry};
use pleochroma_dispatch::{SampleRange, WorkerLane};
use pleochroma_net::messages::RequestIntent;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Instant,
};

/// A whole-image job on `coordinator`: one picture on one connection, no own lane, no
/// history in the rate book (so the placement takes the first idle connection).
fn whole_image_job(coordinator: &Arc<Coordinator>) -> Job {
    Job {
        coordinator: Arc::clone(coordinator),
        viewer: Arc::from("laptop"),
        rates: Arc::default(),
        scene: crate::test_support::tiny_scene(),
        range: SampleRange::new(0, 4).expect("a valid range"),
        intent: RequestIntent::Batch,
        plan: JobPlan {
            own: false,
            workers: WorkerPick::Fastest(1),
            fifo: false,
            whole_image: true,
            pool: JobConfig::default().batch,
        },
        asset: None,
        contribution: None,
        lanes_run: Arc::new(LanesRun::default()),
    }
}

/// Spins (yielding) until `queue` holds `len` waiting requests: the arrival the test orders.
fn until_waiting(queue: &WaitQueue, len: usize) {
    let deadline = Instant::now() + LONG;
    while queue.len() < len {
        assert!(Instant::now() < deadline, "{len} request(s) never waited");
        thread::yield_now();
    }
}

/// Fan-out request first, whole-image second: when the one connection frees, the fan-out
/// request gets it and the whole-image picture keeps waiting (a cancel then ends it).
/// Without the queue's turn check in `place_whole_image`'s checkout the picture could take
/// the connection ahead of the earlier request.
#[test]
fn a_fan_out_request_that_came_first_gets_the_connection_before_a_whole_image_one() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let busy = take_any(&registry).expect("the one connection is idle");
    let coordinator = Arc::new(Coordinator::new(
        Some(Arc::clone(&registry)),
        None,
        0,
        1 << 30,
    ));
    let never = AtomicBool::new(false);
    let cancel_picture = AtomicBool::new(false);
    let job = whole_image_job(&coordinator);
    thread::scope(|scope| {
        let (fan_out, seen) = waiter(scope, &coordinator.waiting, &registry, plain(), &never);
        looked(&seen, 1);
        let picture = scope.spawn(|| {
            let shared = job_lanes(&job);
            place_whole_image(&job, &|| cancel_picture.load(Ordering::Acquire), &shared)
                .map(|(_, lane)| lane)
        });
        until_waiting(&coordinator.waiting, 2);
        drop(busy);
        let both = (&[&never, &cancel_picture][..], &*registry);
        let waited = join_within(fan_out, both, "the fan-out request came first");
        let Waited::Got(connection) = waited else {
            panic!("the request that came first did not get the connection");
        };
        assert!(!picture.is_finished(), "the picture waits behind it");
        cancel_picture.store(true, Ordering::Release);
        registry.wake();
        assert!(
            join_within(picture, both, "the picture was cancelled").is_none(),
            "the picture never got a connection"
        );
        drop(connection);
    });
}

/// Whole-image request first, fan-out second: the picture gets the connection and the
/// fan-out request keeps waiting.
#[test]
fn a_whole_image_request_that_came_first_gets_the_connection_before_a_fan_out_one() {
    let registry = Registry::new(LivenessConfig::default());
    let _far = add_worker(&registry, false);
    let busy = take_any(&registry).expect("the one connection is idle");
    let coordinator = Arc::new(Coordinator::new(
        Some(Arc::clone(&registry)),
        None,
        0,
        1 << 30,
    ));
    let cancel_fan_out = AtomicBool::new(false);
    let never = AtomicBool::new(false);
    let job = whole_image_job(&coordinator);
    thread::scope(|scope| {
        let picture = scope.spawn(|| {
            let shared = job_lanes(&job);
            place_whole_image(&job, &|| never.load(Ordering::Acquire), &shared)
                .map(|(_, lane)| lane)
        });
        until_waiting(&coordinator.waiting, 1);
        let (fan_out, seen) = waiter(
            scope,
            &coordinator.waiting,
            &registry,
            plain(),
            &cancel_fan_out,
        );
        looked(&seen, 1);
        assert_eq!(coordinator.waiting.len(), 2, "both wait, the picture first");
        drop(busy);
        let both = (&[&never, &cancel_fan_out][..], &*registry);
        let lane = join_within(picture, both, "the picture came first")
            .expect("the request that came first got the connection");
        assert!(
            !fan_out.is_finished(),
            "the fan-out request waits behind it"
        );
        cancel_fan_out.store(true, Ordering::Release);
        registry.wake();
        assert!(matches!(
            join_within(fan_out, both, "the fan-out request was cancelled"),
            Waited::Cancelled
        ));
        drop::<Arc<dyn WorkerLane>>(lane);
    });
}
