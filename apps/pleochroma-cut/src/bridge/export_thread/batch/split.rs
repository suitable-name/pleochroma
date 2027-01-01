//! The arithmetic of the hybrid CPU+GPU split: the share a GPU keeps, the CPU timing probe's
//! rows and limits, the thread counts and the update of the split after a batch.

use crate::bridge::export_thread::round::truncated_u64;
use std::{thread, time::Duration};

/// The most samples a claim is enlarged to so that it can be split.
pub(super) const HYBRID_CLAIM_MAX: u32 = 8;

/// The part of a batch both engines must be busy for a claim to be large enough.
const HYBRID_BUSY: f64 = 0.85;

/// The samples the local lane wants next, and how far a split may enlarge the claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::bridge::export_thread) struct ClaimSize {
    /// The claim the lane asks for.
    pub samples: u32,
    /// The most samples a split may make of it.
    pub limit: u32,
}

/// The time of a batch of `samples` with `gpu` of them on the GPU, which does `frac` of the work,
/// in units of one combined sample.
fn batch_time(samples: u32, gpu: u32, frac: f64) -> f64 {
    (f64::from(gpu) / frac).max(f64::from(samples - gpu) / (1.0 - frac))
}

/// The GPU's samples of a batch of `samples` that finishes first when the GPU does `frac` of the
/// work: the faster of the whole numbers beside `samples * frac`, the larger at a tie.
pub(super) fn gpu_share_of(samples: u32, frac: f64) -> u32 {
    if frac.is_nan() || frac <= 0.0 {
        return 0;
    }
    if frac >= 1.0 {
        return samples;
    }
    let below = u32::try_from(truncated_u64(f64::from(samples) * frac))
        .unwrap_or(samples)
        .min(samples);
    let above = below.saturating_add(1).min(samples);
    if batch_time(samples, above, frac) <= batch_time(samples, below, frac) {
        above
    } else {
        below
    }
}

/// The size of the next claim: the smallest count in `base..=limit` that splits well.
///
/// The search ends at [`HYBRID_CLAIM_MAX`] or `base`, whichever is larger. Without a count that
/// keeps both engines busy for long enough, the best one is taken, the smaller at a tie. A split
/// that leaves one engine out returns `base`.
pub(super) fn hybrid_claim_size(base: u32, limit: u32, frac: f64) -> u32 {
    if frac.is_nan() || frac <= 0.0 || frac >= 1.0 {
        return base;
    }
    let last = limit.min(base.max(HYBRID_CLAIM_MAX));
    let mut best = (last, 0.0);
    for count in base.min(last)..=last {
        let busy = f64::from(count) / batch_time(count, gpu_share_of(count, frac), frac);
        if busy >= HYBRID_BUSY {
            return count;
        }
        if busy > best.1 {
            best = (count, busy);
        }
    }
    best.0
}

/// Above this GPU share the CPU share is dropped and the GPU runs alone. When the GPU is much
/// faster than the CPU, a split runs slower than the GPU alone, because the CPU's share then
/// dominates the batch time. Below the limit, a CPU within about 2.3 times of the GPU still
/// pays for the split.
pub(super) const HYBRID_MAX_GPU_SHARE: f64 = 0.7;

/// The shortest time the CPU timing probe of `calibrate_split` may trace.
pub(super) const CPU_PROBE_MIN: Duration = Duration::from_millis(20);

/// The longest time the CPU timing probe of `calibrate_split` may trace.
pub(super) const CPU_PROBE_MAX: Duration = Duration::from_millis(500);

/// The most image rows the CPU timing probe traces.
pub(super) const CPU_PROBE_ROWS: usize = 64;

/// The GPU share for a measured share `frac`: `frac` itself while the CPU is worth splitting
/// with, else `1.0` (see [`HYBRID_MAX_GPU_SHARE`]).
///
/// `1.0` is stable. A batch that runs one engine measures nothing, so the split is never
/// re-measured.
pub(super) const fn settled_gpu_share(frac: f64) -> f64 {
    if frac < HYBRID_MAX_GPU_SHARE {
        frac
    } else {
        1.0
    }
}

