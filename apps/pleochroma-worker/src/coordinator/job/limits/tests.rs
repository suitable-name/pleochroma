//! Memory budgets and per-viewer admission.

use super::*;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[test]
fn the_budget_refuses_past_its_cap_and_frees_on_drop() {
    let budget = MemoryBudget::new(100);
    let a = budget.try_reserve(60).unwrap();
    assert_eq!(budget.try_reserve(50).err(), Some(60));
    drop(a);
    assert_eq!(budget.in_use(), 0);
    assert!(budget.try_reserve(100).is_ok());
    assert_eq!(job_bytes(10, 10), 100 * 12 * FRAME_BUFFERS_PER_JOB);
}

#[test]
fn one_viewer_runs_one_job_at_a_time_in_arrival_order() {
    let queues = Arc::new(ViewerQueues::default());
    let viewer: Arc<str> = Arc::from("laptop");
    let other: Arc<str> = Arc::from("desktop");
    let first = queues.wait_turn(&viewer, || false).unwrap();
    // Another viewer is never blocked by this one.
    drop(queues.wait_turn(&other, || false).unwrap());

    let started = Arc::new(AtomicBool::new(false));
    // The waiter reports each look of its wait loop (`wait_turn` reads `cancelled` once
    // per wake-up while it is not at the front), so the assertion below runs only after
    // it has provably been queued behind `first` -- however late the thread was scheduled.
    // The release then wakes it with no further look.
    let (pass_tx, pass_rx) = std::sync::mpsc::channel();
    let waiter = {
        let (queues, viewer, started) = (
            Arc::clone(&queues),
            Arc::clone(&viewer),
            Arc::clone(&started),
        );
        crate::blocks::thread_start::spawn_named("test-turn-waiter", move || {
            let _turn = queues
                .wait_turn(&viewer, || {
                    let _ = pass_tx.send(());
                    false
                })
                .unwrap();
            started.store(true, Ordering::SeqCst);
        })
        .expect("the waiter starts")
    };
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the second job never looked while queued behind the first");
    assert!(!started.load(Ordering::SeqCst), "the second job must wait");
    assert_eq!(queues.queued("laptop"), 2);
    drop(first);
    waiter.join().unwrap();
    assert!(started.load(Ordering::SeqCst));
    assert_eq!(
        pass_rx.try_iter().count(),
        0,
        "the release woke the waiter, which took its turn with no further look"
    );
    assert_eq!(queues.queued("laptop"), 0);
}

