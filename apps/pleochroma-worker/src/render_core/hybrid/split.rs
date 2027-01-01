//! The steady-state hybrid sub-batch.
//!
//! [`hybrid_trace_into`] runs the GPU and CPU tracers
//! concurrently over disjoint sample sub-ranges and sums them, re-measuring the split every
//! call. Calibration and its cache stay in `hybrid.rs`.

use super::{
    BLEND_KEEP_WEIGHT, BLEND_NEW_WEIGHT, HybridInput, cpu_is_worth_splitting_with,
    cpu_threads_beside_gpu, round_to_u32,
};
use crate::render_core::{
    CpuKit, PreparedTrace, SampleSpan,
    prepared::{KitError, build_zones},
    scene_camera, scene_uses_gpu, trace_prepared_timed,
};
use glam::Vec3;
use pleochroma::{
    geometry::tool::ToolPrimitive,
    optics::raytracer::{Camera, EnvironmentSource, FrameSolveReport, surface::SurfaceScene},
    renderer::gpu_backend::{GpuAccumulate, GpuBackend, GpuSceneRef},
    share_out::beside,
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

#[cfg(test)]
use super::{
    observe::{Engine, EngineRange},
    twin::{CpuTwin, Twin},
};
#[cfg(test)]
use std::cell::RefCell;

/// One hybrid sub-batch: the GPU traces the lower `[first_sample, first_sample +
/// gpu_share)` sub-range on a helper thread while every CPU core traces the upper
/// sub-range concurrently (via [`trace_into`]), summed into one buffer -- the same
/// return contract as [`crate::render_core::trace_samples_with_gpu_cancellable`], so `run_tracer`
/// doesn't need to know which mode produced it.
///
/// `gpu_share` is `(samples as f64 * gpu_frac.unwrap_or(0.0)).round()`, clamped to
/// `samples`. `*gpu_frac` is updated afterward via the measured-throughput blend, unless
/// the GPU declines mid-job (e.g. device loss), in which case its share is retraced on
/// the CPU and `*gpu_frac` is cleared to `None` so later calls stop offering it work. A
/// batch exercising only one engine leaves `*gpu_frac` untouched: no second engine's
/// timing to compare against.
///
/// Returns `false` if the sub-batch was cancelled. The whole sub-batch is then discarded,
/// whichever engine saw the cancellation: the GPU share, the CPU share (its `trace_into`
/// call returned `false` because `cancel` fired while it queued for CPU permits or between
/// rows, so the buffer was zeroed) or the retrace of a declined
/// GPU share. `samples_done` advances only by whole
/// sub-batches that cover every pixel, so a partial share would leave samples missing from
/// a picture that counts them. A discarded sub-batch also never blends a split: the wait
/// for permits is not CPU tracing time.
///
/// # One core reserved for the GPU submitter
///
/// When `cpu_share > 0` both engines run concurrently, and the CPU tracer gets `threads`
/// minus one (see [`cpu_threads_beside_gpu`]). The submitter thread must poll the GPU. If
/// every core is tracing, it gets descheduled, and the EMA would read the wait as a slow
/// GPU and push more work onto the CPU. That loop would starve the GPU on many-core
/// machines. A GPU-only batch or a GPU-declined retrace has no concurrent dispatch to
/// protect, so it uses every core.
///
/// # Reused buffers
///
/// The summed radiance lands in `bufs.sum` and the GPU's share is staged in `bufs.gpu`.
/// Both are re-zeroed here, since the backends add into their buffer, but keep their
/// capacity. This avoids allocating two full-frame buffers (about 25 MB each at 1080p) on
/// every sub-batch.
/// Returns `Ok(false)` for a discarded (cancelled) sub-batch; `bufs.sum` is then unspecified.
///
/// # Errors
///
/// [`KitError::Camera`] when `input.scene` has no valid camera, [`KitError::Material`] when its
/// traced material cannot be prepared; nothing is traced then.
///
/// `input.tray` is the request's resolved Stone Shadow and Tray Reflection. The caller holds
/// it for every sub-batch and it is never rebuilt here.
pub fn hybrid_trace_into(
    gpu: &GpuBackend,
    input: HybridInput<'_>,
    gpu_frac: &mut Option<f64>,
    bufs: &mut HybridBuffers,
) -> Result<bool, KitError> {
    let HybridInput {
        scene,
        range: SampleSpan {
            first_sample,
            samples,
        },
        threads,
        cancel,
        tray,
        prepared,
        rows,
    } = input;
    let width = scene.width;
    let height = scene.height;
    let pixel_count = width as usize * height as usize;
    #[cfg(test)]
    bufs.shares.clear();
    let buffer = &mut bufs.sum;
    let share_engine = RequestShare {
        gpu,
        #[cfg(test)]
        double: bufs.host_double.then_some(CpuTwin {
            scene,
            mode: Twin::Traces,
        }),
    };
    buffer.clear();
    buffer.resize(pixel_count, Vec3::ZERO);
    if samples == 0 || width == 0 || height == 0 {
        return Ok(true);
    }

    // A cached `Split` decision is keyed by hardware, not geometry, so it can arrive here
    // for a scene the GPU cannot trace (see `scene_uses_gpu`): drop it and go CPU-only.
    if !share_engine.traces(scene) {
        *gpu_frac = None;
    }
    let frac = gpu_frac.unwrap_or(0.0);
    let gpu_share = round_to_u32(f64::from(samples) * frac, samples);
    let cpu_share = samples - gpu_share;

    let camera = scene_camera(scene)?;
    // The studio rig, or the HDR map the request path resolved -- see
    // `crate::assets::resolved_hdr_map`.
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);
    // What both engines read of the scene: the request's own, or built here once for the
    // sub-batch (the GPU half and the CPU half share it).
    let (owned_trace, owned_zones, owned_kit);
    let prep = if let Some(kit) = prepared {
        kit
    } else {
        owned_trace = PreparedTrace::new(scene);
        owned_zones = build_zones(&owned_trace)?;
        owned_kit = CpuKit::unpooled(&owned_trace, &owned_zones).counting(rows);
        &owned_kit
    };

    if gpu_share == 0 {
        let done = trace_prepared_timed(
            prep,
            SampleSpan::new(first_sample, samples),
            threads,
            &camera,
            environment,
            buffer.as_mut_slice(),
            cancel,
        )
        .done;
        if done {
            bufs.engines.cpu += u64::from(samples);
            #[cfg(test)]
            bufs.shares
                .push(EngineRange::new(Engine::Cpu, first_sample, samples));
        }
        return Ok(done);
    }

    #[cfg(test)]
    let ran = RefCell::new(Vec::new());
    let batch = SplitBatch {
        gpu: &share_engine,
        prep,
        camera: &camera,
        environment,
        first_sample,
        threads,
        gpu_share,
        cpu_share,
        frac,
        cancel,
        #[cfg(test)]
        hooks: SplitHooks {
            ran: Some(&ran),
            ..SplitHooks::default()
        },
    };
    Ok(match batch.run_counted(buffer, &mut bufs.gpu, gpu_frac) {
        Some(landed) => {
            bufs.engines.gpu += u64::from(landed.gpu);
            bufs.engines.cpu += u64::from(landed.cpu);
            #[cfg(test)]
            bufs.shares.extend(ran.take());
            true
        }
        None => false,
    })
}

