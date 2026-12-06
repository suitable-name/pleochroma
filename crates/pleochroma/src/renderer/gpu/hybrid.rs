//! CPU+GPU hybrid frame rendering: the GPU and every CPU core trace disjoint sample ranges of
//! the same frame at the same time, and their per-pixel radiance sums are merged into one image.
//!
//! Ports no physics of its own. The GPU side is [`GpuFrameRenderer::accumulate`]; the CPU side
//! uses the same seed hash, stratified jitter, Cranley-Patterson rotation and hero-wavelength
//! draw as the CPU reference loop of `estimator_check`, via
//! `optics::raytracer::sampling::{pixel_rotations, sample_draws}`. `estimator_check` keeps an
//! independent copy of that loop, so a formula change must land in both places.
//!
//! The split is disjoint sample RANGES, not disjoint pixels: `sample_offset` lets workers own
//! disjoint ranges of one frame, since the shader derives seed and jitter from the absolute
//! sample index. The GPU renders `[0, gpu_samples)` and the CPU renders
//! `[gpu_samples, gpu_samples + cpu_samples)`, concurrently.
//!
//! # Merge convention: sum, never average
//!
//! Every accumulation buffer in this crate is a running SUM of per-sample radiance, divided by
//! sample count only once, by the caller, at display time. [`render_hybrid`] adds the GPU and
//! CPU per-pixel sums together; the caller divides by `split.total_spp()` as for a single-engine
//! render.
//!
//! # Unsupported materials
//!
//! [`render_hybrid`] overrides a material with `GemMaterial::gpu_supported() == false` to an
//! all-CPU split (`gpu_samples = 0`, reported via [`HybridStats::forced_cpu_only`]). That covers
//! zoned materials the GPU zone kernels cannot render, and any band set longer than
//! `MAX_ABSORPTION_BANDS` (`renderer::buffers::gpu_material_decline`).
//!
//! # Determinism
//!
//! Two [`render_hybrid`] calls with the same explicit [`HybridSplit`] against the same scene
//! produce byte-identical summed buffers: the GPU side has this property, and the CPU side has
//! it by construction (seed and jitter are pure functions of pixel and absolute sample index).
//! [`HybridSplit::calibrated`] is NOT required to be reproducible, since it measures noisy
//! wall-clock throughput. Only a render given an already-chosen split is.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use glam::Vec3;

use crate::{
    optics::raytracer::build_plane_soa,
    renderer::cpu_frame::{scatter_interleaved, trace_pixels_interleaved_until},
};

use super::frame::{GpuFrameError, GpuFrameRenderer, GpuFrameScene};

/// A deterministic, explicit static split of one frame's total samples-per-pixel budget
/// between the GPU and the CPU. Total spp is `gpu_samples + cpu_samples`.
///
/// Deliberately NOT chosen inside [`render_hybrid`] itself -- the render always takes
/// an explicit split, even one from [`Self::calibrated`] a moment earlier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HybridSplit {
    /// Samples contributed by the GPU.
    pub gpu_samples: u32,
    /// Samples contributed by the CPU.
    pub cpu_samples: u32,
}

impl HybridSplit {
    /// Total samples per pixel this split covers, saturating at `u32::MAX` for a hand-built split
    /// whose two parts overflow `u32`.
    #[must_use]
    pub const fn total_spp(&self) -> u32 {
        self.gpu_samples.saturating_add(self.cpu_samples)
    }

    /// The split a render runs: `cpu_samples` cut so the sample indices never pass `u32::MAX`.
    ///
    /// Equal to `self` unless a hand-built split's two parts overflow `u32`; then the CPU range
    /// `[gpu_samples, gpu_samples + cpu_samples)` is shortened to end at `u32::MAX`.
    #[must_use]
    pub const fn effective(self) -> Self {
        Self {
            gpu_samples: self.gpu_samples,
            cpu_samples: self.total_spp() - self.gpu_samples,
        }
    }

    /// A split that sends every sample to the CPU -- what [`render_hybrid`] falls back
    /// to for a material whose `gpu_supported()` is `false`, and a reasonable default
    /// when no GPU adapter exists at all.
    #[must_use]
    pub const fn cpu_only(total_spp: u32) -> Self {
        Self {
            gpu_samples: 0,
            cpu_samples: total_spp,
        }
    }