/// Every core this process may use.
pub(super) fn all_cpu_threads() -> usize {
    thread::available_parallelism().map_or(8, std::num::NonZero::get)
}

/// The CPU tracer's thread count while a GPU share runs beside it: every core but one.
///
/// One thread has to submit and poll the GPU's chunks. With every core tracing, that thread waits
/// for a core, the GPU idles meanwhile, and the measured GPU rate drops. Never zero.
pub(super) const fn cpu_threads_beside_gpu(threads: usize) -> usize {
    if threads > 1 { threads - 1 } else { 1 }
}

/// The greatest common divisor of `a` and `b`.
pub(super) const fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let rest = a % b;
        a = b;
        b = rest;
    }
    a
}

/// A row step that spreads the first few claims of [`RowPlan::probe`] over the whole image:
/// about 0.618 of `height` and coprime to it, so claim `i` traces row `(i * step) % height` and
/// no row twice. `1` for an image under three rows.
pub(super) const fn spread_step(height: usize) -> usize {
    if height < 3 {
        return 1;
    }
    let mut step = height * 618 / 1000;
    if step == 0 {
        step = 1;
    }
    while gcd(step, height) != 1 {
        step += 1;
    }
    step
}

/// Which image rows one CPU batch traces, how many, and for how long.
#[derive(Clone, Copy)]
pub(super) struct RowPlan {
    /// Claim `i` traces image row `(i * step) % height` into row slot `i` of the buffer.
    pub(super) step: usize,
    /// The most rows to trace.
    pub(super) max_rows: usize,
    /// Stop claiming rows this long after the first claim; `None` never stops early.
    pub(super) budget: Option<Duration>,
}

impl RowPlan {
    /// Every row, top to bottom: row slot `i` is image row `i`.
    pub(super) const ALL: Self = Self {
        step: 1,
        max_rows: usize::MAX,
        budget: None,
    };

    /// The CPU timing probe: at most [`CPU_PROBE_ROWS`] rows spread over the image, traced for at
    /// most `budget` (a row that has started is finished).
    pub(super) const fn probe(height: u32, budget: Duration) -> Self {
        Self {
            step: spread_step(height as usize),
            max_rows: CPU_PROBE_ROWS,
            budget: Some(budget),
        }
    }
}

/// The samples the calibration probe counts toward the render: its two GPU samples (the CPU
/// timing rows are discarded).
pub(super) const CALIBRATION_SPP: u32 = 2;

/// The samples per pixel of the batch that confirms a fresh calibration
/// (`calibrate_split_confirmed`).
pub(super) const HYBRID_CONFIRM_SPP: u32 = 16;

/// When one engine took more than this many times as long as the other for its share of a batch,
/// the split the batch started from was wrong, not drifting: the batch's own rates replace it.
pub(super) const HYBRID_REBALANCE_RATIO: f64 = 2.0;

/// The log target of the hybrid split (`--verbose` prints it).
pub(super) const HYBRID_LOG: &str = "pleochroma::hybrid";

/// The split after a batch that started from `frac` and measured `measured`, given the GPU's and
/// CPU's time for their shares.
///
/// A balanced batch moves the split by a 0.7 / 0.3 moving average. A lopsided one
/// ([`HYBRID_REBALANCE_RATIO`]) takes the measurement at once. A batch lasts as long as its
/// slower engine, and a moving average would take many batches to correct a bad seed.
pub(super) const fn next_split(frac: f64, measured: f64, (gpu_secs, cpu_secs): (f64, f64)) -> f64 {
    let imbalance = gpu_secs.max(cpu_secs) / gpu_secs.min(cpu_secs).max(1e-9);
    let updated = if imbalance > HYBRID_REBALANCE_RATIO {
        measured
    } else {
        frac.mul_add(0.7, measured * 0.3)
    };
    updated.clamp(0.0, 1.0)
}