/// The engine of a request's GPU shares: its backend, or in tests the CPU twin the request asks
/// for.
struct RequestShare<'a> {
    gpu: &'a GpuBackend,
    #[cfg(test)]
    double: Option<CpuTwin<'a>>,
}

impl RequestShare<'_> {
    /// Whether this engine can trace a share of `scene`.
    fn traces(&self, scene: &pleochroma_net::SceneState) -> bool {
        #[cfg(test)]
        if self.double.is_some() {
            return true;
        }
        scene_uses_gpu(scene, self.gpu)
    }
}

impl GpuShare for RequestShare<'_> {
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        #[cfg(test)]
        if let Some(double) = &self.double {
            return double.accumulate(share, out, cancel, lost);
        }
        GpuShare::accumulate(self.gpu, share, out, cancel, lost)
    }
}

/// How many samples each engine traced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EngineSamples<T = u32> {
    /// Samples the GPU traced.
    pub gpu: T,
    /// Samples the CPU traced (a declined GPU share retraced on the CPU counts here).
    pub cpu: T,
}

/// The two full-frame buffers one hybrid sub-batch needs, kept across sub-batches by
/// [`hybrid_trace_into`]'s caller so they are allocated once per job, not once per ~100 ms.
#[derive(Default)]
pub struct HybridBuffers {
    /// The sub-batch's summed radiance (CPU share plus GPU share) after a successful call.
    pub sum: Vec<Vec3>,
    /// Staging for the GPU's share before it is added into `sum`.
    gpu: Vec<Vec3>,
    /// What each engine traced over every accepted sub-batch so far (a discarded one counts
    /// nothing): the tracer's own statistics of how the work was split.
    pub engines: EngineSamples<u64>,
    /// The ranges the last accepted sub-batch's engines traced (empty for a discarded one).
    #[cfg(test)]
    pub(crate) shares: Vec<EngineRange>,
    /// Traces the GPU's shares on the CPU twin, for a request that asks for it.
    #[cfg(test)]
    pub(crate) host_double: bool,
}