    /// Measures a small warmup frame's GPU-only and CPU-only throughput (samples/sec, at
    /// `warmup_spp` each) and picks a deterministic `total_spp`-sample split
    /// proportional to the two measured rates.
    ///
    /// The warmup renders are thrown away -- only wall-clock cost is used, purely to
    /// pick a reasonable starting split; [`render_hybrid`]'s determinism doesn't depend
    /// on this measurement being stable across runs.
    ///
    /// A `scene.material` whose `gpu_supported()` is `false` short-circuits to
    /// [`Self::cpu_only`] without touching the GPU. `total_spp == 0` or `warmup_spp == 0`
    /// also short-circuits rather than dividing by a zero-sample warmup.
    ///
    /// # Errors
    ///
    /// Whatever [`GpuFrameRenderer::accumulate`] returns for the GPU warmup dispatch.
    pub fn calibrated(
        renderer: &mut GpuFrameRenderer,
        scene: &GpuFrameScene<'_>,
        total_spp: u32,
        warmup_spp: u32,
    ) -> Result<Self, GpuFrameError> {
        if !scene.material.gpu_supported() {
            return Ok(Self::cpu_only(total_spp));
        }
        if total_spp == 0 || warmup_spp == 0 {
            return Ok(Self {
                gpu_samples: 0,
                cpu_samples: total_spp,
            });
        }

        let num_pixels = scene.width as usize * scene.height as usize;

        // Throwaway dispatch first: a GPU dispatch's first call includes output-buffer
        // allocation and driver warm-up, which would otherwise skew gpu_rate pessimistic.
        let mut gpu_throwaway = vec![Vec3::ZERO; num_pixels];
        renderer.accumulate(scene, 0, warmup_spp, &mut gpu_throwaway)?;

        let mut gpu_warmup = vec![Vec3::ZERO; num_pixels];
        let gpu_start = Instant::now();
        renderer.accumulate(scene, 0, warmup_spp, &mut gpu_warmup)?;
        let gpu_rate = samples_per_sec(num_pixels, warmup_spp, gpu_start.elapsed());

        let cpu_start = Instant::now();
        let mut cpu_warmup = vec![Vec3::ZERO; num_pixels];
        cpu_trace_range(
            scene,
            0,
            warmup_spp,
            &AtomicBool::new(false),
            &mut cpu_warmup,
        );
        let cpu_rate = samples_per_sec(num_pixels, warmup_spp, cpu_start.elapsed());

        Ok(Self::from_rates(total_spp, gpu_rate, cpu_rate))
    }

    /// Deterministic split (round-half-up on the measured share, given fixed rates) --
    /// pulled out of [`Self::calibrated`] so the arithmetic is testable without a GPU.
    fn from_rates(total_spp: u32, gpu_rate: f64, cpu_rate: f64) -> Self {
        let total_rate = gpu_rate + cpu_rate;
        if total_rate <= 0.0 {
            // Neither engine produced a measurable rate -- split down the middle.
            let gpu_samples = total_spp / 2;
            return Self {
                gpu_samples,
                cpu_samples: total_spp - gpu_samples,
            };
        }
        let gpu_share = gpu_rate / total_rate;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "floored, non-negative and capped at total_spp, which is a u32"
        )]
        let gpu_samples = f64::from(total_spp)
            .mul_add(gpu_share, 0.5)
            .floor()
            .min(f64::from(total_spp)) as u32;
        Self {
            gpu_samples,
            cpu_samples: total_spp - gpu_samples,
        }
    }
}

/// What one [`render_hybrid`] call measured. Purely informational -- correctness never
/// depends on any field here, only on the merged buffer `render_hybrid` writes into.
#[derive(Debug, Clone, Copy)]
pub struct HybridStats {
    /// Wall-clock time for the whole hybrid render, from just before the GPU dispatch
    /// and CPU tracing both start to just after their results are merged.
    pub wall_time: Duration,
    /// Samples contributed by the GPU.
    pub gpu_samples: u32,
    /// Samples contributed by the CPU.
    pub cpu_samples: u32,
    /// `0.0` when `gpu_samples == 0` (no dispatch happened, so no rate was measured).
    pub gpu_samples_per_sec: f64,
    /// `0.0` when `cpu_samples == 0`.
    pub cpu_samples_per_sec: f64,
    /// `true` when the requested split's `gpu_samples` was overridden to `0` -- see
    /// "Unsupported materials" in the module doc.
    pub forced_cpu_only: bool,
}

