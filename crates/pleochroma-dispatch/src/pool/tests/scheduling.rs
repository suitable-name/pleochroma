//! Scheduling decisions of an epoch: the progress rule of the merge frontier wait, tail
//! sizing from the unclaimed count and the share of the lanes that are still going.
//!
//! These run against a bare [`Epoch`](super::epoch::Epoch), so every assertion is about a
//! decision, never about timing.

use super::{
    fake::{FnLane, span},
    resilience::with_epoch_of,
    *,
};
use crate::ChunkResult;
use epoch::Wake;
use std::{sync::atomic::Ordering, time::Instant};

/// Waits until a lane thread has gone to sleep inside the epoch's scheduler, at most 30 s.
/// A lane that sleeps there holds nothing, so what the test does next cannot overtake it.
fn until_a_lane_sleeps(epoch: &epoch::Epoch<'_>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while epoch.sched.sleeps() == 0 && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(epoch.sched.sleeps() > 0, "no lane ever waited for work");
}

/// A one-second policy: a lane at `r` samples/s gets chunks of `r` samples.
fn one_second() -> ChunkPolicy {
    ChunkPolicy {
        target: Duration::from_secs(1),
        min_samples: 1,
        max_samples: 100_000,
        calibration_samples: 1,
    }
}

/// A lane slot whose lane is never asked to trace.
fn slot(rate: RateModel) -> Arc<LaneSlot> {
    let lane = FnLane::new("idle", |_, _, _| ChunkResult::failed("not used".to_owned()));
    Arc::new(LaneSlot::new(Arc::new(lane), rate))
}

