use super::{CacheOp, CacheQueue};
use std::{sync::mpsc, time::Duration};

/// Long enough for a loaded machine, short enough that a hang fails the test.
const WAIT: Duration = Duration::from_secs(10);

/// While the worker is blocked in a limit, a burst of limits and a
/// Clear queues behind it. Obsolete limits (replaced while pending, or behind a newer one)
/// never run, the Clear keeps its place, and the final limit runs last. Without that, the queue started
/// one thread per limit, so every limit ran and the order was undefined.
#[test]
fn a_burst_of_limits_runs_only_the_newest_and_keeps_clear_in_order() {
    let (ran_tx, ran_rx) = mpsc::channel::<CacheOp>();
    let (gate_tx, gate_rx) = mpsc::channel::<()>();
    let (started_tx, started_rx) = mpsc::channel::<()>();
    let queue = CacheQueue::spawn(move |op| {
        if op == CacheOp::Limit(1) {
            let _ = started_tx.send(());
            let _ = gate_rx.recv();
        }
        let _ = ran_tx.send(op);
    });
    assert!(queue.submit(CacheOp::Limit(1)));
    started_rx.recv_timeout(WAIT).expect("the first limit runs");
    for op in [
        CacheOp::Limit(2),
        CacheOp::Limit(3),
        CacheOp::Clear,
        CacheOp::Limit(5),
        CacheOp::Limit(6),
    ] {
        assert!(queue.submit(op));
    }
    gate_tx.send(()).expect("the handler waits");
    let mut ran = Vec::new();
    for _ in 0..3 {
        ran.push(ran_rx.recv_timeout(WAIT).expect("an operation runs"));
    }
    drop(queue);
    // The worker ends with the queue: the channel closes with nothing else delivered.
    assert_eq!(
        ran_rx.recv_timeout(WAIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    assert_eq!(
        ran,
        [CacheOp::Limit(1), CacheOp::Clear, CacheOp::Limit(6)],
        "the stale limits 2, 3 and 5 are skipped, Clear stays between the limits"
    );
}

/// A queue whose thread is gone refuses work.
#[test]
fn a_closed_queue_refuses_operations() {
    let queue = CacheQueue::spawn(|_| {});
    queue.shared.lock().closed = true;
    assert!(!queue.submit(CacheOp::Clear));
}

#[test]
fn a_refused_queue_takes_nothing_and_a_panic_does_not_end_it() {
    let fault = crate::harness_support::refuse_next_thread("path-cache-maintenance");
    let refused = CacheQueue::spawn(|_| {});
    assert!(fault.reached());
    assert!(!refused.submit(CacheOp::Clear));

    let (ran_tx, ran_rx) = mpsc::channel::<CacheOp>();
    let queue = CacheQueue::spawn(move |op| {
        assert!(op != CacheOp::Clear, "this operation breaks");
        let _ = ran_tx.send(op);
    });
    assert!(queue.submit(CacheOp::Clear));
    assert!(queue.submit(CacheOp::Limit(3)));
    assert_eq!(ran_rx.recv_timeout(WAIT), Ok(CacheOp::Limit(3)));
}
