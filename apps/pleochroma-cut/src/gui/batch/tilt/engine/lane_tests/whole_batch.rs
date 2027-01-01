//! Whole batches with their real lanes on real threads. The assertions hold for every order of
//! the threads.

use super::*;
use crate::gui::batch::scripted_clock::ScriptedClock;
use std::collections::BTreeMap;

/// What a whole batch left behind.
struct Ran {
    counts: Counts,
    failed_because: String,
    swept: BTreeMap<i64, u32>,
    fetched: BTreeMap<i64, u32>,
    stored: Vec<i64>,
}

/// The number of a design, from its title "Design {n}".
fn number(resolved: &ResolvedDesign) -> usize {
    resolved
        .title
        .strip_prefix("Design ")
        .and_then(|n| n.parse().ok())
        .expect("a numbered design")
}

/// Counts one more call for design `n` and returns how often it was called, this call included.
fn call(calls: &Mutex<BTreeMap<i64, u32>>, n: usize) -> u32 {
    let mut calls = calls.lock().expect("lock");
    let count = calls.entry(i64::try_from(n).expect("small")).or_insert(0);
    *count += 1;
    let so_far = *count;
    drop(calls);
    so_far
}

/// Runs the real lanes over `library(count)`. `sweep` and `fetch` get the number of the design
/// (from 0), how often it was asked for here (from 1) and the cancel flag.
fn run_batch(
    count: usize,
    target: LiveComputeTarget,
    sweep: impl Fn(usize, u32, &AtomicBool) -> Option<TiltPerformanceCurves> + Sync,
    fetch: impl Fn(usize, u32, &AtomicBool) -> Result<TiltPerformanceCurves, FetchEnd> + Sync,
) -> Ran {
    let (db, ids) = library(count);
    let plan = LanePlan::for_target(target, true).expect("the plan has a side");
    let parts = Parts::of(&ids, plan.fallback_to_local);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let swept = Mutex::new(BTreeMap::new());
    let fetched = Mutex::new(BTreeMap::new());
    let counted_sweep =
        |resolved: &ResolvedDesign, cancel: &AtomicBool| -> Option<TiltPerformanceCurves> {
            let n = number(resolved);
            sweep(n, call(&swept, n), cancel)
        };
    let counted_fetch = |resolved: &ResolvedDesign,
                         cancel: &AtomicBool|
     -> Result<TiltPerformanceCurves, FetchEnd> {
        let n = number(resolved);
        fetch(n, call(&fetched, n), cancel)
    };
    let clock = ScriptedClock::new();
    let now = || clock.now();
    let wait = |total: Duration, stop: &dyn Fn() -> bool| clock.wait(total, stop);
    let scripted = LaneClock {
        now: &now,
        wait: &wait,
    };
    let total = u32::try_from(count).expect("small");
    let shared = LaneShared {
        local_lane_total: if plan.run_local { 3 } else { 0 },
        remote_lane_total: if plan.run_remote { 2 } else { 0 },
        ..lanes(
            &ctx,
            &parts,
            total,
            &counted_sweep,
            Some(&counted_fetch),
            scripted,
        )
    };
    let lost = run_batch_lanes(&shared, plan, &Weak::default());
    assert_eq!(lost, 0);
    Ran {
        counts: parts.tally.counts(),
        failed_because: ctx.failures.summary(),
        swept: swept.lock().expect("lock").clone(),
        fetched: fetched.lock().expect("lock").clone(),
        stored: (0_i64..)
            .zip(&ids)
            .filter(|&(_, &id)| stored(&db, id).is_some())
            .map(|(n, _)| n)
            .collect(),
    }
}

/// The calls of `calls` for design `n`, 0 for none.
fn calls_of(calls: &BTreeMap<i64, u32>, n: i64) -> u32 {
    calls.get(&n).copied().unwrap_or(0)
}

