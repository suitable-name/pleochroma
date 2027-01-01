//! The local lane's claim size.

use super::{
    LaneStop, LocalRate, MAX_LOCAL_CHUNK, StopOnPanic, local_chunk_size,
    split::{gpu_share_of, hybrid_claim_size},
};
use std::{
    panic::{self, AssertUnwindSafe},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

#[test]
fn a_local_speed_is_a_finite_number_above_zero_or_none() {
    let rate = LocalRate::default();
    assert_eq!(rate.get(), None);
    for (set, expected) in [
        (5.0, Some(5.0)),
        (0.0, None),
        (-1.0, None),
        (f64::NAN, None),
        (f64::INFINITY, None),
    ] {
        rate.set(set);
        assert_eq!(rate.get(), expected, "{set}");
    }
    assert_eq!(LocalRate::starting_at(None).get(), None);
    assert_eq!(LocalRate::starting_at(Some(2.5)).get(), Some(2.5));
}

/// The guard raises the stop only when its thread unwinds, also inside a scope that still has
/// a thread to wait for.
#[test]
fn a_guard_raises_the_stop_only_for_a_panic() {
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
    let stop = LaneStop {
        cancel: &cancel,
        abandoned: &abandoned,
    };
    {
        let _guard = StopOnPanic(stop);
    }
    assert!(!stop.raised());

    let unwound = panic::catch_unwind(AssertUnwindSafe(|| {
        let _guard = StopOnPanic(stop);
        panic::resume_unwind(Box::new("local"));
    }));
    assert!(unwound.is_err());
    assert!(abandoned.load(Ordering::Relaxed));
    assert!(!cancel.load(Ordering::Relaxed));

    abandoned.store(false, Ordering::Relaxed);
    let unwound = panic::catch_unwind(AssertUnwindSafe(|| {
        thread::scope(|s| {
            s.spawn(move || {
                while !stop.raised() {
                    thread::yield_now();
                }
                true
            });
            let _guard = StopOnPanic(stop);
            panic::resume_unwind(Box::new("local"));
        })
    }));
    let payload = unwound
        .err()
        .and_then(|payload| payload.downcast_ref::<&str>().copied());
    assert_eq!(payload, Some("local"));
}

/// The size of a claim follows from the split, and so does the card's part of it.
#[test]
fn a_claim_is_as_large_as_its_split_needs() {
    for ((base, limit, frac), expected) in [
        ((1, 64, 0.5), (2, 1)),
        ((1, 64, 0.65), (3, 2)),
        ((1, 64, 0.4), (3, 1)),
        ((1, 64, 0.3), (3, 1)),
        ((1, 64, 0.2), (5, 1)),
        ((1, 64, 0.1), (1, 0)),
        ((1, 64, 1.0), (1, 1)),
        ((1, 64, 0.0), (1, 0)),
        ((1, 2, 0.65), (2, 1)),
        ((1, 1, 0.65), (1, 1)),
        ((10, 64, 0.5), (10, 5)),
        ((64, 64, 0.65), (64, 42)),
    ] {
        let size = hybrid_claim_size(base, limit, frac);
        assert_eq!(
            (size, gpu_share_of(size, frac)),
            expected,
            "({base}, {limit}, {frac})"
        );
    }
}

/// No other share of a claim finishes sooner, and an enlarged claim has a sample for each engine.
#[test]
fn the_shares_are_those_that_finish_first() {
    for samples in 1..=64_u32 {
        for k in 1..=19_u32 {
            let frac = f64::from(k) / 20.0;
            let time = |gpu: u32| {
                (f64::from(gpu) / frac).max(f64::from(samples - gpu) / (1.0 - frac))
            };
            let chosen = time(gpu_share_of(samples, frac));
            assert!(
                (0..=samples).all(|gpu| chosen <= time(gpu) + 1e-9),
                "{samples} samples at {frac}"
            );
        }
    }
    for base in 1..=64_u32 {
        for k in 20..=69_u32 {
            let frac = f64::from(k) / 100.0;
            let size = hybrid_claim_size(base, 64, frac);
            let share = gpu_share_of(size, frac);
            assert!(
                share >= 1 && share < size,
                "{share} of {size} at {frac}, base {base}"
            );
        }
    }
}

/// A claim is a fortieth of the export's samples, but never more than
/// `MAX_LOCAL_CHUNK`, so the largest export reports progress and sees a cancel after at most
/// that many samples of every pixel (it was 819 at 32768 samples).
#[test]
fn a_local_claim_is_a_fortieth_of_the_export_and_never_more_than_the_cap() {
    assert_eq!(local_chunk_size(1), 1);
    assert_eq!(local_chunk_size(39), 1);
    assert_eq!(local_chunk_size(400), 10);
    assert_eq!(local_chunk_size(2560), MAX_LOCAL_CHUNK);
    assert_eq!(local_chunk_size(32_768), MAX_LOCAL_CHUNK);
    assert_eq!(local_chunk_size(u32::MAX), MAX_LOCAL_CHUNK);
    assert!((1..=32_768_u32).all(|spp| local_chunk_size(spp) <= MAX_LOCAL_CHUNK));
}
