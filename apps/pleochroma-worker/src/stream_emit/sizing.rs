//! Adaptive sub-batch sizing: [`next_batch_size`] adapts the tracer's sub-batch sample
//! count toward a target duration ([`TARGET_SUBBATCH`], or [`TARGET_SUBBATCH_FINAL_ONLY`] for
//! a request that streams no intermediate frames), given how long the previous sub-batch
//! actually took. [`BatchRamp`] is the per-job state the tracer loop keeps.
//!
//! # Why two targets
//!
//! Every sub-batch ends with the whole frame read back from the GPU and added into the
//! pending delta, while that request's GPU work waits. A streamed request needs fresh deltas
//! at its cadence, so it keeps short sub-batches. A `FinalOnly` request (every chunk a
//! coordinator sends a joined worker, and the coordinator's own lane) sends its radiance once,
//! at the end, so short sub-batches only add readbacks: at export sizes they idled the GPU for
//! a quarter of the time. Cancellation does not depend on the target: the GPU dispatch checks
//! the cancel flag mid-dispatch, and the CPU pass checks it whenever a thread claims a row.
//!
//! # Carrying the converged size across jobs
//!
//! Each job's ramp starts small and grows by at most 4x per step toward the size that fills
//! its target on this machine. Jobs are frequent (one per request, lane chunk, or live
//! request), and the target size depends on this process's resource profile and the target
//! duration, so [`SubbatchSeeds`] keeps the last converged
//! size per [`crate::render_core::hybrid::JobKey`] (the key `calibrate_cached` also uses) and
//! target.
//!
//! The stored size is a HINT, not a measurement of the next job: the key leaves out material,
//! bounces and lighting, so a cheap scene's size can be stored for an expensive one. Two rules
//! keep a wrong hint harmless:
//!
//! - the first sub-batch of a job is at most [`FIRST_SUBBATCH_CAP`] samples whatever the hint,
//!   so a wrong guess costs one short sub-batch before the ramp measures the real cost;
//! - only a sub-batch that ran at its full size updates the stored size, and the controller is
//!   always told the samples really traced. A last sub-batch cut short by the end of the job
//!   says nothing about the converged size and is never stored.

use crate::render_core::hybrid::JobKey;
use pleochroma_net::messages::TransferMode;
use std::{
    collections::BTreeMap,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

/// The wall-clock duration [`next_batch_size`] adapts a streamed request's sub-batches
/// toward: short, so each cadence tick has fresh samples to send, on any hardware.
pub const TARGET_SUBBATCH: Duration = Duration::from_millis(100);

/// The sub-batch target of a request that streams no intermediate frames (see the module
/// doc comment's "Why two targets").
pub(super) const TARGET_SUBBATCH_FINAL_ONLY: Duration = Duration::from_millis(500);

/// The sub-batch target for a request sent back with `mode`.
#[must_use]
pub(super) const fn subbatch_target(mode: TransferMode) -> Duration {
    match mode {
        TransferMode::FinalOnly => TARGET_SUBBATCH_FINAL_ONLY,
        TransferMode::LiveProgressive | TransferMode::DisplayOnly => TARGET_SUBBATCH,
    }
}

/// Absolute ceiling on a single sub-batch, whatever timing [`next_batch_size`] is given.
/// The 4x-per-step clamp alone compounds when timings keep landing well under the target,
/// for example when dispatch overhead dominates. The cap stays far below
/// `crate::validate::MAX_SAMPLES_PER_REQUEST`, so it binds before one sub-batch takes a
/// whole request.
pub(super) const MAX_SUBBATCH: u32 = 2048;

/// The most samples the first sub-batch of a job may hold, whatever size is remembered for
/// its resource profile. A CPU sub-batch cannot be interrupted before its rows end, so a
/// remembered size from a cheaper scene must not decide how long the first one runs.
pub(super) const FIRST_SUBBATCH_CAP: u32 = 16;

/// Adapts the next sub-batch's sample count toward `target`, given how long `prev` samples
/// actually took to trace. Grows (up to 4x, never past [`MAX_SUBBATCH`]) when the previous
/// batch finished well under budget, shrinks toward 1 when it ran over, and never returns
/// 0 -- converges on a sub-batch size that fits the worker's own actual throughput rather
/// than a single hardcoded sample count.
///
/// `prev` must be the number of samples that were really traced in `elapsed`.
#[must_use]
pub(super) fn next_batch_size(prev: u32, elapsed: Duration, target: Duration) -> u32 {
    let max_growth = prev.saturating_mul(4).clamp(1, MAX_SUBBATCH);
    if elapsed.is_zero() {
        return max_growth;
    }
    // Integer nanoseconds, rounded to the nearest sample: `prev * target / elapsed`.
    let elapsed_ns = elapsed.as_nanos();
    let scaled = (u128::from(prev) * target.as_nanos() + elapsed_ns / 2) / elapsed_ns;
    u32::try_from(scaled)
        .unwrap_or(u32::MAX)
        .clamp(1, max_growth)
}

/// The sub-batch sizing of one tracer job: the size of the next sub-batch and the size to
/// remember for later jobs (see the module doc comment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchRamp {
    target: Duration,
    /// The size the next sub-batch is cut at.
    size: u32,
    /// What later jobs with the same key start from.
    converged: u32,
}