/// Test controls and observations of one split dispatch.
#[cfg(test)]
#[derive(Clone, Copy, Default)]
pub(super) struct SplitHooks<'a> {
    /// Replaces the measured times, `(GPU, CPU)`, once each engine has returned.
    times: Option<(Duration, Duration)>,
    /// Runs on the calling thread before the CPU share asks for permits, with its range.
    on_cpu_start: Option<&'a dyn Fn(u32, u32)>,
    /// Takes the ranges of the accepted shares.
    ran: Option<&'a RefCell<Vec<EngineRange>>>,
}

/// What the GPU half of a sub-batch is asked to trace.
pub(super) struct GpuShareRange<'a, 'b, 's> {
    pub(super) scene: &'a GpuSceneRef<'b>,
    pub(super) tools: &'a [ToolPrimitive],
    pub(super) surface: &'a SurfaceScene<'s>,
    pub(super) first_sample: u32,
    pub(super) samples: u32,
}

/// The engine that traces the GPU's share of a sub-batch: the real [`GpuBackend`], or a test
/// double that traces on the CPU and can be told to decline or to cancel, so the split, the
/// decline retrace and the cancel discard are testable without an adapter.
pub(super) trait GpuShare: Sync {
    /// Adds the share's samples into `out` like
    /// `GpuBackend::try_accumulate_geom_surface_cancellable`: `Done` adds them and merges what
    /// the share lost to failed crystal boundary solves into `lost`, `Declined` and `Cancelled`
    /// add nothing to either.
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate;

    /// The `(GPU, CPU)` times the calibration probe reads for this engine, given the `measured`
    /// time of its timed sample: the measured time and, as `None`, the CPU's own measurement. A
    /// test double states both.
    fn probe_times(&self, measured: Duration) -> (Duration, Option<Duration>) {
        (measured, None)
    }
}

impl GpuShare for GpuBackend {
    fn accumulate(
        &self,
        share: GpuShareRange<'_, '_, '_>,
        out: &mut [Vec3],
        cancel: &AtomicBool,
        lost: &mut FrameSolveReport,
    ) -> GpuAccumulate {
        self.try_accumulate_geom_surface_cancellable(
            pleochroma::renderer::gpu_backend::GpuPass {
                scene: share.scene,
                tools: share.tools,
                surface: share.surface,
                sample_offset: share.first_sample,
                spp: share.samples,
            },
            out,
            cancel,
            lost,
        )
    }
}

/// The fixed inputs of one sub-batch that really splits across both engines
/// (`gpu_share > 0`), bundled so [`Self::run`] stays within the argument-count limit.
struct SplitBatch<'a, G: GpuShare> {
    gpu: &'a G,
    /// What both engines read of the scene, built once.
    prep: &'a CpuKit<'a>,
    camera: &'a Camera,
    environment: EnvironmentSource<'a>,
    first_sample: u32,
    threads: usize,
    gpu_share: u32,
    cpu_share: u32,
    /// The `gpu_frac` this batch's shares were cut from, blended with the measurement.
    frac: f64,
    cancel: &'a AtomicBool,
    #[cfg(test)]
    hooks: SplitHooks<'a>,
}

/// What a sub-batch does with the outcomes of its two halves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BatchVerdict {
    /// A half did not complete: drop the whole sub-batch (`false`).
    Discard,
    /// The GPU declined: trace its share on the CPU and stop offering it work.
    RetraceGpuShare,
    /// Both halves completed: add the GPU's share and blend the measured split.
    Accept,
}