/// Renders one frame with the GPU and CPU tracing disjoint sample ranges at the same
/// time, then sums their per-pixel radiance into `accum`.
///
/// `split.gpu_samples` samples per pixel run on the GPU (`sample_offset = 0`) while
/// `split.cpu_samples` run on the CPU (`sample_offset = split.gpu_samples`, spread
/// across every available core).
///
/// Concurrency: the GPU dispatch runs on its own thread (`accumulate` needs `&mut
/// renderer` exclusively) while one worker thread per core traces the CPU's range -- see
/// `cpu_trace_range`; the calling thread spawns the workers and waits for them. Outputs land
/// in separate buffers, combined only after both finish. If the GPU half fails, the CPU workers
/// stop at their next pixel and the error is returned. A split with no CPU samples runs the GPU
/// dispatch on the calling thread, a split with no GPU samples runs the CPU workers without a
/// GPU thread.
///
/// A `scene.material` with `gpu_supported() == false` routes EVERY sample to the CPU
/// regardless of `requested_split` -- see "Unsupported materials" and
/// [`HybridStats::forced_cpu_only`].
///
/// `accum` is ADDED into, like [`GpuFrameRenderer::accumulate`]'s own `accum`.
///
/// # Errors
///
/// Whatever [`GpuFrameRenderer::accumulate`] returns for the GPU dispatch. Never
/// reached when `scene.material` is unsupported.
///
/// # Panics
///
/// Panics if `accum.len()` is not `scene.width * scene.height`, or if the internal GPU
/// dispatch thread itself panics.
pub fn render_hybrid(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    requested_split: HybridSplit,
    accum: &mut [Vec3],
) -> Result<HybridStats, GpuFrameError> {
    render_hybrid_in(
        renderer,
        scene,
        requested_split,
        accum,
        &mut HybridScratch::default(),
    )
}

/// The two frame-sized sum buffers of a hybrid frame, kept by a caller that renders many frames.
///
/// [`render_hybrid_in`] resizes and zeroes both at the start of every call, so a scratch reused
/// across frames never reallocates once it has held a frame of the same size.
#[derive(Debug, Default)]
pub struct HybridScratch {
    /// The GPU half's per-pixel sums.
    gpu: Vec<Vec3>,
    /// The CPU half's per-pixel sums.
    cpu: Vec<Vec3>,
}

/// [`render_hybrid`] with the two sum buffers taken from `scratch` instead of allocated.
///
/// Everything else is as for [`render_hybrid`]: the result in `accum` is bit for bit the same.
///
/// # Errors
///
/// Whatever [`GpuFrameRenderer::accumulate`] returns for the GPU dispatch. Never
/// reached when `scene.material` is unsupported. On an error `accum` is untouched.
///
/// # Panics
///
/// Panics if `accum.len()` is not `scene.width * scene.height`, or if the internal GPU
/// dispatch thread itself panics.
pub fn render_hybrid_in(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    requested_split: HybridSplit,
    accum: &mut [Vec3],
    scratch: &mut HybridScratch,
) -> Result<HybridStats, GpuFrameError> {
    let num_pixels = scene.width as usize * scene.height as usize;
    assert_eq!(
        accum.len(),
        num_pixels,
        "accumulation buffer must have one entry per pixel"
    );

    let forced_cpu_only = !scene.material.gpu_supported();
    let split = if forced_cpu_only {
        HybridSplit::cpu_only(requested_split.total_spp())
    } else {
        requested_split.effective()
    };

    let HybridScratch { gpu, cpu } = scratch;
    gpu.clear();
    gpu.resize(num_pixels, Vec3::ZERO);
    cpu.clear();
    cpu.resize(num_pixels, Vec3::ZERO);

    let wall_start = Instant::now();
    let (gpu_result, cpu_elapsed) = run_halves(renderer, scene, split, gpu, cpu);
    let gpu_elapsed = gpu_result?;

    // A half that did not run is zero-filled, so the merge is the same sum in every case.
    for (dst, (&gpu_sample, &cpu_sample)) in accum.iter_mut().zip(gpu.iter().zip(cpu.iter())) {
        *dst += gpu_sample + cpu_sample;
    }

    Ok(HybridStats {
        wall_time: wall_start.elapsed(),
        gpu_samples: split.gpu_samples,
        cpu_samples: split.cpu_samples,
        gpu_samples_per_sec: samples_per_sec(num_pixels, split.gpu_samples, gpu_elapsed),
        cpu_samples_per_sec: samples_per_sec(num_pixels, split.cpu_samples, cpu_elapsed),
        forced_cpu_only,
    })
}