/// A waiting job ends on `wake` after its cancel flag is raised, with one look before the
/// sleep and one after the wake-up, and leaves the queue.
#[test]
fn a_waiting_turn_ends_on_the_wake_after_a_cancel_and_not_before() {
    let queues = Arc::new(ViewerQueues::default());
    let viewer: Arc<str> = Arc::from("laptop");
    let _first = queues.wait_turn(&viewer, || false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (pass_tx, pass_rx) = std::sync::mpsc::channel();
    let waiter = {
        let (queues, viewer, cancel) = (
            Arc::clone(&queues),
            Arc::clone(&viewer),
            Arc::clone(&cancel),
        );
        crate::blocks::thread_start::spawn_named("test-turn-cancel", move || {
            queues
                .wait_turn(&viewer, || {
                    let _ = pass_tx.send(());
                    cancel.load(Ordering::SeqCst)
                })
                .is_none()
        })
        .expect("the waiter starts")
    };
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("it looks once");
    queues.wake();
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a wake-up is a look");
    assert!(pass_rx.try_recv().is_err(), "it went back to sleep");
    cancel.store(true, Ordering::SeqCst);
    queues.wake();
    assert!(waiter.join().unwrap(), "the cancel ended the wait");
    assert_eq!(
        queues.queued("laptop"),
        1,
        "the cancelled job left the queue"
    );
}

/// The same for a whole-image slot waiter.
#[test]
fn a_waiting_slot_ends_on_the_wake_after_a_cancel_and_not_before() {
    let queues = Arc::new(ViewerQueues::default());
    let viewer: Arc<str> = Arc::from("laptop");
    let _first = queues.wait_slot(&viewer, 1, || false).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let (pass_tx, pass_rx) = std::sync::mpsc::channel();
    let waiter = {
        let (queues, viewer, cancel) = (
            Arc::clone(&queues),
            Arc::clone(&viewer),
            Arc::clone(&cancel),
        );
        crate::blocks::thread_start::spawn_named("test-slot-cancel", move || {
            queues
                .wait_slot(&viewer, 1, || {
                    let _ = pass_tx.send(());
                    cancel.load(Ordering::SeqCst)
                })
                .is_none()
        })
        .expect("the waiter starts")
    };
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("it looks once");
    queues.wake();
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("a wake-up is a look");
    assert!(pass_rx.try_recv().is_err(), "it went back to sleep");
    cancel.store(true, Ordering::SeqCst);
    queues.wake();
    assert!(waiter.join().unwrap(), "the cancel ended the wait");
    assert_eq!(queues.slots_held("laptop"), 1);
}

/// The default `--max-job-memory-mib` (2 GiB) in bytes.
const DEFAULT_BUDGET: u64 = 2048 * 1024 * 1024;

#[test]
fn the_estimate_charges_every_lane_its_frame_buffers() {
    let (w, h) = (100, 10);
    let frame = 100 * 10 * 12;
    assert_eq!(lane_bytes(w, h, 1), frame * FRAME_BUFFERS_PER_LANE);
    assert_eq!(lane_bytes(w, h, 0), 0);
    // The admission figure includes the job's parked-chunk allowance: one frame
    // per lane plus one. The test is changed, not the code: the figure grew on purpose.
    assert_eq!(parked_bytes(w, h, 5), frame * 6);
    assert_eq!(
        job_estimate_bytes(w, h, 5, 7),
        frame * (FRAME_BUFFERS_PER_JOB + 5 * FRAME_BUFFERS_PER_LANE + 6) + 7
    );
    assert_eq!(contribution_bytes(w, h), frame);
    assert_eq!(hdr_bytes(1000, None), 1000);
    assert_eq!(hdr_bytes(1000, Some(10)), 1000 + 120);
}

#[test]
fn an_8k_job_on_ten_lanes_exceeds_the_default_budget_while_1080p_on_two_lanes_fits() {
    let budget = MemoryBudget::new(DEFAULT_BUDGET);
    let huge = job_estimate_bytes(7680, 4320, 10, 0);
    assert!(huge > DEFAULT_BUDGET, "{huge} bytes must not fit");
    assert!(budget.try_reserve(huge).is_err());

    let small = job_estimate_bytes(1920, 1080, 2, 0);
    assert!(small < DEFAULT_BUDGET, "{small} bytes must fit");
    assert!(budget.try_reserve(small).is_ok());
}

#[test]
fn a_cancelled_waiter_leaves_the_queue() {
    let queues = ViewerQueues::default();
    let viewer: Arc<str> = Arc::from("laptop");
    let _first = queues.wait_turn(&viewer, || false).unwrap();
    assert!(queues.wait_turn(&viewer, || true).is_none());
    assert_eq!(queues.queued("laptop"), 1);
}

/// `cap` whole-image jobs of one viewer run at once; the next one blocks until one of
/// them drops its slot, and another viewer's count is its own.
#[test]
fn wait_slot_admits_cap_jobs_and_blocks_the_next_until_one_drops() {
    let queues = Arc::new(ViewerQueues::default());
    let viewer: Arc<str> = Arc::from("laptop");
    let other: Arc<str> = Arc::from("desktop");
    let first = queues.wait_slot(&viewer, 2, || false).unwrap();
    let second = queues.wait_slot(&viewer, 2, || false).unwrap();
    assert_eq!(queues.slots_held("laptop"), 2);
    drop(queues.wait_slot(&other, 1, || false).unwrap());
    assert_eq!(
        queues.slots_held("desktop"),
        0,
        "a dropped slot is given back"
    );

    let started = Arc::new(AtomicBool::new(false));
    // As in the FIFO test: the waiter reports each look of its wait loop, so the
    // assertion below runs only after it has provably waited; the release then wakes it
    // with no further look.
    let (pass_tx, pass_rx) = std::sync::mpsc::channel();
    let waiter = {
        let (queues, viewer, started) = (
            Arc::clone(&queues),
            Arc::clone(&viewer),
            Arc::clone(&started),
        );
        crate::blocks::thread_start::spawn_named("test-slot-waiter", move || {
            let _slot = queues
                .wait_slot(&viewer, 2, || {
                    let _ = pass_tx.send(());
                    false
                })
                .unwrap();
            started.store(true, Ordering::SeqCst);
        })
        .expect("the waiter starts")
    };
    pass_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("the third job never looked while the viewer's slots were full");
    assert!(!started.load(Ordering::SeqCst), "the third job must wait");
    assert_eq!(queues.slots_held("laptop"), 2);
    drop(first);
    waiter.join().unwrap();
    assert!(started.load(Ordering::SeqCst));
    assert_eq!(
        pass_rx.try_iter().count(),
        0,
        "the release woke the waiter, which took its slot with no further look"
    );
    assert_eq!(queues.slots_held("laptop"), 1, "only `second` is left");
    drop(second);
    assert_eq!(queues.slots_held("laptop"), 0);
}

/// A cancelled waiter gives up without taking a slot; a cap of 0 still admits one job.
#[test]
fn a_cancelled_slot_waiter_takes_nothing_and_a_zero_cap_means_one() {
    let queues = ViewerQueues::default();
    let viewer: Arc<str> = Arc::from("laptop");
    let first = queues.wait_slot(&viewer, 0, || false).unwrap();
    assert!(queues.wait_slot(&viewer, 0, || true).is_none());
    assert_eq!(queues.slots_held("laptop"), 1);
    drop(first);
    assert_eq!(queues.slots_held("laptop"), 0);
}

/// Dropping an `Admission` gives back whatever it held, and the two kinds do not
/// count against each other.
#[test]
fn an_admission_releases_its_turn_or_slot_when_dropped() {
    let queues = ViewerQueues::default();
    let viewer: Arc<str> = Arc::from("laptop");
    let turn = Admission::turn(queues.wait_turn(&viewer, || false).unwrap());
    let slot = Admission::slot(queues.wait_slot(&viewer, 1, || false).unwrap());
    assert_eq!(
        (queues.queued("laptop"), queues.slots_held("laptop")),
        (1, 1)
    );
    drop(slot);
    assert_eq!(
        (queues.queued("laptop"), queues.slots_held("laptop")),
        (1, 0)
    );
    drop(turn);
    assert_eq!(
        (queues.queued("laptop"), queues.slots_held("laptop")),
        (0, 0)
    );
    drop(Admission::default());
}