/// The one rule that turns the two halves' outcomes into a verdict.
///
/// `cpu_traced` is `false` when the CPU share was cancelled (`trace_into` returned `false`:
/// `cancel` fired while it queued for CPU permits or between rows). Its rows in the buffer
/// are missing or partial and are never blended or counted, so the sub-batch is discarded
/// whatever the GPU did, also when the GPU declined (the retrace would report a sub-batch
/// without the CPU share).
const fn batch_verdict(cpu_traced: bool, gpu: GpuAccumulate) -> BatchVerdict {
    if !cpu_traced {
        return BatchVerdict::Discard;
    }
    match gpu {
        GpuAccumulate::Cancelled => BatchVerdict::Discard,
        GpuAccumulate::Declined(_) | GpuAccumulate::Refused(_) => BatchVerdict::RetraceGpuShare,
        GpuAccumulate::Done => BatchVerdict::Accept,
    }
}

impl<G: GpuShare> SplitBatch<'_, G> {
    /// Dispatches both shares, adds the GPU's into `buffer` and blends the measured split
    /// into `*gpu_frac`; a mid-dispatch GPU decline retraces its share on the CPU and clears
    /// `*gpu_frac`, a cancellation (of either share) discards the batch (`false`).
    #[cfg(test)]
    fn run(
        &self,
        buffer: &mut [Vec3],
        gpu_buf: &mut Vec<Vec3>,
        gpu_frac: &mut Option<f64>,
    ) -> bool {
        self.run_counted(buffer, gpu_buf, gpu_frac).is_some()
    }

    /// [`Self::run`] that says how many samples each engine traced for the accepted sub-batch
    /// (`None` for a discarded one).
    fn run_counted(
        &self,
        buffer: &mut [Vec3],
        gpu_buf: &mut Vec<Vec3>,
        gpu_frac: &mut Option<f64>,
    ) -> Option<EngineSamples> {
        let scene = self.prep.scene();
        let pixel_count = scene.width as usize * scene.height as usize;
        let gpu_scene = self.prep.gpu_scene(self.camera, self.environment);
        gpu_buf.clear();
        gpu_buf.resize(pixel_count, Vec3::ZERO);

        let dispatched = self.dispatch(&gpu_scene, &mut *buffer, gpu_buf.as_mut_slice());
        match batch_verdict(dispatched.cpu_traced, dispatched.gpu) {
            BatchVerdict::Discard => None,
            BatchVerdict::RetraceGpuShare => {
                if !self.retrace_gpu_share(buffer, gpu_frac) {
                    return None;
                }
                // The retrace noted its own range; the CPU share beside it counts too.
                #[cfg(test)]
                self.note_ran(dispatched.ran.iter().filter(|r| r.engine == Engine::Cpu));
                Some(EngineSamples {
                    gpu: 0,
                    cpu: self.gpu_share + self.cpu_share,
                })
            }
            BatchVerdict::Accept => {
                #[cfg(test)]
                self.note_ran(dispatched.ran.iter());
                for (b, g) in buffer.iter_mut().zip(gpu_buf.iter()) {
                    *b += *g;
                }
                self.prep.add_gpu_lost(dispatched.gpu_lost);
                if self.cpu_share > 0 {
                    *gpu_frac = Some(blend_gpu_frac(
                        self.frac,
                        self.gpu_share,
                        self.cpu_share,
                        dispatched.gpu_elapsed,
                        dispatched.cpu_elapsed,
                    ));
                }
                Some(EngineSamples {
                    gpu: self.gpu_share,
                    cpu: self.cpu_share,
                })
            }
        }
    }

    /// Runs the GPU share alone (`cpu_share == 0`) or both shares concurrently.
    fn dispatch(
        &self,
        gpu_scene: &GpuSceneRef<'_>,
        buffer: &mut [Vec3],
        gpu_buf: &mut [Vec3],
    ) -> Dispatched {
        let scene = self.prep.scene();
        if self.cpu_share == 0 {
            let surface = self.prep.surface_scene();
            let start = Instant::now();
            let mut gpu_lost = FrameSolveReport::default();
            let gpu = self.gpu.accumulate(
                GpuShareRange {
                    scene: gpu_scene,
                    tools: &scene.tools,
                    surface: &surface,
                    first_sample: self.first_sample,
                    samples: self.gpu_share,
                },
                gpu_buf,
                self.cancel,
                &mut gpu_lost,
            );
            return Dispatched {
                gpu,
                gpu_lost,
                gpu_elapsed: start.elapsed(),
                cpu_elapsed: Duration::ZERO,
                cpu_traced: true,
                #[cfg(test)]
                ran: vec![EngineRange::new(
                    Engine::Gpu,
                    self.first_sample,
                    self.gpu_share,
                )],
            };
        }
        // See "One core reserved for the GPU submitter" on `hybrid_trace_into`.
        let mut cpu = CpuShare {
            prep: self.prep,
            first_sample: self.first_sample + self.gpu_share,
            samples: self.cpu_share,
            threads: cpu_threads_beside_gpu(self.threads),
            buffer,
            #[cfg(test)]
            hooks: self.hooks,
        };
        let half = GpuHalf {
            gpu: self.gpu,
            scene: gpu_scene,
            first_sample: self.first_sample,
            share: self.gpu_share,
            buffer: gpu_buf,
            #[cfg(test)]
            fixed_time: self.hooks.times.map(|(gpu, _)| gpu),
        };
        dispatch_concurrently(half, &mut cpu, self.cancel)
    }

    /// Retraces the GPU's share on the CPU so the sample count stays exact, and stops
    /// offering the GPU work. A `false` return means `cancel` fired while queued for CPU
    /// permits or between rows: the sub-batch is discarded like a GPU cancellation, rather
    /// than reporting a buffer that lacks part of the retraced share.
    fn retrace_gpu_share(&self, buffer: &mut [Vec3], gpu_frac: &mut Option<f64>) -> bool {
        if !trace_prepared_timed(
            self.prep,
            SampleSpan::new(self.first_sample, self.gpu_share),
            self.threads,
            self.camera,
            self.environment,
            buffer,
            self.cancel,
        )
        .done
        {
            return false;
        }
        #[cfg(test)]
        self.note_ran(std::iter::once(&EngineRange::new(
            Engine::Cpu,
            self.first_sample,
            self.gpu_share,
        )));
        *gpu_frac = None;
        true
    }

    /// Records accepted ranges for the test that watches this dispatch.
    #[cfg(test)]
    fn note_ran<'r>(&self, ranges: impl Iterator<Item = &'r EngineRange>) {
        if let Some(ran) = self.hooks.ran {
            ran.borrow_mut().extend(ranges.copied());
        }
    }
}

