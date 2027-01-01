//! The lanes: how the items of a stage are dealt over threads, and measuring one stone once.

#[cfg(not(target_arch = "wasm32"))]
use pleochroma::share_out::start_helper;
use std::collections::BTreeMap;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::atomic::{AtomicUsize, Ordering};

// ---------------------------------------------------------------------------------------------
// Lanes
// ---------------------------------------------------------------------------------------------

/// The lanes and the threads one lane may use, from the request's `max_lanes`.
///
/// Without a request: half the available parallelism, as the optimizer does. Each lane gets the
/// machine's threads divided by the lanes.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn lane_plan(max_lanes: Option<usize>) -> (usize, Option<usize>) {
    let machine = std::thread::available_parallelism().map_or(1, usize::from);
    let lanes = max_lanes
        .filter(|&wanted| wanted > 0)
        .unwrap_or_else(|| (machine / 2).max(1));
    (lanes, Some((machine / lanes).max(1)))
}

/// The `wasm32` arm of [`lane_plan`]: no threads, one lane.
#[cfg(target_arch = "wasm32")]
pub(super) const fn lane_plan(_max_lanes: Option<usize>) -> (usize, Option<usize>) {
    (1, Some(1))
}

/// Runs `work(at)` for every `at` in `0..count` over at most `lanes` lanes and returns the results
/// by index; an index not run (`stop` was true when it came up) is `None`.
///
/// Indices are handed out in order, so the work done before a stop is a prefix of the indices up to
/// the lanes in flight, and a result is the same for any lane count. A helper the system refuses is
/// missing; the other lanes, this thread among them, take its work.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn run_indexed<T: Send>(
    count: usize,
    lanes: usize,
    stop: &(dyn Fn() -> bool + Sync),
    work: &(dyn Fn(usize) -> T + Sync),
) -> Vec<Option<T>> {
    let next = AtomicUsize::new(0);
    let lane_work = || {
        let mut done: Vec<(usize, T)> = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            if at >= count || stop() {
                break;
            }
            done.push((at, work(at)));
        }
        done
    };
    let lanes = lanes.clamp(1, count.max(1));
    let collected: Vec<(usize, T)> = std::thread::scope(|scope| {
        // `map_while` stops at the first refusal.
        let handles: Vec<_> = (1..lanes)
            .map_while(|_| start_helper(scope, lane_work).ok())
            .collect();
        let mut all = lane_work();
        for handle in handles {
            match handle.join() {
                Ok(part) => all.extend(part),
                Err(panic) => std::panic::resume_unwind(panic),
            }
        }
        all
    });
    let mut results: Vec<Option<T>> = (0..count).map(|_| None).collect();
    for (at, value) in collected {
        if let Some(slot) = results.get_mut(at) {
            *slot = Some(value);
        }
    }
    results
}

/// The `wasm32` arm of [`run_indexed`]: the items run in order on this thread.
#[cfg(target_arch = "wasm32")]
pub(super) fn run_indexed<T: Send>(
    count: usize,
    _lanes: usize,
    stop: &(dyn Fn() -> bool + Sync),
    work: &(dyn Fn(usize) -> T + Sync),
) -> Vec<Option<T>> {
    let mut results: Vec<Option<T>> = Vec::with_capacity(count);
    for at in 0..count {
        results.push(if stop() { None } else { Some(work(at)) });
    }
    results
}

/// The first of each distinct hash in `chosen`, and for every entry of `chosen` the place of its
/// hash's first in that list: two items that solve to one stone are measured once.
pub(in crate::explore) fn dedupe_by_hash(
    chosen: &[usize],
    hash_of: impl Fn(usize) -> u64,
) -> (Vec<usize>, Vec<usize>) {
    let mut unique: Vec<usize> = Vec::new();
    let mut first: BTreeMap<u64, usize> = BTreeMap::new();
    let mut alias: Vec<usize> = Vec::with_capacity(chosen.len());
    for &item in chosen {
        let place = *first.entry(hash_of(item)).or_insert_with(|| {
            unique.push(item);
            unique.len() - 1
        });
        alias.push(place);
    }
    (unique, alias)
}