#[test]
fn every_design_is_counted_once_for_every_compute_target() {
    let all: Vec<i64> = (0..12).collect();
    for target in [
        LiveComputeTarget::LocalOnly,
        LiveComputeTarget::RemoteOnly,
        LiveComputeTarget::Both,
    ] {
        let ran = run_batch(
            12,
            target,
            |_, _, _| Some(flat_curves(1.0)),
            |n, call, _| match n {
                3 => Err(FetchEnd::Short(Shortfall::Refused("x".into()))),
                7 if call == 1 => Err(FetchEnd::Short(Shortfall::Lost("cut off".into()))),
                _ => Ok(flat_curves(2.0)),
            },
        );
        assert_eq!(ran.counts.completed(), 12, "{target:?}");
        match target {
            LiveComputeTarget::LocalOnly => {
                assert_eq!((ran.counts.computed, ran.counts.failed), (12, 0));
                assert!(all.iter().all(|&n| calls_of(&ran.swept, n) == 1));
                assert!(ran.fetched.is_empty());
                assert_eq!(ran.stored, all);
            }
            LiveComputeTarget::RemoteOnly => {
                assert_eq!((ran.counts.computed, ran.counts.failed), (11, 1));
                assert!(ran.swept.is_empty());
                for &n in &all {
                    let expected = if n == 7 { 2 } else { 1 };
                    assert_eq!(calls_of(&ran.fetched, n), expected, "design {n}");
                }
                let kept: Vec<i64> = all.iter().copied().filter(|&n| n != 3).collect();
                assert_eq!(ran.stored, kept);
                assert_eq!(
                    ran.failed_because,
                    " Failed: 1 failed on the remote coordinator (first: \"Design 3\": x)."
                );
            }
            LiveComputeTarget::Both => {
                assert_eq!((ran.counts.computed, ran.counts.failed), (12, 0));
                assert_eq!(ran.stored, all);
                assert_eq!(calls_of(&ran.swept, 3), 1);
                assert_eq!(calls_of(&ran.swept, 7), 1);
                for &n in all.iter().filter(|&&n| n != 3 && n != 7) {
                    let asked = calls_of(&ran.swept, n) + calls_of(&ran.fetched, n);
                    assert_eq!(asked, 1, "design {n}");
                }
                assert_eq!(ran.failed_because, "");
            }
        }
    }
}

#[test]
fn a_panicking_sweep_fails_its_design_and_the_lanes_go_on() {
    let ran = run_batch(
        3,
        LiveComputeTarget::LocalOnly,
        |n, _, _| {
            assert!(n != 1, "boom");
            Some(flat_curves(1.0))
        },
        |_, _, _| panic!("nothing is sent"),
    );
    assert_eq!((ran.counts.computed, ran.counts.failed), (2, 1));
    assert_eq!(ran.stored, [0, 2]);
    assert_eq!(
        ran.failed_because,
        " Failed: 1 stopped by an internal error (first: boom)."
    );
}

#[test]
fn a_cancelled_batch_counts_what_it_stored_and_nothing_as_failed() {
    for target in [
        LiveComputeTarget::LocalOnly,
        LiveComputeTarget::RemoteOnly,
        LiveComputeTarget::Both,
    ] {
        let ran = run_batch(
            12,
            target,
            |n, _, cancel| {
                if n == 2 {
                    cancel.store(true, Ordering::Relaxed);
                    return None;
                }
                Some(flat_curves(1.0))
            },
            |n, _, cancel| {
                if n == 2 {
                    cancel.store(true, Ordering::Relaxed);
                    return Err(FetchEnd::Cancelled);
                }
                Ok(flat_curves(2.0))
            },
        );
        let counts = ran.counts;
        assert_eq!((counts.failed, counts.stale), (0, 0), "{target:?}");
        assert_eq!(
            usize::try_from(counts.computed).expect("small"),
            ran.stored.len(),
            "{target:?}"
        );
        assert!(!ran.stored.contains(&2), "{target:?}");
        assert_eq!(counts.not_reached(12), 12 - counts.computed, "{target:?}");
        assert_eq!(ran.failed_because, "", "{target:?}");
    }
}