/// What one dispatch of a sub-batch produced.
struct Dispatched {
    /// What the GPU share ended as.
    gpu: GpuAccumulate,
    /// What a finished GPU share lost to failed crystal boundary solves.
    gpu_lost: FrameSolveReport,
    /// The GPU share's own wall time.
    gpu_elapsed: Duration,
    /// The CPU share's own wall time (zero without a CPU share).
    cpu_elapsed: Duration,
    /// Whether the CPU share ran to the end (`true` without a CPU share); `false` means it
    /// was cancelled and its rows in the buffer are missing or partial.
    cpu_traced: bool,
    /// The ranges the engines were called with.
    #[cfg(test)]
    ran: Vec<EngineRange>,
}

/// The CPU half of one concurrent hybrid sub-batch -- the upper, disjoint sample
/// sub-range [`hybrid_trace_into`] hands to [`dispatch_concurrently`] while the GPU traces
/// the lower one.
struct CpuShare<'a> {
    prep: &'a CpuKit<'a>,
    first_sample: u32,
    samples: u32,
    threads: usize,
    buffer: &'a mut [Vec3],
    #[cfg(test)]
    hooks: SplitHooks<'a>,
}

/// The GPU half of one concurrent hybrid sub-batch: the lower sample sub-range, traced
/// into its own staging buffer.
struct GpuHalf<'a, 'b, G: GpuShare> {
    gpu: &'a G,
    scene: &'a GpuSceneRef<'b>,
    first_sample: u32,
    share: u32,
    buffer: &'a mut [Vec3],
    /// Replaces the measured time of the share once the engine has returned.
    #[cfg(test)]
    fixed_time: Option<Duration>,
}

