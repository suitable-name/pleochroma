//! Tests for [`SampleCursor`], including the `requeue`/`claim_any` pile.

use super::SampleCursor;
use crate::SampleRange;
use std::{
    collections::HashSet,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

/// A valid test range.
pub(super) fn range(first_sample: u32, samples: u32) -> SampleRange {
    SampleRange::new(first_sample, samples).expect("a valid test range")
}

#[test]
fn claim_hands_out_the_full_range_in_one_call_when_it_all_fits() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(cursor.claim(1000), Some(range(0, 100)));
    assert_eq!(cursor.claim(1), None, "the budget is now exhausted");
}

#[test]
fn claim_never_exceeds_the_budget_even_when_a_smaller_amount_remains() {
    let cursor = SampleCursor::new(90, 100);
    assert_eq!(cursor.claim(30), Some(range(90, 10)));
    assert_eq!(cursor.claim(30), None);
}

#[test]
fn claim_starts_from_a_nonzero_offset() {
    // A cursor whose range starts past 0, as when earlier samples were already traced.
    let cursor = SampleCursor::new(500, 600);
    assert_eq!(cursor.claim(50), Some(range(500, 50)));
    assert_eq!(cursor.claim(50), Some(range(550, 50)));
    assert_eq!(cursor.claim(50), None);
}

#[test]
fn claim_of_zero_samples_is_always_none_and_never_advances_the_cursor() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(cursor.claim(0), None);
    // The cursor must still be at 0 -- a `claim(0)` must not have consumed budget.
    assert_eq!(cursor.claim(100), Some(range(0, 100)));
}

#[test]
fn the_local_claim_takes_a_returned_range_in_pieces_before_fresh_work() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(cursor.claim(50), Some(range(0, 50)));
    // The remote lane completed the first 40 samples of its claim.
    cursor.return_to_local(range(40, 10));
    // The retried range comes back before any fresh claim, in pieces of the wanted size.
    assert_eq!(cursor.claim_local_bounded(4), Some(range(40, 4)));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(44, 4)));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(48, 2)));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(50, 4)));
}

#[test]
fn returned_ranges_are_invisible_to_claim() {
    // The whole point of `return_to_local` is that a remote-failed range is never
    // re-offered to remote -- `claim` (the shared pool both engines draw from) must
    // never see it.
    let cursor = SampleCursor::new(10, 15);
    assert_eq!(cursor.claim(5), Some(range(10, 5)));
    cursor.return_to_local(range(10, 5));
    assert_eq!(cursor.claim(100), None);
    assert_eq!(cursor.claim_local_bounded(100), Some(range(10, 5)));
}

#[test]
fn a_returned_remainder_is_reclaimable_exactly_once() {
    let cursor = SampleCursor::new(190, 207);
    assert_eq!(cursor.claim(17), Some(range(190, 17)));
    // The remote lane completed ten samples, leaving only this remainder.
    cursor.return_to_local(range(200, 7));
    assert_eq!(cursor.claim_local_bounded(100), Some(range(200, 7)));
    // A second call must NOT see the same range again -- the first claim drained
    // the retry, and the shared pool has nothing left either.
    assert_eq!(cursor.claim_local_bounded(100), None);
    assert_eq!(cursor.claim(100), None);
}

/// an empty range given back is a bug of the caller; debug builds say so.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "an empty range was given back")]
fn an_empty_range_given_to_requeue_trips_the_debug_assert() {
    let cursor = SampleCursor::new(0, 10);
    assert_eq!(cursor.claim(10), Some(range(0, 10)));
    cursor.requeue(range(4, 0));
}

/// the same for the local pile, and for a range that was never handed out.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "never handed out")]
fn a_range_that_was_never_handed_out_trips_the_debug_assert() {
    let cursor = SampleCursor::new(0, 10);
    assert_eq!(cursor.claim(4), Some(range(0, 4)));
    cursor.return_to_local(range(2, 6));
}