/// Runs `test` against a bare epoch over `[0, target)` with the given lane slots, all on
/// the roster.
fn with_slots<R>(
    target: u32,
    slots: &[Arc<LaneSlot>],
    test: impl FnOnce(&epoch::Epoch<'_>) -> R,
) -> R {
    let config = config(one_second());
    with_epoch_of(
        target,
        &config,
        slots.to_vec(),
        slots.len(),
        &|_: PoolEvent| {},
        test,
    )
}

/// The waiting rule of `claim`: with nothing left to claim but a chunk in flight, an idle
/// lane waits instead of giving up, and when the chunk ends short it takes over the tail.
/// A `claim` that answered `None` while a chunk was in flight would end the lane here.
#[test]
fn an_idle_lane_waits_while_a_chunk_is_in_flight_and_takes_over_its_tail() {
    with_slots(10, &[], |epoch| {
        let in_flight = epoch.claim(10).expect("work is left");
        let taken = std::thread::scope(|scope| {
            let idle = scope.spawn(|| epoch.claim(10).map(|claim| claim.range()));
            until_a_lane_sleeps(epoch);
            in_flight.settle(4);
            idle.join().expect("the idle lane does not panic")
        });
        assert_eq!(
            taken,
            Some(span(4, 6)),
            "the tail of the chunk that ended short"
        );
    });
}

/// The same idle lane, but the chunk in flight ends complete: nothing can come back, so
/// the lane stops (`None`) instead of waiting for ever.
#[test]
fn an_idle_lane_stops_when_the_chunk_in_flight_ends_complete() {
    with_slots(10, &[], |epoch| {
        let in_flight = epoch.claim(10).expect("work is left");
        let taken = std::thread::scope(|scope| {
            let idle = scope.spawn(|| epoch.claim(10).map(|claim| claim.range()));
            until_a_lane_sleeps(epoch);
            in_flight.settle(10);
            idle.join().expect("the idle lane does not panic")
        });
        assert_eq!(taken, None);
    });
}

/// A cancel while a lane waits for work ends the wait (within one poll interval).
#[test]
fn a_cancel_while_a_lane_waits_for_work_ends_the_wait() {
    with_slots(10, &[], |epoch| {
        let in_flight = epoch.claim(10).expect("work is left");
        let taken = std::thread::scope(|scope| {
            let idle = scope.spawn(|| epoch.claim(10).map(|claim| claim.range()));
            until_a_lane_sleeps(epoch);
            epoch.cancel.cancel();
            idle.join().expect("the idle lane does not panic")
        });
        assert_eq!(taken, None);
        drop(in_flight);
    });
}

/// the lane that holds the highest refused chunk, with nobody tracing and work
/// claimable (the frontier range was handed back), gives its chunk up. Before, the lane
/// kept waiting for a frontier that nobody was going to trace.
#[test]
fn the_highest_waiting_lane_gives_its_chunk_up_when_nobody_traces() {
    with_slots(20, &[], |epoch| {
        let frontier = epoch.claim(10).expect("work is left");
        let held = epoch.claim(10).expect("work is left");
        assert_eq!(held.range(), span(10, 10));
        drop(frontier); // The frontier range goes back to the cursor.
        assert_eq!(epoch.wait_for_frontier(0, 10), Wake::GiveUp);
        drop(held);
    });
}

/// The highest waiter takes the missing frontier while the lower waiter keeps its work.
/// Losing the replacement claim must return only the frontier, with no duplicate handback.
#[test]
fn the_replacement_claim_owns_the_frontier_and_preserves_the_lower_waiter() {
    with_slots(30, &[], |epoch| {
        let frontier = epoch.claim(10).expect("frontier");
        let lower = epoch.claim(10).expect("lower");
        let highest = epoch.claim(10).expect("highest");
        drop(frontier);
        let replacement = highest.exchange(10).expect("a retry is available");
        assert_eq!(replacement.range(), span(0, 10));
        assert_eq!(epoch.wait_for_frontier(0, 10), Wake::Retry);
        drop(replacement);
        // Inspect the retry pile directly so a missing return fails without waiting.
        assert_eq!(epoch.cursor.claim_any(10), Some(span(0, 10)));
        assert_eq!(epoch.cursor.claim_any(10), Some(span(20, 10)));
        assert_eq!(lower.range(), span(10, 10));
        assert!(epoch.cursor.fully_claimed());
    });
}

/// while another lane still traces, the waiting lane keeps its chunk (the tracing
/// lane may be about to deliver the frontier range).
#[test]
fn a_waiting_lane_keeps_its_chunk_while_another_lane_traces() {
    with_slots(40, &[], |epoch| {
        let tracing = epoch.claim(10).expect("work is left");
        let held = epoch.claim(10).expect("work is left");
        assert_eq!(
            epoch.wait_for_frontier(0, held.range().first_sample()),
            Wake::Retry
        );
        drop((tracing, held));
    });
}

/// with everything claimed there is nothing to trace instead, so the lane keeps
/// waiting (and re-offers its chunk) rather than giving it up for nothing.
#[test]
fn a_waiting_lane_keeps_its_chunk_when_nothing_is_claimable() {
    with_slots(20, &[], |epoch| {
        let first = epoch.claim(10).expect("work is left");
        let held = epoch.claim(10).expect("work is left");
        assert_eq!(epoch.wait_for_frontier(0, 10), Wake::Retry);
        drop((first, held));
    });
}

/// A frontier that moved since the refusal ends the wait at once, and a cancel ends it as
/// `Cancelled`.
#[test]
fn the_wait_ends_when_the_frontier_moves_or_the_run_is_cancelled() {
    with_slots(20, &[], |epoch| {
        epoch
            .merger
            .add(0, 10, vec![Vec3::ZERO])
            .expect("the first chunk merges");
        assert_eq!(epoch.wait_for_frontier(0, 10), Wake::Retry);
        epoch.cancel.cancel();
        assert_eq!(epoch.wait_for_frontier(10, 10), Wake::Cancelled);
    });
}

/// the tail is sized from what is still unclaimed, not from the run's target minus
/// what is merged. With 960 of 1000 samples claimed (in flight, so theirs already), one
/// lane's chunk is at most the 40 left, not its full 100.
#[test]
fn the_tail_is_sized_from_the_unclaimed_samples() {
    let only = slot(RateModel::calibrated(100.0));
    with_slots(1000, std::slice::from_ref(&only), |epoch| {
        assert_eq!(epoch.want(&only.rate), 100, "plenty left: a full chunk");
        let held = epoch.cursor.claim_any(960).expect("work is left");
        assert_eq!(held.samples(), 960);
        let tail = epoch.want(&only.rate);
        assert_eq!(
            tail, 40,
            "one calibrated lane takes exactly the 40 unclaimed samples, got {tail}"
        );
    });
}

/// a lane that left no longer takes a share of what is left. Two equal lanes split
/// the last 40 samples; once one has left, the other takes them all.
#[test]
fn a_lane_that_left_takes_no_share_of_the_tail() {
    let stays = slot(RateModel::calibrated(100.0));
    let leaves = slot(RateModel::calibrated(100.0));
    with_slots(1000, &[Arc::clone(&stays), Arc::clone(&leaves)], |epoch| {
        epoch.cursor.claim_any(960).expect("work is left");
        assert_eq!(epoch.want(&stays.rate), 20, "two equal lanes split 40");
        leaves.left.store(true, Ordering::Relaxed);
        assert_eq!(
            epoch.want(&stays.rate),
            40,
            "the share grows to all 40 when a lane leaves"
        );
    });
}

/// Waits until the feeder has gone to sleep in the run-over signal, at most 30 s.
fn until_the_feeder_sleeps(epoch: &epoch::Epoch<'_>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while epoch.roster.over().sleeps() == 0 && Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(epoch.roster.over().sleeps() > 0, "the feeder never waited");
}

/// Runs `test` against a bare epoch over `[0, 20)` with one lane on the roster and every
/// sample claimed in two chunks of 10, handed to `test`.
fn with_everything_claimed(
    test: impl FnOnce(&epoch::Epoch<'_>, epoch::Claim<'_>, epoch::Claim<'_>),
) {
    let config = config(ChunkPolicy::fixed(4));
    with_epoch_of(20, &config, Vec::new(), 1, &|_: PoolEvent| {}, |epoch| {
        let first = epoch.claim(10).expect("work is left");
        let second = epoch.claim(10).expect("work is left");
        assert!(!epoch.wants_lanes(), "everything is claimed");
        test(epoch, first, second);
    });
}

/// a feeder blocked while everything is claimed (no timeout, no poll) wakes when a
/// range goes back to the cursor, and not when a chunk ends complete.
#[test]
fn a_blocked_feeder_wakes_when_a_range_is_requeued_and_not_before() {
    with_everything_claimed(|epoch, first, second| {
        let woke = AtomicBool::new(false);
        let wanted = std::thread::scope(|scope| {
            let feeder = scope.spawn(|| {
                let wanted = epoch.wait_until_lanes_wanted();
                woke.store(true, Ordering::SeqCst);
                wanted
            });
            until_the_feeder_sleeps(epoch);
            first.settle(10); // Complete: nothing goes back, nobody is woken.
            assert!(!woke.load(Ordering::SeqCst), "a complete chunk woke it");
            assert_eq!(
                epoch.roster.over().sleeps(),
                1,
                "it never woke and slept again"
            );
            second.settle(4); // Ended short: six samples go back.
            feeder.join().expect("the feeder does not panic")
        });
        assert!(wanted, "the requeued samples want a lane");
        assert_eq!(epoch.cursor.unclaimed(), 6);
    });
}

/// the end of the run wakes a blocked feeder, which then wants no lane.
#[test]
fn a_blocked_feeder_wakes_when_the_run_is_over() {
    with_everything_claimed(|epoch, first, second| {
        let wanted = std::thread::scope(|scope| {
            let feeder = scope.spawn(|| epoch.wait_until_lanes_wanted());
            until_the_feeder_sleeps(epoch);
            epoch.roster.leave(); // The last lane: the roster closes, the run is over.
            feeder.join().expect("the feeder does not panic")
        });
        assert!(!wanted);
        drop((first, second));
    });
}

/// The one question the feed asks: a lane is wanted while samples are unclaimed, turns
/// false when the cursor is empty (or the run is cancelled) and true again when a range
/// goes back to it.
#[test]
fn wants_lanes_turns_false_when_the_cursor_is_empty() {
    let config = config(ChunkPolicy::fixed(4));
    with_epoch_of(20, &config, Vec::new(), 1, &|_: PoolEvent| {}, |epoch| {
        assert!(epoch.wants_lanes(), "fresh samples are left");
        let first = epoch.claim(10).expect("work is left");
        assert!(epoch.wants_lanes(), "half is still unclaimed");
        let second = epoch.claim(10).expect("work is left");
        assert!(!epoch.wants_lanes(), "the cursor is empty");
        second.settle(4);
        assert!(epoch.wants_lanes(), "a range went back to the cursor");
        epoch.cancel.cancel();
        assert!(!epoch.wants_lanes(), "a cancelled run wants no lane");
        drop(first);
    });
}

/// an uncalibrated lane is sized by the policy's calibration chunk, whatever is left.
#[test]
fn an_uncalibrated_lane_gets_the_calibration_chunk() {
    let fresh = slot(RateModel::new(100.0));
    with_slots(1000, std::slice::from_ref(&fresh), |epoch| {
        assert_eq!(epoch.want(&fresh.rate), one_second().first_chunk_samples());
    });
}
