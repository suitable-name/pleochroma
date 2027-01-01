//! The hand-off queues of the Stream pipeline are bounded and a
//! blocked push is always released: by a worker, by the cancel flag, by the queue closing or by
//! the last worker of its pool going away.

use super::*;
use glam::Vec3;
use std::thread;

fn peak_cpu(queue: &PostQueue<u32>) -> usize {
    queue.lock().peak_cpu
}

fn waiters(queue: &PostQueue<u32>) -> usize {
    queue.lock().waiters
}

/// A full CPU queue holds the next push back until a worker pops, so the queue never holds more
/// than its bound however fast the producers are.
#[test]
fn a_full_cpu_queue_holds_a_push_back_until_a_worker_pops() {
    let queue = PostQueue::<u32>::with_limits(usize::MAX, 2);
    let cancel = AtomicBool::new(false);
    let _worker = queue.consumer(Consumer::Cpu);
    assert!(queue.push_cpu(1, &cancel).is_none());
    assert!(queue.push_cpu(2, &cancel).is_none());
    thread::scope(|scope| {
        let pusher = scope.spawn(|| queue.push_cpu(3, &cancel));
        // The third push either waits for room (the fixed behaviour) or has gone in already.
        while waiters(&queue) == 0 && queue.waiting() == 2 {
            thread::yield_now();
        }
        assert_eq!(peak_cpu(&queue), 2, "no more than the bound ever waited");
        assert_eq!(queue.next_cpu(), Some(1));
        let back = pusher
            .join()
            .expect("the push goes through once room is made");
        assert!(back.is_none(), "the picture was queued, not handed back");
    });
    assert_eq!(queue.next_cpu(), Some(2));
    assert_eq!(queue.next_cpu(), Some(3));
    assert_eq!(peak_cpu(&queue), 2);
}

/// Cancellation releases a blocked push: the batch can end although no worker pops.
#[test]
fn cancellation_releases_a_blocked_push() {
    let queue = PostQueue::<u32>::with_limits(usize::MAX, 1);
    let cancel = AtomicBool::new(false);
    let _worker = queue.consumer(Consumer::Cpu);
    assert!(queue.push_cpu(1, &cancel).is_none());
    thread::scope(|scope| {
        let pusher = scope.spawn(|| queue.push_cpu(2, &cancel));
        while waiters(&queue) == 0 && queue.waiting() == 1 {
            thread::yield_now();
        }
        cancel.store(true, Ordering::Relaxed);
        let back = pusher.join().expect("the cancelled push is released");
        assert!(back.is_none());
    });
    assert_eq!(queue.waiting(), 2, "the cancelled item is queued, not lost");
}

/// The encode queue is bounded by bytes: a second result waits while the first fills the limit,
/// and a result bigger than the whole limit is still admitted when it is alone.
#[test]
fn the_encode_queue_is_bounded_by_bytes_and_admits_a_lone_oversized_result() {
    let accum = |pixels: usize| vec![Vec3::ZERO; pixels];
    let one_result = 4 * size_of::<Vec3>();
    let queue = PostQueue::<u32>::with_limits(one_result, usize::MAX);
    let cancel = AtomicBool::new(false);
    let _worker = queue.consumer(Consumer::Encode);
    assert!(queue.push_encode(1, accum(8), &cancel).is_none());
    assert_eq!(queue.waiting(), 1, "alone, it is admitted above the limit");
    queue.close();
    let (item, _) = queue.next_encode().expect("the result is there");
    assert_eq!(item, 1);

    let queue = PostQueue::<u32>::with_limits(one_result, usize::MAX);
    let _worker = queue.consumer(Consumer::Encode);
    assert!(queue.push_encode(1, accum(4), &cancel).is_none());
    thread::scope(|scope| {
        let pusher = scope.spawn(|| queue.push_encode(2, accum(4), &cancel));
        while waiters(&queue) == 0 && queue.waiting() == 1 {
            thread::yield_now();
        }
        assert_eq!(
            queue.waiting(),
            1,
            "the second result waits for the encoder"
        );
        assert!(queue.next_encode().is_some());
        let back = pusher
            .join()
            .expect("the push goes through once room is made");
        assert!(back.is_none());
    });
    assert_eq!(queue.waiting(), 1);
}

/// A push blocked on a full queue wakes and gets its picture back when the last worker of its
/// pool is gone (a panic in the save), instead of waiting for good.
#[test]
fn a_blocked_push_returns_when_every_consumer_is_gone() {
    let queue = PostQueue::<u32>::with_limits(usize::MAX, 1);
    let cancel = AtomicBool::new(false);
    let worker = queue.consumer(Consumer::Cpu);
    assert!(queue.push_cpu(1, &cancel).is_none());
    thread::scope(|scope| {
        let pusher = scope.spawn(|| queue.push_cpu(2, &cancel));
        while waiters(&queue) == 0 && queue.waiting() == 1 {
            thread::yield_now();
        }
        drop(worker);
        let back = pusher.join().expect("the push is released");
        assert_eq!(
            back,
            Some(2),
            "the picture comes back to be finished by the caller"
        );
    });
    assert_eq!(queue.waiting(), 1, "the handed-back picture is not queued");
}

/// The same for the encode pool, and a push into a closed queue is refused without waiting.
#[test]
fn an_encode_push_is_refused_when_its_pool_is_gone_or_the_queue_is_closed() {
    let cancel = AtomicBool::new(false);
    let queue = PostQueue::<u32>::with_limits(usize::MAX, usize::MAX);
    drop(queue.consumer(Consumer::Encode));
    let back = queue.push_encode(5, vec![Vec3::ZERO; 2], &cancel);
    assert_eq!(back.map(|(item, _)| item), Some(5));
    assert_eq!(queue.waiting(), 0);

    let queue = PostQueue::<u32>::default();
    queue.close();
    assert_eq!(queue.push_cpu(6, &cancel), Some(6));
}

/// Only the workers that hold a guard are counted: a queue with none of a kind hands the
/// picture back.
#[test]
fn a_queue_without_a_worker_hands_the_picture_back() {
    let queue = PostQueue::<u32>::default();
    let cancel = AtomicBool::new(false);
    let encode = |item| {
        queue
            .push_encode(item, vec![Vec3::ZERO; 2], &cancel)
            .map(|(item, _)| item)
    };
    assert_eq!(queue.push_cpu(1, &cancel), Some(1));
    assert_eq!(encode(1), Some(1));

    let first = queue.consumer(Consumer::Cpu);
    assert_eq!(queue.push_cpu(2, &cancel), None);
    assert_eq!(encode(2), Some(2));

    let second = queue.consumer(Consumer::Cpu);
    drop(second);
    assert_eq!(queue.push_cpu(3, &cancel), None);
    drop(first);
    assert_eq!(queue.push_cpu(4, &cancel), Some(4));
}

/// A queue closed by its guard (an unwind, a thread that failed to start) lets the workers leave.
#[test]
fn the_guard_closes_the_queue_so_the_workers_leave() {
    let queue = PostQueue::<u32>::default();
    {
        let _guard = CloseOnDrop(&queue);
    }
    assert!(queue.next_encode().is_none());
    assert!(queue.next_cpu().is_none());
}