#[test]
fn claim_local_bounded_splits_a_long_retried_range_into_want_sized_pieces() {
    let cursor = SampleCursor::new(100, 110);
    assert_eq!(cursor.claim(10), Some(range(100, 10)));
    cursor.return_to_local(range(100, 10));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(100, 4)));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(104, 4)));
    assert_eq!(cursor.claim_local_bounded(4), Some(range(108, 2)));
    assert_eq!(cursor.claim_local_bounded(4), None);
}

#[test]
fn claim_local_bounded_of_zero_touches_nothing() {
    let cursor = SampleCursor::new(0, 10);
    assert_eq!(cursor.claim(3), Some(range(0, 3)));
    cursor.return_to_local(range(0, 3));
    assert_eq!(cursor.claim_local_bounded(0), None);
    assert_eq!(cursor.claim_local_bounded(8), Some(range(0, 3)));
    assert_eq!(cursor.claim_local_bounded(8), Some(range(3, 7)));
}

/// splitting an entry that is not at the front of the pile (the front one starts
/// above the target) edits it in place: the pile keeps its order.
#[test]
fn a_split_of_a_pile_entry_that_is_not_at_the_front_keeps_the_order_of_the_pile() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(128), Some(range(0, 128)));
    cursor.set_end(64);
    cursor.return_to_local(range(96, 32));
    cursor.return_to_local(range(16, 32));
    cursor.return_to_local(range(60, 4));
    assert_eq!(cursor.claim_local_bounded(8), Some(range(16, 8)));
    cursor.set_end(128);
    assert_eq!(cursor.claim_local_bounded(100), Some(range(96, 32)));
    assert_eq!(cursor.claim_local_bounded(100), Some(range(24, 24)));
    assert_eq!(cursor.claim_local_bounded(100), Some(range(60, 4)));
    assert_eq!(cursor.claim_local_bounded(100), None);
}

#[test]
fn claim_any_drains_requeued_ranges_first_and_splits_them() {
    let cursor = SampleCursor::new(0, 20);
    assert_eq!(cursor.claim_any(8), Some(range(0, 8)));
    cursor.requeue(range(3, 5));
    assert_eq!(cursor.claim_any(2), Some(range(3, 2)));
    assert_eq!(cursor.claim_any(10), Some(range(5, 3)));
    assert_eq!(cursor.claim_any(10), Some(range(8, 10)));
    assert_eq!(cursor.claim_any(10), Some(range(18, 2)));
    assert!(cursor.fully_claimed());
    assert_eq!(cursor.claim_any(10), None);
}

/// the requeued pile hands out its lowest range first whatever the order the
/// ranges came back in, so the range at the merge frontier is always the next one.
#[test]
fn requeued_ranges_come_back_lowest_first() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(cursor.claim(100), Some(range(0, 100)));
    cursor.requeue(range(60, 10));
    cursor.requeue(range(10, 10));
    cursor.requeue(range(30, 10));
    assert_eq!(cursor.claim_any(100), Some(range(10, 10)));
    assert_eq!(cursor.claim_any(100), Some(range(30, 10)));
    assert_eq!(cursor.claim_any(100), Some(range(60, 10)));
    assert_eq!(cursor.claim_any(100), None);
}

/// `unclaimed` is the fresh remainder plus the requeued pile, below the target;
/// samples being traced are not in it.
#[test]
fn unclaimed_is_the_fresh_remainder_plus_the_requeued_pile() {
    let cursor = SampleCursor::new(0, 100);
    assert_eq!(cursor.unclaimed(), 100);
    assert_eq!(cursor.claim(30), Some(range(0, 30)));
    assert_eq!(cursor.unclaimed(), 70, "the claimed 30 are in flight");
    cursor.requeue(range(10, 5));
    assert_eq!(cursor.unclaimed(), 75);
    assert_eq!(cursor.claim_any(3), Some(range(10, 3)));
    assert_eq!(cursor.unclaimed(), 72, "a split leaves its tail counted");
    cursor.set_end(40);
    assert_eq!(
        cursor.unclaimed(),
        12,
        "10 fresh below the target plus the tail of 2"
    );
    cursor.set_end(12);
    assert_eq!(
        cursor.unclaimed(),
        0,
        "the tail starts at 13: above the target"
    );
}

