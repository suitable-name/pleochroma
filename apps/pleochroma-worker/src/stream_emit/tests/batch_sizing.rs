//! Tests for [`next_batch_size`]'s adaptive sub-batch sizing and for the cancel point of the CPU
//! pass. The manual wall-clock repro loops this file used to hold (they printed timings against
//! the real tracers and asserted nothing) are gone: the `BatchRamp` tests in `sizing.rs` pin
//! the same growth rules with injected durations.

use super::fixtures::tiny_scene;
use crate::{
    assets::TrayPin,
    cli::ComputeMode,
    render_core::{claim_row, hybrid::job_key},
    stream_emit::{
        sizing::{self, SubbatchSeeds, next_batch_size},
        tracer::trace_range_seeded,
    },
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

/// The streamed target, the one these tests were written against.
const TARGET: Duration = sizing::TARGET_SUBBATCH;

#[test]
fn next_batch_size_grows_when_well_under_budget() {
    let next = next_batch_size(4, Duration::from_millis(10), TARGET);
    assert!(next > 4, "expected growth from 4, got {next}");
}

#[test]
fn next_batch_size_shrinks_when_over_budget() {
    let next = next_batch_size(100, Duration::from_millis(400), TARGET);
    assert!(next < 100, "expected shrink from 100, got {next}");
    assert!(next >= 1);
}

#[test]
fn next_batch_size_never_returns_zero() {
    assert!(next_batch_size(0, Duration::from_millis(1), TARGET) >= 1);
    assert!(next_batch_size(1, Duration::from_secs(10), TARGET) >= 1);
}

#[test]
fn next_batch_size_never_exceeds_the_absolute_cap_even_under_adversarial_timing() {
    // Every call looks maximally favorable (near-zero elapsed) -- exactly what would
    // make the relative 4x-per-step clamp alone compound unboundedly across calls.
    let mut batch = 1;
    for _ in 0..40 {
        batch = next_batch_size(batch, Duration::from_nanos(1), TARGET);
        assert!(
            batch <= sizing::MAX_SUBBATCH,
            "batch size {batch} exceeded the absolute cap of {}",
            sizing::MAX_SUBBATCH
        );
    }
    // Also reaches the cap, so this isn't passing vacuously.
    assert_eq!(batch, sizing::MAX_SUBBATCH);
}

/// A job that ends on a sub-batch cut short by its own size (here a one-sample job
/// against a remembered 64) must not change the remembered size. Telling the controller
/// that 64 samples took the time of one would grow the stored seed 4x per job.
#[test]
fn a_job_shorter_than_the_remembered_size_leaves_the_remembered_size_alone() {
    let gpu = GpuBackend::disabled();
    let scene = tiny_scene();
    // A store of this test's own: no other test can see or change its seed.
    let seeds = SubbatchSeeds::isolated();
    let key = job_key(&gpu, &scene, 3, ComputeMode::OnlyCpu);
    seeds.remember(key, sizing::TARGET_SUBBATCH_FINAL_ONLY, 64);

    let cancel = AtomicBool::new(false);
    let pin = Arc::new(TrayPin::new(None));
    let traced = trace_range_seeded(
        &scene,
        (0, 1),
        (3, ComputeMode::OnlyCpu),
        &gpu,
        (&cancel, &pin),
        &seeds,
    );

    assert_eq!(traced.done, 1);
    assert_eq!(
        seeds.seeded(key, sizing::TARGET_SUBBATCH_FINAL_ONLY),
        64,
        "a one-sample job says nothing about the converged size"
    );
}

/// The row-claim step of the CPU pass (`claim_row`) stops on `cancel`: once it is up no
/// further row is claimed (the shared counter stays where it was) and the pass is marked
/// abandoned, which makes `trace_into` return `false`. Driven step by step, so it is
/// deterministic.
#[test]
fn a_cpu_pass_claims_no_row_once_cancel_is_raised() {
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
    let next_row = AtomicUsize::new(0);

    assert_eq!(claim_row(&cancel, &next_row, 4, &abandoned), Some(0));
    assert_eq!(claim_row(&cancel, &next_row, 4, &abandoned), Some(1));
    assert!(!abandoned.load(Ordering::Relaxed));

    cancel.store(true, Ordering::Release);
    assert_eq!(claim_row(&cancel, &next_row, 4, &abandoned), None);
    assert_eq!(claim_row(&cancel, &next_row, 4, &abandoned), None);
    assert_eq!(
        next_row.load(Ordering::Relaxed),
        2,
        "rows 2 and 3 stay untraced"
    );
    assert!(
        abandoned.load(Ordering::Relaxed),
        "the pass reports the cancel"
    );
}

/// Running out of rows is the normal end of a pass, not an abandoned one.
#[test]
fn a_cpu_pass_that_runs_out_of_rows_is_not_abandoned() {
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
    let next_row = AtomicUsize::new(0);
    assert_eq!(claim_row(&cancel, &next_row, 1, &abandoned), Some(0));
    assert_eq!(claim_row(&cancel, &next_row, 1, &abandoned), None);
    assert!(!abandoned.load(Ordering::Relaxed));
}
