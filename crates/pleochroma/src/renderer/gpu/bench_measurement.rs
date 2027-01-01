//! Acceptance and timing of the GPU host benchmarks (`benches/gpu_host`), without the benchmark
//! harness.
//!
//! A candidate duration becomes a sample only once its synchronized work and output are valid.
//! The benchmark target supplies the harness through the `drive` closure of [`run_gpu_case`]; the
//! regression test `tests/gpu_host_measurement.rs` runs this same code under a scripted harness.

use std::{
    ops::Sub,
    time::{Duration, Instant},
};

use glam::Vec3;

use super::{
    bench_timing::{HostPhases, capture},
    frame::{FrameDispatch, FramePath},
};
use crate::{optics::raytracer::Estimator, renderer::gpu_backend::GpuAccumulate};

/// Runs `run`, prints its host phases under `case` and `phase`, and returns its result.
pub fn measure_setup<T>(case: &str, phase: &str, run: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let (result, timing) = capture(run);
    print_phase(case, phase, started.elapsed(), timing);
    result
}

fn print_phase(case: &str, phase: &str, wall: Duration, timing: HostPhases) {
    println!(
        "{case}: {phase} wall {wall:?}; pipeline creation {:?} ({} calls); queue submission {:?} ({} calls)",
        timing.compile, timing.pipelines, timing.submit, timing.submissions,
    );
}

/// The size and the engine of one benchmarked workload.
#[derive(Clone, Copy, Debug)]
pub struct Workload {
    /// The engine the workload must run on.
    pub engine: &'static str,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// Samples per pixel and call.
    pub spp: u32,
    /// Calls per iteration.
    pub calls: u32,
}

impl Workload {
    /// Pixels of one frame.
    #[must_use]
    pub const fn pixels(self) -> usize {
        self.width as usize * self.height as usize
    }

    /// Tuples (pixel, sample) one iteration completes.
    #[must_use]
    pub fn tuples(self) -> u64 {
        self.pixels() as u64 * u64::from(self.spp) * u64::from(self.calls)
    }
}

/// What a synchronized pass completed.
#[derive(Clone, Copy)]
pub struct Completion {
    /// The engine that ran.
    pub engine: &'static str,
    /// Tuples completed.
    pub tuples: u64,
}

/// The path, estimator and pipeline class every chunk of a frame must have run with.
pub struct FrameExpectation {
    /// The frame path.
    pub path: FramePath,
    /// The estimator.
    pub estimator: Estimator,
    /// The pipeline class.
    pub pipeline_class: u32,
}

impl FrameExpectation {
    /// The completion of `chunks`, when every chunk matches this expectation.
    ///
    /// # Errors
    ///
    /// A message naming the first chunk that ran on another path, estimator or pipeline class.
    pub fn check(
        &self,
        chunks: &[FrameDispatch],
        engine: &'static str,
    ) -> Result<Completion, String> {
        let mut tuples = 0;
        for chunk in chunks {
            if chunk.path != self.path {
                return Err(format!("expected {:?}, ran {:?}", self.path, chunk.path));
            }
            if chunk.estimator != self.estimator {
                return Err(format!(
                    "expected {:?} estimator, ran {:?}",
                    self.estimator, chunk.estimator
                ));
            }
            if chunk.pipeline_class != self.pipeline_class {
                return Err(format!(
                    "expected pipeline class {}, ran {}",
                    self.pipeline_class, chunk.pipeline_class,
                ));
            }
            tuples += chunk.tuples as u64;
        }
        Ok(Completion { engine, tuples })
    }
}

/// The completion of a GPU accumulate call.
///
/// # Errors
///
/// A message when the GPU declined, refused or was cancelled.
pub fn completed_gpu_pass(
    result: GpuAccumulate,
    engine: &'static str,
    tuples: u64,
) -> Result<Completion, String> {
    match result {
        GpuAccumulate::Done => Ok(Completion { engine, tuples }),
        GpuAccumulate::Declined(reason) => Err(format!("GPU declined: {reason}")),
        GpuAccumulate::Refused(error) => Err(format!("GPU refused: {error}")),
        GpuAccumulate::Cancelled => Err("GPU worker cancelled".into()),
    }
}

/// The readback buffers of one iteration.
#[derive(Default)]
pub struct Buffers {
    /// The summed radiance per pixel.
    pub sums: Vec<Vec3>,
    /// The odd-sample half buffer, when the workload has one.
    pub half: Vec<Vec3>,
}

impl Buffers {
    /// Sizes and zeroes the buffers for `workload`.
    pub fn reset(&mut self, workload: Workload, with_half: bool) {
        self.sums.resize(workload.pixels(), Vec3::ZERO);
        self.sums.fill(Vec3::ZERO);
        if with_half {
            self.half.resize(workload.pixels(), Vec3::ZERO);
            self.half.fill(Vec3::ZERO);
        } else {
            self.half.clear();
        }
    }

    /// Checks the readback for the right size, finite values and some signal.
    ///
    /// # Errors
    ///
    /// A message when the readback has wrong dimensions, non-finite values or no signal.
    pub fn validate(&self, workload: Workload, with_half: bool) -> Result<(), String> {
        if self.sums.len() != workload.pixels()
            || self
                .sums
                .iter()
                .chain(&self.half)
                .any(|sum| !sum.is_finite())
            || !self.sums.iter().any(|sum| sum.max_element() > 0.0)
            || (with_half
                && (self.half.len() != workload.pixels()
                    || !self.half.iter().any(|sum| sum.max_element() > 0.0)))
        {
            return Err("readback has wrong dimensions, non-finite values or no signal".into());
        }
        Ok(())
    }
}