impl BatchRamp {
    /// A ramp for a job whose key has the remembered size `seed`: the first sub-batch is
    /// capped at [`FIRST_SUBBATCH_CAP`], and `seed` stays the stored size until a full-size
    /// sub-batch measures a better one.
    #[must_use]
    pub fn seeded(seed: u32, target: Duration) -> Self {
        let seed = seed.max(1);
        Self {
            target,
            size: seed.min(FIRST_SUBBATCH_CAP),
            converged: seed,
        }
    }

    /// The samples of the next sub-batch when `remaining` samples are left (never 0 while
    /// any are left).
    #[must_use]
    pub fn next(&self, remaining: u32) -> u32 {
        self.size.min(remaining)
    }

    /// Books a finished sub-batch of `traced` samples that took `elapsed`. A sub-batch cut
    /// short of the ramp's size (the end of the job) still teaches the next step but is not
    /// stored.
    pub fn record(&mut self, traced: u32, elapsed: Duration) {
        let full = traced >= self.size;
        self.size = next_batch_size(traced, elapsed, self.target);
        if full {
            self.converged = self.size;
        }
    }

    /// The size to hand to [`SubbatchSeeds::remember`] when the job ends.
    #[must_use]
    pub(super) const fn converged(&self) -> u32 {
        self.converged
    }
}

/// The last converged sub-batch size per [`JobKey`] and target duration -- see this module's top
/// doc comment. A `BTreeMap`, not a hash map, purely to keep iteration/debug output
/// deterministic; lookups are by exact key equality either way.
///
/// Every job carries the store it reads and writes ([`super::tracer::TracerJob::seeds`]).
/// Production jobs share [`Self::process`], so a later job starts near steady state; a test takes
/// [`Self::isolated`] (a store of its own), so no test can inherit or disturb another's seed,
/// whatever its key.
#[derive(Debug, Clone, Default)]
pub struct SubbatchSeeds {
    sizes: Arc<Mutex<BTreeMap<(JobKey, Duration), u32>>>,
}

impl SubbatchSeeds {
    /// The process-wide store every production job shares.
    #[must_use]
    pub fn process() -> Self {
        static PROCESS: LazyLock<SubbatchSeeds> = LazyLock::new(SubbatchSeeds::default);
        PROCESS.clone()
    }

    /// A store of its own, shared with nothing (what tests use).
    #[cfg(test)]
    #[must_use]
    pub(crate) fn isolated() -> Self {
        Self::default()
    }

    /// The size a job's adaptive ramp toward `target` should start from for `key`: `1` (the
    /// original cold-start value) if this resource profile has never converged on that target
    /// before, otherwise the last size [`Self::remember`] recorded for it.
    #[must_use]
    pub(super) fn seeded(&self, key: JobKey, target: Duration) -> u32 {
        crate::blocks::lock::lock(&self.sizes)
            .get(&(key, target))
            .copied()
            .unwrap_or(1)
    }

