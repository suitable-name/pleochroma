//! Finished steps, the three states of the pace and the time between two steps.

use super::{EtaEstimator, SplitEta};
use std::time::{Duration, Instant};

fn secs(start: Instant, seconds: u64) -> Instant {
    start + Duration::from_secs(seconds)
}

fn assert_secs(left: Option<Duration>, expected: f64, within: f64, what: &str) {
    let got = left.map(|left| left.as_secs_f64());
    assert!(
        got.is_some_and(|got| (got - expected).abs() <= within),
        "{what}: expected {expected} s, got {got:?}"
    );
}

#[test]
fn a_stalled_engine_leaves_the_estimate_to_the_other_one() {
    for exchanged in [false, true] {
        let start = Instant::now();
        let mut split = SplitEta::default();
        for t in 0..=200_u32 {
            let (steady, stopping) = (10 * t, 5 * t.min(20));
            let (local, remote) = if exchanged {
                (stopping, steady)
            } else {
                (steady, stopping)
            };
            let now = secs(start, u64::from(t));
            split.observe(now, local, remote, 10_000);
            let left = split.eta(now, local, remote, local + remote, 10_000);
            match t {
                5 => assert_secs(left, 661.67, 0.1, "both rates"),
                60 => assert_secs(left, 930.0, 9.3, "one engine stalled"),
                200 => assert_secs(left, 790.0, 7.9, "one engine long gone"),
                _ => {}
            }
        }
    }
}

#[test]
fn a_slow_engine_keeps_its_rate_between_two_designs() {
    let start = Instant::now();
    let mut split = SplitEta::default();
    let expected = 1.0 / 60.0 / 10_000.0;
    for tenth in 0..=6_000_u32 {
        let now = start + Duration::from_millis(u64::from(tenth) * 100);
        split.observe(now, tenth / 10, tenth / 600, 10_000);
        if tenth >= 1_300 {
            let rate = split.remote.rate(now);
            assert!(
                rate.is_some_and(|rate| (rate - expected).abs() <= expected * 0.1),
                "at {tenth} tenths: {rate:?}"
            );
        }
    }
}

#[test]
fn a_stall_needs_three_usual_steps_and_thirty_seconds() {
    let start = Instant::now();

    let mut slow = EtaEstimator::default();
    for i in 0..=10_u32 {
        slow.observe(secs(start, 60 * u64::from(i)), 0.05 * f64::from(i));
    }
    assert!(slow.rate(secs(start, 600 + 180)).is_some_and(|r| r > 0.0));
    assert_eq!(slow.rate(secs(start, 600 + 181)), Some(0.0));

    let mut fast = EtaEstimator::default();
    for i in 0..=1_000_u32 {
        fast.observe(
            start + Duration::from_millis(10 * u64::from(i)),
            0.0001 * f64::from(i),
        );
    }
    let last = start + Duration::from_secs(10);
    let rate = fast.rate(last + Duration::from_secs(30));
    assert!(rate.is_some_and(|r| (r - 0.01).abs() < 1e-6), "{rate:?}");
    assert_eq!(fast.rate(last + Duration::from_millis(30_100)), Some(0.0));

    let mut short = EtaEstimator::default();
    short.observe(start, 0.0);
    short.observe(start + Duration::from_millis(4_900), 0.1);
    assert_eq!(short.rate(start + Duration::from_millis(4_900)), None);

    let mut enough = EtaEstimator::default();
    enough.observe(start, 0.0);
    enough.observe(secs(start, 5), 0.1);
    let rate = enough.rate(secs(start, 5));
    assert!(rate.is_some_and(|r| (r - 0.02).abs() < 1e-9), "{rate:?}");

    let mut one = EtaEstimator::default();
    one.observe(start, 0.1);
    assert_eq!(one.rate(start), None);
}

#[test]
fn a_fraction_that_falls_starts_a_new_run() {
    let start = Instant::now();
    let mut eta = EtaEstimator::default();
    for t in 0..=9_u32 {
        eta.observe(secs(start, u64::from(t)), f64::from(t) / 10.0);
    }
    eta.observe(secs(start, 10), 0.9);
    assert_eq!(eta.stored_observations(), 10);
    eta.observe(secs(start, 11), 0.0);
    assert_eq!(eta.stored_observations(), 1);
    assert_eq!(eta.eta(secs(start, 11)), None);
    assert_eq!(eta.rate(secs(start, 11)), None);
}

/// `steps` of 30 finished, one a minute, from `start`.
fn minute_steps(start: Instant, steps: u32) -> EtaEstimator {
    let mut eta = EtaEstimator::default();
    for i in 0..=steps {
        eta.observe(secs(start, 60 * u64::from(i)), f64::from(i) / 30.0);
    }
    eta
}

#[test]
fn an_overdue_step_does_not_count_down_to_nothing() {
    let start = Instant::now();
    let mut eta = minute_steps(start, 27);
    let last = secs(start, 27 * 60);
    for (after, expected) in [
        (0, 180.0),
        (30, 150.0),
        (60, 120.0),
        (100, 120.0),
        (179, 120.0),
        (180, 120.0),
    ] {
        assert_secs(eta.eta(secs(last, after)), expected, 0.1, "after the step");
    }
    assert_eq!(eta.eta(secs(last, 181)), None);
    let early = last
        .checked_sub(Duration::from_secs(10))
        .expect("after the start");
    assert_secs(eta.eta(early), 180.0, 0.1, "before the last step");

    eta.observe(secs(last, 200), 28.0 / 30.0);
    assert_secs(eta.eta(secs(last, 200)), 122.2, 0.1, "after the late step");
}

#[test]
fn the_last_step_overdue_reads_as_one_step() {
    let start = Instant::now();
    let eta = minute_steps(start, 29);
    let last = secs(start, 29 * 60);
    for (after, expected) in [(0, 60.0), (30, 30.0), (59, 1.0), (60, 60.0), (70, 60.0)] {
        assert_secs(eta.eta(secs(last, after)), expected, 0.1, "the last step");
    }
}