#[test]
fn requeued_ranges_are_invisible_to_claim_and_the_local_claim() {
    let cursor = SampleCursor::new(40, 44);
    assert_eq!(cursor.claim(4), Some(range(40, 4)));
    cursor.requeue(range(40, 4));
    assert!(!cursor.fully_claimed());
    assert_eq!(cursor.claim(10), None);
    assert_eq!(cursor.claim_local_bounded(10), None);
    assert_eq!(cursor.claim_any(10), Some(range(40, 4)));
    assert!(cursor.fully_claimed());
}

/// The core correctness property: hammer `claim` from many threads at once, each
/// grabbing small, deliberately uneven chunks, and prove the union of everything
/// handed out is EXACTLY `[0, total)` -- no overlap, no gap, nothing over budget.
#[test]
fn concurrent_claims_never_overlap_never_gap_and_never_exceed_the_budget() {
    let total = 100_003u32; // deliberately not a round number or a multiple of any stride below
    let cursor = SampleCursor::new(0, total);
    let thread_count = 8;
    let strides = [17u32, 40, 101, 256, 33, 512, 7, 999];

    let claimed: Vec<Vec<(u32, u32)>> = thread::scope(|s| {
        let handles: Vec<_> = (0..thread_count)
            .map(|i| {
                let cursor = &cursor;
                let want = strides[i % strides.len()];
                s.spawn(move || {
                    let mut mine = Vec::new();
                    while let Some(range) = cursor.claim(want) {
                        mine.push((range.first_sample(), range.samples()));
                    }
                    mine
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });

    let mut all: Vec<(u32, u32)> = claimed.into_iter().flatten().collect();
    all.sort_unstable();
    assert_partition(&all, 0, total);
}

/// Same concurrent-hammering property, through `claim_local_bounded` instead of `claim`, with
/// every third claim of a thread "failing" after half of its range: the tail goes back with
/// `return_to_local` and is traced once by whichever thread drains the local pile. A tail
/// returned after another thread saw the cursor empty is picked up by the final drain (the
/// stop protocol of the desktop's local lane), so nothing is lost or traced twice.
#[test]
fn concurrent_claim_local_still_partitions_the_budget_exactly() {
    let total = 5_000u32;
    let cursor = SampleCursor::new(0, total);

    let mut claimed: Vec<Vec<(u32, u32)>> = thread::scope(|s| {
        let mut handles = Vec::new();
        for i in 0..4_u32 {
            let cursor = &cursor;
            let want = 30 + i * 11;
            handles.push(s.spawn(move || {
                let mut mine = Vec::new();
                let mut n = 0u32;
                while let Some(range) = cursor.claim_local_bounded(want) {
                    n += 1;
                    let (start, count) = (range.first_sample(), range.samples());
                    if n.is_multiple_of(3) && count > 1 {
                        let done = count / 2;
                        mine.push((start, done));
                        cursor.return_to_local(range.after_prefix(done));
                    } else {
                        mine.push((start, count));
                    }
                }
                mine
            }));
        }
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut last = Vec::new();
    while let Some(range) = cursor.claim_local_bounded(64) {
        last.push((range.first_sample(), range.samples()));
    }
    claimed.push(last);
    let mut all: Vec<(u32, u32)> = claimed.into_iter().flatten().collect();
    all.sort_unstable();
    assert_partition(&all, 0, total);
}

/// Concurrent `claim_any` callers that each requeue part of every claim they take (a
/// failing lane's remainder) still partition the budget exactly once overall.
#[test]
fn concurrent_claim_any_with_requeues_partitions_the_budget_exactly() {
    let total = 20_011u32;
    let cursor = SampleCursor::new(0, total);
    let claimed: Vec<Vec<(u32, u32)>> = thread::scope(|s| {
        let handles: Vec<_> = (0..6u32)
            .map(|i| {
                let cursor = &cursor;
                s.spawn(move || {
                    let mut mine = Vec::new();
                    let mut n = 0u32;
                    while let Some(claimed) = cursor.claim_any(13 + i * 7) {
                        n += 1;
                        let (start, count) = (claimed.first_sample(), claimed.samples());
                        // Every third claim "fails" after half of its range.
                        if n.is_multiple_of(3) && count > 1 {
                            let done = count / 2;
                            mine.push((start, done));
                            cursor.requeue(claimed.after_prefix(done));
                        } else {
                            mine.push((start, count));
                        }
                    }
                    mine
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all: Vec<(u32, u32)> = claimed.into_iter().flatten().collect();
    all.sort_unstable();
    assert_partition(&all, 0, total);
}

/// The `(first sample, samples)` pairs one thread traced.
type Claimed = Vec<(u32, u32)>;

/// A claim near the top of the index space saturates instead of wrapping: the last
/// samples are handed out once, whatever `want` is, and nothing follows them.
#[test]
fn a_claim_near_u32_max_saturates_and_never_wraps() {
    let cursor = SampleCursor::new(u32::MAX - 5, u32::MAX);
    assert_eq!(cursor.claim(100), Some(range(u32::MAX - 5, 5)));
    assert_eq!(cursor.claim(u32::MAX), None, "nothing wrapped around");
    assert!(cursor.shared_pool_exhausted());
    let last = SampleCursor::new(u32::MAX - 1, u32::MAX);
    assert_eq!(last.claim(u32::MAX), Some(range(u32::MAX - 1, 1)));
    assert_eq!(last.claim(1), None);
    let any = SampleCursor::new(u32::MAX - 3, u32::MAX);
    assert_eq!(any.claim_any(2), Some(range(u32::MAX - 3, 2)));
    assert_eq!(any.claim_any(u32::MAX), Some(range(u32::MAX - 1, 1)));
    assert_eq!(any.claim_any(1), None);
}

/// A pile entry that straddles `end` hands out only the part below it; the part above is
/// kept, not handed out and not counted, and comes out exactly once after `end` is raised.
#[test]
fn a_pile_entry_straddling_the_end_is_split_at_the_end_and_its_tail_kept() {
    let cursor = SampleCursor::new(0, 128);
    assert_eq!(cursor.claim(128), Some(range(0, 128)));
    cursor.requeue(range(60, 40));
    cursor.set_end(64);
    assert_eq!(cursor.unclaimed(), 4, "only the part below the end counts");
    assert_eq!(cursor.claim_any(100), Some(range(60, 4)));
    assert_eq!(
        cursor.claim_any(100),
        None,
        "the part above the end is not offered"
    );
    assert_eq!(cursor.unclaimed(), 0);
    assert!(cursor.fully_claimed());
    cursor.set_end(128);
    assert!(!cursor.fully_claimed());
    assert_eq!(cursor.claim_any(100), Some(range(64, 36)));
    assert_eq!(cursor.claim_any(100), None);
}

/// `end` reads back what `set_end` stored, and `shared_pool_exhausted` is about the fresh
/// pool only: it is `true` while a retry pile still holds work, and follows the end.
#[test]
fn end_and_shared_pool_exhausted_follow_the_target_and_ignore_the_piles() {
    let cursor = SampleCursor::new(0, 10);
    assert_eq!(cursor.end(), 10);
    assert!(!cursor.shared_pool_exhausted());
    assert_eq!(cursor.claim(10), Some(range(0, 10)));
    assert!(cursor.shared_pool_exhausted());
    cursor.requeue(range(2, 3));
    assert!(cursor.shared_pool_exhausted(), "the pile does not count");
    assert!(
        !cursor.fully_claimed(),
        "but the cursor is not fully claimed"
    );
    cursor.set_end(20);
    assert_eq!(cursor.end(), 20);
    assert!(!cursor.shared_pool_exhausted());
    cursor.set_end(10);
    assert!(cursor.shared_pool_exhausted());
    cursor.set_end(0);
    assert_eq!(cursor.end(), 0);
    assert!(cursor.shared_pool_exhausted());
}

/// Claims racing a lowered `end` follow the in-flight rule: a claim may still be handed a
/// range up to the end it read, but the claims never overlap, never leave a gap, never
/// pass the first end, and cover at least the final one. The reducer runs on its own
/// thread, so the interleavings differ from run to run; every one satisfies the property.
#[test]
fn set_end_racing_claim_never_overlaps_or_leaves_a_gap() {
    let first_end = 20_000u32;
    let final_end = 5_000u32;
    let cursor = SampleCursor::new(0, first_end);
    let claimed: Vec<Vec<(u32, u32)>> = thread::scope(|s| {
        let handles: Vec<_> = (0..4u32)
            .map(|i| {
                let cursor = &cursor;
                s.spawn(move || {
                    let mut mine = Vec::new();
                    while let Some(claimed) = cursor.claim(7 + i * 5) {
                        mine.push((claimed.first_sample(), claimed.samples()));
                    }
                    mine
                })
            })
            .collect();
        for end in [15_000, 10_000, 7_500, final_end] {
            cursor.set_end(end);
            thread::yield_now();
        }
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let mut all: Vec<(u32, u32)> = claimed.into_iter().flatten().collect();
    all.sort_unstable();
    let covered: u32 = all.iter().map(|&(_, samples)| samples).sum();
    assert!(
        (final_end..=first_end).contains(&covered),
        "covered {covered} samples, between the final end and the first one"
    );
    assert_partition(&all, 0, covered);
    assert_eq!(cursor.claim(1), None);
    assert!(cursor.shared_pool_exhausted());
}

/// The desktop model: one local lane drains `claim_local_bounded` while remote threads
/// claim chunks, fail them half way and `return_to_local` the tails. The stop protocol
/// (the "done" count is read before the claim) makes every tail returned before the last
/// remote raised it a tail the local lane claims: all samples are traced exactly once,
/// and a tail returned late is not lost behind an empty claim.
#[test]
fn the_local_lane_claims_every_tail_returned_before_the_done_flag_was_raised() {
    const REMOTES: u32 = 3;
    let total = 6_000u32;
    let cursor = SampleCursor::new(0, total);
    let finished = AtomicUsize::new(0);
    let everyone = usize::try_from(REMOTES).expect("a small count");
    let (mut all, local): (Vec<Claimed>, Claimed) = thread::scope(|s| {
        let handles: Vec<_> = (0..REMOTES)
            .map(|i| {
                let (cursor, finished) = (&cursor, &finished);
                s.spawn(move || {
                    let mut mine = Vec::new();
                    let mut n = 0u32;
                    while let Some(chunk) = cursor.claim(40 + i * 9) {
                        n += 1;
                        let (start, count) = (chunk.first_sample(), chunk.samples());
                        if n.is_multiple_of(2) && count > 1 {
                            let done = count / 2;
                            mine.push((start, done));
                            cursor.return_to_local(chunk.after_prefix(done));
                        } else {
                            mine.push((start, count));
                        }
                    }
                    // After the last `return_to_local` of this thread.
                    finished.fetch_add(1, Ordering::Release);
                    mine
                })
            })
            .collect();
        let mut local = Vec::new();
        loop {
            // The flag is read before the claim: an empty claim after a `true` read has
            // seen every returned range.
            let done = finished.load(Ordering::Acquire) == everyone;
            match cursor.claim_local_bounded(25) {
                Some(range) => local.push((range.first_sample(), range.samples())),
                None if done => break,
                None => thread::yield_now(),
            }
        }
        let remote = handles.into_iter().map(|h| h.join().unwrap()).collect();
        (remote, local)
    });
    all.push(local);
    let mut all: Vec<(u32, u32)> = all.into_iter().flatten().collect();
    all.sort_unstable();
    assert_partition(&all, 0, total);
}

/// Asserts `sorted` (sorted by start) tiles `[start, end)` exactly: adjacent, non-empty,
/// no overlap, no gap, and every index seen exactly once.
fn assert_partition(sorted: &[(u32, u32)], start: u32, end: u32) {
    let mut pos = start;
    for (s, c) in sorted {
        assert_eq!(*s, pos, "gap or overlap at {s} (expected {pos})");
        assert!(*c > 0, "a claimed range must never be empty");
        pos += *c;
    }
    assert_eq!(
        pos, end,
        "the ranges must cover the whole budget exactly once"
    );
    let mut seen = HashSet::new();
    for (s, c) in sorted {
        for idx in *s..(*s + *c) {
            assert!(seen.insert(idx), "sample index {idx} was claimed twice");
        }
    }
}
