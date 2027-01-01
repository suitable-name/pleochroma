//! The waits of the local lanes: what ends one, what needs none, and who is counted as able to
//! hand work back.

use super::*;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    thread,
};

/// Yields until a lane has begun to wait `waits` times. The count and the wait stand under one
/// lock, so an event after this returns meets a waiting lane.
fn wait_until<T>(queue: &WorkQueue<T>, waits: u32) {
    while queue.waits() < waits {
        thread::yield_now();
    }
}

#[test]
fn a_waiting_lane_wakes_for_a_returned_design_and_for_the_last_dispatcher() {
    let queue = WorkQueue::<u32>::new([]);
    let cancel = AtomicBool::new(false);
    let first = queue.may_return();
    let second = queue.may_return();
    let served = thread::scope(|scope| {
        let lane = scope.spawn(|| {
            std::iter::from_fn(|| queue.next_local(&cancel)).collect::<Vec<_>>()
        });
        wait_until(&queue, 1);
        queue.return_to_local(7);
        wait_until(&queue, 2);
        queue.return_to_shared_front(vec![8]);
        wait_until(&queue, 3);
        drop(first);
        queue.return_to_local(9);
        wait_until(&queue, 4);
        drop(second);
        lane.join().expect("the lane ends")
    });
    assert_eq!(served, [7, 8, 9]);
}

#[test]
fn a_lane_ends_or_goes_on_without_waiting() {
    // (retry pile, shared pool, guards, cancel, answers, what is left)
    type Row = (
        &'static [u32],
        &'static [u32],
        usize,
        bool,
        &'static [Option<u32>],
        &'static [u32],
    );
    let rows: [Row; 3] = [
        (&[5], &[1], 0, false, &[Some(5), Some(1), None], &[]),
        (&[], &[], 0, false, &[None], &[]),
        (&[5], &[1], 1, true, &[None], &[5, 1]),
    ];
    for (retry, shared, guards, cancelled, answers, left) in rows {
        let queue = WorkQueue::new(shared.iter().copied());
        for &item in retry {
            queue.return_to_local(item);
        }
        let living: Vec<_> = (0..guards).map(|_| queue.may_return()).collect();
        let cancel = AtomicBool::new(cancelled);
        for &answer in answers {
            assert_eq!(queue.next_local(&cancel), answer, "{retry:?} {shared:?} {guards}");
        }
        let rest: Vec<u32> = std::iter::from_fn(|| queue.claim_local()).collect();
        assert_eq!(rest, left, "{retry:?} {shared:?} {guards}");
        assert_eq!(queue.waits(), 0, "{retry:?} {shared:?} {guards}");
        drop(living);
    }
}

#[test]
fn a_whole_design_is_waited_for_like_a_single_item() {
    let same = |a: &(i32, char), b: &(i32, char)| a.0 == b.0;
    let idle = AtomicBool::new(false);

    let queue = WorkQueue::new([(1, 'f'), (1, 't'), (2, 'f')]);
    assert_eq!(
        queue.next_local_design(&idle, same),
        Some(vec![(1, 'f'), (1, 't')])
    );
    assert_eq!(queue.next_local_design(&idle, same), Some(vec![(2, 'f')]));
    assert_eq!(queue.next_local_design(&idle, same), None);

    let queue = WorkQueue::<(i32, char)>::new([]);
    let guard = queue.may_return();
    let served = thread::scope(|scope| {
        let lane = scope.spawn(|| {
            std::iter::from_fn(|| queue.next_local_design(&idle, same)).collect::<Vec<_>>()
        });
        wait_until(&queue, 1);
        queue.return_to_shared_front(vec![(3, 'f'), (3, 't')]);
        wait_until(&queue, 2);
        drop(guard);
        lane.join().expect("the lane ends")
    });
    assert_eq!(served, [vec![(3, 'f'), (3, 't')]]);

    let queue = WorkQueue::new([(4, 'f')]);
    let cancel = AtomicBool::new(true);
    assert_eq!(queue.next_local_design(&cancel, same), None);
}

#[test]
fn work_may_come_back_until_the_last_guard_drops() {
    let queue = WorkQueue::<u32>::new([]);
    assert_eq!(queue.returns_open(), 0, "no guard");

    let first = queue.may_return();
    let second = queue.may_return();
    let third = queue.may_return();
    assert_eq!(queue.returns_open(), 3);
    drop(first);
    assert_eq!(queue.returns_open(), 2);
    drop(second);
    assert_eq!(queue.returns_open(), 1);
    drop(third);
    assert_eq!(queue.returns_open(), 0);

    thread::scope(|scope| {
        for _ in 0..8 {
            let guard = queue.may_return();
            scope.spawn(move || {
                let _guard = guard;
                thread::yield_now();
            });
        }
    });
    assert_eq!(queue.returns_open(), 0, "eight threads");

    let ended = catch_unwind(AssertUnwindSafe(|| {
        let _guard = queue.may_return();
        panic!("the dispatcher died");
    }));
    assert!(ended.is_err());
    assert_eq!(queue.returns_open(), 0, "a panic counts out");

    drop(queue.may_return());
    assert_eq!(queue.returns_open(), 0, "a refused start counts out");
}

/// Four dispatchers drain one queue, handing every third item back for the local lane: every
/// item is served exactly once. The dispatchers hand nothing back before the local lane has
/// waited once, so the first return reaches a lane that is already waiting.
#[test]
fn the_local_lane_outlives_every_requeue_of_several_dispatchers() {
    const ITEMS: u32 = 600;
    let queue = WorkQueue::new(0..ITEMS);
    let cancel = AtomicBool::new(false);
    let remote_served = Mutex::new(Vec::new());
    let local_served = Mutex::new(Vec::new());
    let guards: Vec<_> = (0..4).map(|_| queue.may_return()).collect();
    thread::scope(|scope| {
        for guard in guards {
            let (queue, remote_served) = (&queue, &remote_served);
            scope.spawn(move || {
                let _guard = guard;
                while let Some(item) = queue.claim_shared() {
                    if item % 3 == 0 {
                        wait_until(queue, 1);
                        queue.return_to_local(item);
                    } else {
                        remote_served.lock().unwrap().push(item);
                    }
                }
            });
        }
        scope.spawn(|| {
            while let Some(item) = queue.next_local(&cancel) {
                local_served.lock().unwrap().push(item);
            }
        });
    });
    let mut served = remote_served.into_inner().unwrap();
    served.extend(local_served.into_inner().unwrap());
    served.sort_unstable();
    assert_eq!(served, (0..ITEMS).collect::<Vec<_>>());
}