    /// Records `size` -- the sub-batch size a job's adaptive ramp toward `target` last converged
    /// on ([`BatchRamp::converged`]), whether the job finished or was cancelled -- as the new
    /// seed for `key` and `target`, so the next job/chunk with the same resource profile and
    /// target starts near steady-state instead of ramping from `1` again.
    pub(super) fn remember(&self, key: JobKey, target: Duration, size: u32) {
        crate::blocks::lock::lock(&self.sizes).insert((key, target), size);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use crate::{cli::ComputeMode, render_core::hybrid::job_key, test_support::tiny_scene};
    use pleochroma::renderer::gpu_backend::GpuBackend;

    #[test]
    fn a_store_defaults_to_one_before_anything_is_recorded() {
        let gpu = GpuBackend::disabled();
        let key = job_key(&gpu, &tiny_scene(), 11, ComputeMode::Hybrid);
        assert_eq!(SubbatchSeeds::isolated().seeded(key, TARGET_SUBBATCH), 1);
    }

    #[test]
    fn remember_then_seed_round_trips_the_converged_size() {
        let gpu = GpuBackend::disabled();
        let key = job_key(&gpu, &tiny_scene(), 12, ComputeMode::Hybrid);
        let seeds = SubbatchSeeds::isolated();
        seeds.remember(key, TARGET_SUBBATCH, 512);
        assert_eq!(seeds.seeded(key, TARGET_SUBBATCH), 512);

        // A later job for the SAME key starts where this one left off, not at 1.
        seeds.remember(key, TARGET_SUBBATCH, 640);
        assert_eq!(seeds.seeded(key, TARGET_SUBBATCH), 640);
    }

    #[test]
    fn different_keys_never_share_a_converged_size() {
        let gpu = GpuBackend::disabled();
        let scene = tiny_scene();
        let a = job_key(&gpu, &scene, 13, ComputeMode::Hybrid);
        let b = job_key(&gpu, &scene, 14, ComputeMode::Hybrid);
        let seeds = SubbatchSeeds::isolated();
        seeds.remember(a, TARGET_SUBBATCH, 900);
        assert_eq!(
            seeds.seeded(b, TARGET_SUBBATCH),
            1,
            "an unrelated key must not see `a`'s size"
        );
        assert_eq!(seeds.seeded(a, TARGET_SUBBATCH), 900);
        assert_eq!(
            seeds.seeded(a, TARGET_SUBBATCH_FINAL_ONLY),
            1,
            "a converged size belongs to its own target duration"
        );
    }

    /// Two isolated stores share nothing even for the SAME key (the key names a resource
    /// profile, not a backend, so two tests with one scene and thread count have equal keys),
    /// while clones of one store, which is how the jobs of one process share it, do share.
    /// Fails when the seed goes back to one process-wide map that tests reach by accident.
    #[test]
    fn isolated_stores_never_share_a_seed_but_clones_do() {
        let gpu = GpuBackend::disabled();
        let key = job_key(&gpu, &tiny_scene(), 15, ComputeMode::OnlyCpu);
        let (first, second) = (SubbatchSeeds::isolated(), SubbatchSeeds::isolated());
        first.remember(key, TARGET_SUBBATCH_FINAL_ONLY, 77);
        assert_eq!(second.seeded(key, TARGET_SUBBATCH_FINAL_ONLY), 1);
        let shared = first.clone();
        assert_eq!(shared.seeded(key, TARGET_SUBBATCH_FINAL_ONLY), 77);
        shared.remember(key, TARGET_SUBBATCH_FINAL_ONLY, 78);
        assert_eq!(first.seeded(key, TARGET_SUBBATCH_FINAL_ONLY), 78);
    }

    /// A request that sends its radiance once takes the long target; a streamed one keeps
    /// the short one, so every cadence tick has fresh samples.
    #[test]
    fn only_a_final_only_request_takes_the_long_sub_batch_target() {
        assert_eq!(
            subbatch_target(TransferMode::FinalOnly),
            TARGET_SUBBATCH_FINAL_ONLY
        );
        assert_eq!(
            subbatch_target(TransferMode::LiveProgressive),
            TARGET_SUBBATCH
        );
        assert_eq!(subbatch_target(TransferMode::DisplayOnly), TARGET_SUBBATCH);
    }

    /// The integer arithmetic gives the sizes the float version gave: `prev *
    /// target / elapsed`, rounded to the nearest sample, within `1..=4 * prev`.
    #[test]
    fn next_batch_size_scales_by_target_over_elapsed_in_integers() {
        let ms = Duration::from_millis;
        assert_eq!(next_batch_size(4, ms(50), ms(100)), 8);
        assert_eq!(next_batch_size(100, ms(400), ms(100)), 25);
        // 3 * 100 / 70 = 4.29 rounds down, 5 * 100 / 70 = 7.14 rounds down, 3 * 100 / 60 = 5.
        assert_eq!(next_batch_size(3, ms(70), ms(100)), 4);
        assert_eq!(next_batch_size(5, ms(70), ms(100)), 7);
        assert_eq!(next_batch_size(3, ms(60), ms(100)), 5);
        // 4x growth limit, and the zero-elapsed and never-zero rules.
        assert_eq!(next_batch_size(10, ms(1), ms(100)), 40);
        assert_eq!(next_batch_size(10, Duration::ZERO, ms(100)), 40);
        assert_eq!(next_batch_size(1, Duration::from_secs(60), ms(100)), 1);
        assert_eq!(next_batch_size(u32::MAX, ms(1), ms(100)), MAX_SUBBATCH);
    }

    /// The first sub-batch of a job is short whatever size is remembered.
    #[test]
    fn the_first_sub_batch_of_a_job_is_capped_whatever_the_remembered_size() {
        let ramp = BatchRamp::seeded(MAX_SUBBATCH, TARGET_SUBBATCH);
        assert_eq!(ramp.next(100_000), FIRST_SUBBATCH_CAP);
        assert_eq!(ramp.next(100_000), 16);
        let small = BatchRamp::seeded(3, TARGET_SUBBATCH);
        assert_eq!(small.next(100_000), 3, "a small seed is kept");
        assert_eq!(small.next(2), 2, "never more than what is left");
        assert_eq!(BatchRamp::seeded(0, TARGET_SUBBATCH).next(5), 1);
    }

    /// The controller is told the samples really traced, and a sub-batch cut short
    /// by the end of the job does not change the stored size.
    #[test]
    fn a_truncated_last_sub_batch_does_not_inflate_the_stored_size() {
        let ms = Duration::from_millis;
        let mut ramp = BatchRamp::seeded(64, TARGET_SUBBATCH);
        // The capped first sub-batch ran in full at 1 ms a sample: the ramp grows to 64.
        ramp.record(FIRST_SUBBATCH_CAP, ms(16));
        assert_eq!(ramp.converged(), 64);
        // The job ends on a sub-batch of 3 (of 64) that took 3 ms: 1 ms a sample says
        // nothing new, and telling the controller 64 samples took 3 ms would size it at 2048.
        assert_eq!(ramp.next(3), 3);
        ramp.record(3, ms(3));
        assert_eq!(
            ramp.converged(),
            64,
            "a cut-short sub-batch is never stored"
        );
        // Three samples in 3 ms can grow to four times three, never to what 64 would.
        assert_eq!(ramp.next(100_000), 12);
    }

    /// One-sample requests that finish far inside the target do not multiply the
    /// remembered size from one request to the next (it reached 2048 after 11 requests).
    #[test]
    fn one_sample_requests_do_not_compound_the_remembered_size() {
        let mut remembered = 1;
        for _ in 0..12 {
            let mut ramp = BatchRamp::seeded(remembered, TARGET_SUBBATCH);
            let this_batch = ramp.next(1);
            // 50 ms for the one traced sample.
            ramp.record(this_batch, Duration::from_millis(50));
            remembered = ramp.converged();
        }
        assert!(
            remembered <= 2,
            "the remembered size stays at what one sample proves, got {remembered}"
        );
    }
}