/// Runs the halves of `split` into the zeroed buffers `gpu` and `cpu`, and returns the GPU
/// half's result (its duration, `Duration::ZERO` when it did not run) and the CPU half's duration
/// (`Duration::ZERO` when it did not run).
///
/// A half with no samples runs no thread; when only one half has samples it runs on the calling
/// thread. When both run, the GPU dispatch runs on its own thread, and a failing dispatch sets the
/// stop flag the CPU workers poll, so they end at their next pixel.
fn run_halves(
    renderer: &mut GpuFrameRenderer,
    scene: &GpuFrameScene<'_>,
    split: HybridSplit,
    gpu: &mut [Vec3],
    cpu: &mut [Vec3],
) -> (Result<Duration, GpuFrameError>, Duration) {
    let stop = AtomicBool::new(false);
    if split.cpu_samples == 0 {
        if split.gpu_samples == 0 {
            return (Ok(Duration::ZERO), Duration::ZERO);
        }
        let start = Instant::now();
        let result = renderer.accumulate(scene, 0, split.gpu_samples, gpu);
        return (result.map(|()| start.elapsed()), Duration::ZERO);
    }
    if split.gpu_samples == 0 {
        let start = Instant::now();
        cpu_trace_range(scene, split.gpu_samples, split.cpu_samples, &stop, cpu);
        return (Ok(Duration::ZERO), start.elapsed());
    }

    // GPU dispatch runs on its own thread for the whole CPU-tracing duration below --
    // renderer.accumulate blocks on GPU readback, so overlapping it with CPU work is the
    // point of "hybrid".
    let stop = &stop;
    std::thread::scope(|s| {
        // Proving this closure Send needs the raised `recursion_limit` of the crate root.
        let gpu_handle = s.spawn(move || -> Result<Duration, GpuFrameError> {
            let start = Instant::now();
            let result = renderer.accumulate(scene, 0, split.gpu_samples, gpu);
            if result.is_err() {
                stop.store(true, Ordering::Relaxed);
            }
            result.map(|()| start.elapsed())
        });

        let cpu_start = Instant::now();
        cpu_trace_range(scene, split.gpu_samples, split.cpu_samples, stop, cpu);
        let cpu_elapsed = cpu_start.elapsed();

        let gpu_result = gpu_handle
            .join()
            .expect("hybrid GPU dispatch thread panicked");
        (gpu_result, cpu_elapsed)
    })
}

/// Samples/sec for one engine, `0.0` if it traced no samples at all (rather than
/// reporting a meaningless rate for zero work).
fn samples_per_sec(num_pixels: usize, samples: u32, elapsed: Duration) -> f64 {
    if samples == 0 {
        return 0.0;
    }
    let total_samples = num_pixels as f64 * f64::from(samples);
    total_samples / elapsed.as_secs_f64().max(f64::EPSILON)
}

/// The CPU-engine mirror of [`GpuFrameRenderer::accumulate`].
///
/// Traces `spp` samples per pixel starting at sample index `sample_offset`, using the
/// exact per-sample seed/jitter construction the GPU shader draws from for the same
/// indices (see the module doc), and ADDS each pixel's summed radiance into `accum` --
/// same accumulate-not-overwrite convention, same `sample_offset` meaning, as its GPU
/// counterpart.
///
/// [`render_hybrid`]'s own CPU tracing, and its unsupported-material "all CPU" case,
/// both go through this exact function (via `cpu_trace_range`), so an isolated
/// CPU-only measurement built to check against a hybrid render exercises the same code
/// path, not a lookalike that could drift from it.
///
/// # Panics
///
/// Panics if `accum.len()` is not `scene.width * scene.height`.
pub fn cpu_accumulate(scene: &GpuFrameScene<'_>, sample_offset: u32, spp: u32, accum: &mut [Vec3]) {
    let num_pixels = scene.width as usize * scene.height as usize;
    assert_eq!(
        accum.len(),
        num_pixels,
        "accumulation buffer must have one entry per pixel"
    );
    let mut sums = vec![Vec3::ZERO; num_pixels];
    cpu_trace_range(
        scene,
        sample_offset,
        spp,
        &AtomicBool::new(false),
        &mut sums,
    );
    for (dst, src) in accum.iter_mut().zip(sums) {
        *dst += src;
    }
}

