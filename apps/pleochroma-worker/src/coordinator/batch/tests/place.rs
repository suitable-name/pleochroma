//! Tests of lane placement.

use super::super::place::{Choice, LaneView, choose, estimates};
use crate::coordinator::LaneKey;

fn worker(label: &str) -> LaneKey {
    LaneKey::Worker(crate::coordinator::job::WorkerIdentity::Fingerprint(
        crate::coordinator::test_fingerprint(label),
    ))
}

/// A lane with 4 free credits, nothing outstanding and room for any picture.
fn lane(key: LaneKey, rate: Option<f64>) -> LaneView {
    LaneView {
        own: key == LaneKey::Own,
        key,
        free: 4,
        outstanding: 0,
        outstanding_work: 0.0,
        rate,
        max_pixels: u32::MAX,
    }
}

const fn busy(mut lane: LaneView, outstanding: u16, work: f64) -> LaneView {
    lane.outstanding = outstanding;
    lane.outstanding_work = work;
    lane
}

const fn full(mut lane: LaneView) -> LaneView {
    lane.free = 0;
    lane
}

#[test]
fn the_lane_that_finishes_first_takes_the_item() {
    let lanes = [
        lane(worker("slow"), Some(100.0)),
        lane(worker("fast"), Some(1000.0)),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
}

#[test]
fn a_slow_free_lane_does_not_take_an_item_the_fast_busy_lane_finishes_sooner() {
    // fast: (1000 + 500) / 1000 = 1.5 s; slow: 500 / 100 = 5 s.
    let lanes = [
        lane(worker("slow"), Some(100.0)),
        full(busy(lane(worker("fast"), Some(1000.0)), 4, 1000.0)),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Wait);
}

#[test]
fn a_slow_lane_takes_an_item_it_finishes_first() {
    // fast: (9000 + 500) / 1000 = 9.5 s; slow: 500 / 100 = 5 s.
    let lanes = [
        lane(worker("slow"), Some(100.0)),
        busy(lane(worker("fast"), Some(1000.0)), 4, 9000.0),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(0));
}

#[test]
fn an_unmeasured_lane_takes_one_item_to_measure() {
    let lanes = [
        lane(worker("fast"), Some(1000.0)),
        lane(worker("new"), None),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
    let measuring = [
        lane(worker("fast"), Some(1000.0)),
        busy(lane(worker("new"), None), 1, 500.0),
    ];
    assert_eq!(choose(&measuring, 500.0, 16), Choice::Lane(0));
}

#[test]
fn without_any_rate_the_first_idle_lane_takes_it_worker_first() {
    let lanes = [lane(LaneKey::Own, None), lane(worker("b"), None)];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
    let own_free = [lane(LaneKey::Own, None), full(lane(worker("b"), None))];
    assert_eq!(choose(&own_free, 500.0, 16), Choice::Lane(0));
    let none_free = [full(lane(LaneKey::Own, None))];
    assert_eq!(choose(&none_free, 500.0, 16), Choice::Wait);
}

#[test]
fn a_tie_goes_to_the_joined_worker() {
    let lanes = [
        lane(LaneKey::Own, Some(1000.0)),
        lane(worker("b"), Some(1000.0)),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
    let by_key = [
        lane(worker("b"), Some(1000.0)),
        lane(worker("a"), Some(1000.0)),
    ];
    assert_eq!(choose(&by_key, 500.0, 16), Choice::Lane(1));
}

#[test]
fn a_lane_too_small_for_the_picture_is_skipped() {
    let mut small = lane(worker("small"), Some(5000.0));
    small.max_pixels = 15;
    let lanes = [small, lane(worker("big"), Some(100.0))];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
}

/// The logged best finish only counts lanes that accept the picture, and the chosen
/// lane's estimate is the one `choose` ranked it by.
#[test]
fn the_logged_best_finish_ignores_lanes_that_cannot_take_the_picture() {
    let mut small = lane(worker("small"), Some(5000.0));
    small.max_pixels = 15;
    // big: (1000 + 500) / 100 = 15 s. small would say 0.1 s but cannot take 16 pixels.
    let big = busy(lane(worker("big"), Some(100.0)), 1, 1000.0);
    let lanes = [small, big];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
    let (best, chosen) = estimates(&lanes, 500.0, 16, 1);
    assert_eq!(best, Some(15.0));
    assert_eq!(chosen, Some(15.0));
}

/// An unmeasured chosen lane has no estimate, the best is still the measured one.
#[test]
fn an_unmeasured_chosen_lane_has_no_estimate() {
    let lanes = [
        lane(worker("fast"), Some(1000.0)),
        lane(worker("new"), None),
    ];
    assert_eq!(choose(&lanes, 500.0, 16), Choice::Lane(1));
    assert_eq!(estimates(&lanes, 500.0, 16, 1), (Some(0.5), None));
}

#[test]
fn a_picture_no_lane_accepts_is_too_large_and_no_lanes_is_no_lane() {
    let mut small = lane(worker("small"), Some(5000.0));
    small.max_pixels = 15;
    assert_eq!(choose(&[small], 500.0, 16), Choice::TooLarge);
    assert_eq!(choose(&[], 500.0, 16), Choice::NoLane);
}
