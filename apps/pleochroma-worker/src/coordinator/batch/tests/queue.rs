//! Tests of the central queue: rotation, requeueing and removal.

use super::{
    super::queue::{QueuedItem, SessionQueues},
    items,
};
use std::time::Instant;

fn ids(taken: &[QueuedItem]) -> Vec<u32> {
    taken.iter().map(|q| q.item.item_id).collect()
}

/// `(conn, item_id)` of the round-robin head.
fn head(queues: &SessionQueues) -> Option<(u64, u32)> {
    queues.head().map(|q| (q.conn, q.item.item_id))
}

#[test]
fn round_robin_alternates_between_connections() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[10, 11]), now);
    queues.push_batch(2, 1, items(&[20, 21]), now);
    let mut order = Vec::new();
    while let Some((conn, _)) = head(&queues) {
        let run = queues.take_run(conn, 1, 1);
        order.push(ids(&run)[0]);
        queues.advance(conn);
    }
    assert_eq!(order, [10, 20, 11, 21]);
    assert_eq!(queues.len(), 0);
}

/// When the served connection runs dry the turn goes to the connection after it, not
/// past it: with three connections of two pictures each, each has the same number of turns.
#[test]
fn a_connection_that_runs_dry_does_not_cost_the_next_one_its_turn() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[10, 11]), now);
    queues.push_batch(2, 1, items(&[20, 21]), now);
    queues.push_batch(3, 1, items(&[30, 31]), now);
    let mut order = Vec::new();
    while let Some((conn, _)) = head(&queues) {
        let run = queues.take_run(conn, 1, 1);
        order.push(ids(&run)[0]);
        queues.advance(conn);
    }
    assert_eq!(order, [10, 20, 30, 11, 21, 31]);
}

/// A served connection that left the rotation meanwhile leaves the cursor alone.
#[test]
fn advancing_for_a_connection_that_left_keeps_the_turn() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[10]), now);
    queues.push_batch(2, 1, items(&[20]), now);
    queues.push_batch(3, 1, items(&[30]), now);
    assert_eq!(ids(&queues.remove_conn(1)), [10]);
    assert_eq!(head(&queues), Some((2, 20)));
    queues.advance(1);
    assert_eq!(head(&queues), Some((2, 20)));
}

#[test]
fn a_requeued_item_goes_back_to_the_front_in_its_original_order() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[1, 2, 3, 4]), now);
    let taken = queues.take_run(1, 1, 2);
    assert_eq!(ids(&taken), [1, 2]);
    queues.requeue_front(1, taken);
    let all = queues.take_run(1, 1, 10);
    assert_eq!(ids(&all), [1, 2, 3, 4]);
}

#[test]
fn removing_a_batch_drops_only_its_items() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[1, 2]), now);
    queues.push_batch(1, 2, items(&[3]), now);
    queues.push_batch(2, 1, items(&[4]), now);
    let gone = queues.remove_batch(1, 1);
    assert_eq!(ids(&gone), [1, 2]);
    assert_eq!(queues.len(), 2);
    assert_eq!(head(&queues), Some((1, 3)));
    let other = queues.remove_conn(2);
    assert_eq!(ids(&other), [4]);
    assert_eq!(queues.len(), 1);
}

#[test]
fn an_empty_connection_is_skipped() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[1]), now);
    queues.push_batch(2, 1, items(&[2]), now);
    let taken = queues.take_run(1, 1, 1);
    assert_eq!(ids(&taken), [1]);
    assert_eq!(head(&queues), Some((2, 2)));
    queues.advance(1);
    assert_eq!(head(&queues), Some((2, 2)));
}

#[test]
fn a_new_connection_joins_the_rotation_at_the_end() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[1]), now);
    queues.push_batch(2, 1, items(&[2]), now);
    queues.advance(1);
    assert_eq!(head(&queues), Some((2, 2)));
    queues.push_batch(3, 1, items(&[3]), now);
    assert_eq!(head(&queues), Some((2, 2)));
    queues.advance(2);
    assert_eq!(head(&queues), Some((3, 3)));
    queues.advance(3);
    assert_eq!(head(&queues), Some((1, 1)));
}

#[test]
fn take_run_stops_at_the_end_of_the_batch() {
    let now = Instant::now();
    let mut queues = SessionQueues::new();
    queues.push_batch(1, 1, items(&[1, 2]), now);
    queues.push_batch(1, 2, items(&[3]), now);
    assert_eq!(ids(&queues.take_run(1, 1, 10)), [1, 2]);
    assert_eq!(ids(&queues.take_run(1, 1, 10)), [] as [u32; 0]);
    assert_eq!(ids(&queues.take_run(1, 2, 10)), [3]);
}