// CPU sample construction lives in `renderer::cpu_frame` (wasm-safe, thread-free), so a
// browser's Web Worker pool can call it per pixel partition. The code below is only the
// threading wrapper: each thread traces its interleaved pixel partition with
// `trace_pixels_interleaved`, and the results are summed back with `scatter_interleaved`.

/// Traces `spp` samples per pixel on the CPU, sample indices `[sample_offset,
/// sample_offset + spp)`, across every available core, and ADDS one SUMMED `Vec3` per
/// pixel into `out` (never an average -- see the module doc's "Merge convention" section). A
/// non-finite sample is dropped but still counted, like the GPU reduction it merges with.
///
/// `out` holds one zeroed entry per pixel. Once `stop` is set, the workers end at their next
/// pixel and `out` stays untouched, because the partial sums are short.
///
/// Pixels are partitioned across threads INTERLEAVED (thread `t` owns pixels `t`, `t +
/// num_threads`, ...) rather than in contiguous blocks, so a spatially clustered cost
/// difference doesn't pile all its extra work onto one thread. Each thread's partition
/// is traced by [`trace_pixels_interleaved_until`] and merged back with
/// [`scatter_interleaved`] -- the same wasm-safe, thread-free core a browser's Web Worker pool
/// calls -- so with `stop` never set this function is bit-identical to summing one
/// `trace_pixels_interleaved` call per thread by hand.
fn cpu_trace_range(
    scene: &GpuFrameScene<'_>,
    sample_offset: u32,
    spp: u32,
    stop: &AtomicBool,
    out: &mut [Vec3],
) {
    let num_pixels = scene.width as usize * scene.height as usize;
    debug_assert_eq!(out.len(), num_pixels, "one output entry per pixel");
    if spp == 0 || num_pixels == 0 {
        return;
    }

    let num_threads = std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(num_pixels);
    let num_threads_u32 = u32::try_from(num_threads).expect("a thread count fits u32");

    // Built ONCE for this batch and shared by reference across every worker thread --
    // std::thread::scope guarantees every thread joins before plane_soa goes out of scope.
    let plane_soa = build_plane_soa(scene.planes);

    let partials: Vec<Vec<Vec3>> = std::thread::scope(|s| {
        // Collected into a `Vec` deliberately: every thread must be SPAWNED before any
        // is joined, or the trace would silently serialize into spawn, join, spawn, ...
        let handles: Vec<_> = (0..num_threads_u32)
            .map(|thread_idx| {
                let plane_soa = &plane_soa;
                s.spawn(move || {
                    trace_pixels_interleaved_until(
                        scene,
                        plane_soa,
                        (thread_idx, num_threads_u32),
                        (sample_offset, spp),
                        stop,
                    )
                })
            })
            .collect();

        let mut partials = Vec::with_capacity(handles.len());
        for handle in handles {
            partials.push(
                handle
                    .join()
                    .expect("hybrid CPU trace worker thread panicked"),
            );
        }
        partials
    });

    if stop.load(Ordering::Relaxed) {
        return;
    }
    for (thread_idx, sums) in partials.into_iter().enumerate() {
        scatter_interleaved(
            out,
            u32::try_from(thread_idx).expect("a thread index fits u32"),
            num_threads_u32,
            &sums,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::HybridSplit;

    #[test]
    fn a_split_whose_parts_overflow_saturates_its_total() {
        let split = HybridSplit {
            gpu_samples: u32::MAX,
            cpu_samples: 5,
        };
        assert_eq!(split.total_spp(), u32::MAX);
        assert_eq!(HybridSplit::cpu_only(7).total_spp(), 7);
    }

    #[test]
    fn the_effective_split_never_runs_past_the_last_sample_index() {
        let overflow = HybridSplit {
            gpu_samples: u32::MAX - 1,
            cpu_samples: 5,
        };
        assert_eq!(
            overflow.effective(),
            HybridSplit {
                gpu_samples: u32::MAX - 1,
                cpu_samples: 1,
            }
        );
        let fine = HybridSplit {
            gpu_samples: 3,
            cpu_samples: 5,
        };
        assert_eq!(fine.effective(), fine);
    }
}