/// A candidate duration becomes a sample only once its synchronized work and output are valid.
///
/// # Errors
///
/// A message when the pass ran on another engine or completed the wrong number of tuples.
pub fn measure<T: Sub<Output = Duration>>(
    workload: Workload,
    clock: impl Fn() -> T,
    dispatch_and_readback: impl FnOnce() -> Result<Completion, String>,
) -> Result<Duration, String> {
    let start = clock();
    let completion = dispatch_and_readback()?;
    let elapsed = clock() - start;
    if completion.engine != workload.engine {
        return Err(format!(
            "expected {}, ran {}",
            workload.engine, completion.engine
        ));
    }
    if workload.tuples() == 0 || completion.tuples != workload.tuples() {
        return Err(format!(
            "completed {} tuples, expected {}",
            completion.tuples,
            workload.tuples(),
        ));
    }
    Ok(elapsed)
}

/// Warms a case up, then lets `drive` repeat the measured iteration and reports the statistics.
///
/// `drive` receives the tuples of one iteration and the iteration body, and must call the body once
/// per sample (the benchmark harness decides how often).
///
/// # Panics
///
/// When a measured iteration is invalid after a valid warm-up.
pub fn run_gpu_case(
    case: &str,
    workload: Workload,
    with_half: bool,
    mut run: impl FnMut(u32, &mut Buffers) -> Result<Completion, String>,
    drive: impl FnOnce(u64, &mut dyn FnMut()),
) {
    let setup = Instant::now();
    let mut warm = Buffers::default();
    warm.reset(workload, with_half);
    let (first, cold_phases) = capture(|| measure(workload, Instant::now, || run(0, &mut warm)));
    let elapsed =
        match first.and_then(|elapsed| warm.validate(workload, with_half).map(|()| elapsed)) {
            Ok(elapsed) => elapsed,
            Err(error) => {
                println!("{case}: invalid warm-up, no timing ({error})");
                return;
            }
        };
    println!(
        "{case}: {}; {}x{}, {} samples per call, {} calls, {} tuples per iteration; \
         blocking through GPU readback and host accumulation; first call {elapsed:?}; warm-up total {:?}",
        workload.engine,
        workload.width,
        workload.height,
        workload.spp,
        workload.calls,
        workload.tuples(),
        setup.elapsed(),
    );

    print_phase(case, "first synchronized call", elapsed, cold_phases);
    let mut offset = 0u32;
    let mut frame = warm;
    let mut samples = Vec::new();
    let mut phases = Vec::new();
    let mut iteration = || {
        frame.reset(workload, with_half);
        offset = offset.wrapping_add(workload.spp.wrapping_mul(workload.calls));
        let (measured, timing) =
            capture(|| measure(workload, Instant::now, || run(offset, &mut frame)));
        let valid =
            measured.and_then(|elapsed| frame.validate(workload, with_half).map(|()| elapsed));
        samples.push(valid.unwrap_or_else(|error| {
            panic!("{case}: invalid measured iteration ({error})");
        }));
        phases.push(timing);
    };
    drive(workload.tuples(), &mut iteration);
    print_statistics(case, &samples, &phases);
}

fn print_statistics(case: &str, samples: &[Duration], phases: &[HostPhases]) {
    if let Some((median, minimum, maximum, mad)) = summary(samples) {
        println!(
            "{case}: {} valid GPU iterations, dispatch-through-readback median {median:?}, range {minimum:?}–{maximum:?}, MAD {mad:?}",
            samples.len(),
        );
    }
    for (phase, observed) in [
        (
            "pipeline creation",
            phases.iter().map(|p| p.compile).collect::<Vec<_>>(),
        ),
        (
            "host queue submission",
            phases.iter().map(|p| p.submit).collect(),
        ),
    ] {
        if let Some((median, minimum, maximum, mad)) = summary(&observed) {
            println!(
                "{case}: {phase} median {median:?}, range {minimum:?}–{maximum:?}, MAD {mad:?}"
            );
        }
    }
    if !phases.is_empty() {
        let pipelines: u64 = phases.iter().map(|p| p.pipelines).sum();
        let submissions: u64 = phases.iter().map(|p| p.submissions).sum();
        println!(
            "{case}: {pipelines} pipeline creation calls and {submissions} queue submissions across valid iterations"
        );
    }
}

/// The median, minimum, maximum and median absolute deviation of `samples`; `None` when empty.
#[must_use]
pub fn summary(samples: &[Duration]) -> Option<(Duration, Duration, Duration, Duration)> {
    fn median(ordered: &[Duration]) -> Duration {
        let middle = ordered.len() / 2;
        if ordered.len().is_multiple_of(2) {
            ordered[middle - 1] + ordered[middle].abs_diff(ordered[middle - 1]) / 2
        } else {
            ordered[middle]
        }
    }
    if samples.is_empty() {
        return None;
    }
    let mut ordered = samples.to_vec();
    ordered.sort_unstable();
    let center = median(&ordered);
    let mut deviations: Vec<_> = ordered
        .iter()
        .map(|sample| center.abs_diff(*sample))
        .collect();
    deviations.sort_unstable();
    Some((
        center,
        ordered[0],
        ordered[ordered.len() - 1],
        median(&deviations),
    ))
}