/// Runs the GPU half on a helper thread while the calling thread traces `cpu`'s own share.
///
/// When the system refuses the thread, the calling thread runs both, one after the other.
/// Returns the GPU outcome, each engine's wall time (measured independently so
/// [`blend_gpu_frac`] compares real throughputs rather than the join's slower half) and
/// whether the CPU share ran at all.
///
/// A panic on the GPU thread is re-raised here rather than swallowed: it means a bug,
/// not a device loss (which surfaces as [`GpuAccumulate::Declined`]).
fn dispatch_concurrently<G: GpuShare>(
    half: GpuHalf<'_, '_, G>,
    cpu: &mut CpuShare<'_>,
    cancel: &AtomicBool,
) -> Dispatched {
    let GpuHalf {
        gpu,
        scene: gpu_scene,
        first_sample,
        share,
        buffer: gpu_buf,
        #[cfg(test)]
        fixed_time,
    } = half;
    let prep = cpu.prep;
    // The stone's tools ride with the GPU half of the split, the CPU half reads them from the
    // scene itself.
    let tools = &prep.scene().tools;
    let surface = prep.surface_scene();
    // The CPU half counts its rows on the counter `prep` carries; the GPU half traces no CPU
    // rows (a decline comes back as `GpuAccumulate::Declined`, never as a CPU fallback).
    let aside = move || {
        let start = Instant::now();
        let mut lost = FrameSolveReport::default();
        let outcome = gpu.accumulate(
            GpuShareRange {
                scene: gpu_scene,
                tools,
                surface: &surface,
                first_sample,
                samples: share,
            },
            gpu_buf,
            cancel,
            &mut lost,
        );
        let elapsed = start.elapsed();
        #[cfg(test)]
        let elapsed = fixed_time.unwrap_or(elapsed);
        (outcome, lost, elapsed)
    };
    let here = || {
        // A `false` return means `cancel` fired while queued for CPU permits or between
        // rows: the CPU share is missing or partial, which `batch_verdict` turns into a
        // discarded sub-batch. The time is the tracing only, not the wait for permits.
        #[cfg(test)]
        if let Some(on_start) = cpu.hooks.on_cpu_start {
            on_start(cpu.first_sample, cpu.samples);
        }
        trace_prepared_timed(
            prep,
            SampleSpan::new(cpu.first_sample, cpu.samples),
            cpu.threads,
            gpu_scene.camera,
            gpu_scene.environment,
            &mut *cpu.buffer,
            cancel,
        )
    };
    let ((gpu, gpu_lost, gpu_elapsed), traced) = beside(aside, here);
    let cpu_elapsed = traced.tracing;
    #[cfg(test)]
    let cpu_elapsed = cpu.hooks.times.map_or(cpu_elapsed, |(_, fixed)| fixed);
    Dispatched {
        gpu,
        gpu_lost,
        gpu_elapsed,
        cpu_elapsed,
        cpu_traced: traced.done,
        #[cfg(test)]
        ran: vec![
            EngineRange::new(Engine::Gpu, first_sample, share),
            EngineRange::new(Engine::Cpu, cpu.first_sample, cpu.samples),
        ],
    }
}

/// Blends the just-measured throughput split into the running `gpu_frac` estimate with the
/// 0.7-old/0.3-new EMA.
///
/// Returns `1.0` once the GPU outclasses the CPU so much that splitting no longer pays (see
/// `HYBRID_MAX_GPU_SHARE`). That keeps the decision stable: later calls send everything to
/// the GPU and skip this blend.
fn blend_gpu_frac(
    frac: f64,
    gpu_share: u32,
    cpu_share: u32,
    gpu_elapsed: Duration,
    cpu_elapsed: Duration,
) -> f64 {
    let gpu_rate = f64::from(gpu_share) / gpu_elapsed.as_secs_f64().max(1e-9);
    let cpu_rate = f64::from(cpu_share) / cpu_elapsed.as_secs_f64().max(1e-9);
    let measured_frac = gpu_rate / (gpu_rate + cpu_rate);
    let updated = frac
        .mul_add(BLEND_KEEP_WEIGHT, measured_frac * BLEND_NEW_WEIGHT)
        .clamp(0.0, 1.0);
    if cpu_is_worth_splitting_with(updated) {
        updated
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests;
