//! Hybrid CPU+GPU tracing for one `stream_emit::tracer::run_tracer` job.
//!
//! The GPU and CPU tracers run concurrently over disjoint sample sub-ranges of a batch, whose sums
//! are additive. This differs from [`super::trace_samples_with_gpu_cancellable`], which picks one engine for
//! the whole batch.
//!
//! [`calibrate`] times one real sample per pixel on each engine to seed an initial GPU
//! throughput share. [`hybrid_trace_into`] re-measures its split on every call and blends the
//! result into the running estimate with a 0.7-old/0.3-new exponential moving average, so
//! the split tracks the machine's throughput over a long stream.
//!
//! # Caching the calibration decision
//!
//! [`calibrate`] costs two GPU dispatches and a CPU trace, and its result depends on the
//! resource profile captured by [`JobKey`], not on the request's material or geometry.
//! [`calibrate_cached`] therefore caches the DECISION per [`JobKey`], not the raw
//! measurement, so jobs with the same profile skip the probe. [`finalize_split_cache`]
//! writes each job's final blended `gpu_frac` back when the job ends, so the seed improves
//! across jobs as [`hybrid_trace_into`]'s EMA improves it within one job.

use super::{
    CpuKit, PreparedTrace, SampleSpan, prepared::build_zones, scene_camera, scene_uses_gpu,
    trace_prepared_timed,
};
use crate::{assets::TrayRef, cli::ComputeMode};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{Camera, EnvironmentSource, Estimator, FrameSolveReport},
    renderer::gpu_backend::{GpuAccumulate, GpuBackend},
};
use pleochroma_net::SceneState;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Condvar, LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

mod split;
// Sub-batch splitting lives in `split.rs`; re-exported here.
#[cfg(all(test, feature = "gpu"))]
pub use split::EngineSamples;
use split::{GpuShare, GpuShareRange};
pub use split::{HybridBuffers, hybrid_trace_into};

mod startup;
pub use startup::{calibrate_now, probe_scene};

#[cfg(test)]
pub mod observe;
#[cfg(test)]
pub mod twin;

/// What one hybrid call traces and under which limits: the scene, the sample range, the CPU
/// thread count, the request's cancel flag and its resolved Stone Shadow and Tray Reflection.
/// [`calibrate`], [`calibrate_cached`] and [`hybrid_trace_into`] take the same bundle.
#[derive(Clone, Copy)]
pub struct HybridInput<'a> {
    /// The scene to trace.
    pub scene: &'a SceneState,
    /// The absolute samples to trace.
    pub range: SampleSpan,
    /// The CPU thread count (`0`: every core).
    pub threads: usize,
    /// Raised when the request is cancelled.
    pub cancel: &'a AtomicBool,
    /// The request's resolved Stone Shadow and Tray Reflection; the caller holds it for every
    /// sub-batch and it is never rebuilt here.
    pub tray: TrayRef<'a>,
    /// What the engines read of `scene`, built once by a caller that loops over sub-batches;
    /// `None` builds it for the call (once, shared by both engines).
    pub(crate) prepared: Option<&'a CpuKit<'a>>,
    /// The request's row counter for the kit a call builds itself (`prepared: None`); a kit the
    /// caller holds carries its own ([`CpuKit::counting`]).
    pub rows: super::row_progress::RowCount<'a>,
}

/// `value` rounded to the nearest whole number as a `u32` of at most `max`; a negative or NaN
/// `value` gives `0`. The sample-share arithmetic of the split: no float-to-integer cast, the
/// result is the largest whole number up to `max` that is not above the rounded value.
fn round_to_u32(value: f64, max: u32) -> u32 {
    let rounded = value.round();
    let (mut low, mut high) = (0_u32, max);
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if f64::from(middle) <= rounded {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    low
}

/// Below this many total samples in a `RenderRequest`, hybrid calibration (two extra,
/// otherwise-unnecessary dispatches) costs more than splitting could ever save. Also
/// acts as the floor [`calibrate`] itself needs (three real samples).
pub const HYBRID_MIN_SPP: u32 = 8;

/// How many CPU threads to trace with while a GPU dispatch runs concurrently: every
/// core except one, reserved for the thread that submits and polls the GPU dispatch
/// (see the call site). Never returns 0: a single-core machine still traces its share
/// with something, and the reservation is an optimisation, not a requirement.
fn cpu_threads_beside_gpu(threads: usize) -> usize {
    super::effective_thread_count(threads)
        .saturating_sub(1)
        .max(1)
}

/// Above this GPU throughput share, splitting work with the CPU costs more than it saves,
/// so the job goes GPU-only for the rest of its life.
///
/// Measured on a Vulkan adapter (800x600, 6 bounces) with the GPU about 10x faster than the
/// CPU, a split ran at 0.58x the GPU-only speed. Per-sub-batch synchronisation and the CPU
/// tracer competing with the GPU's submit thread cost more than the split gains. `0.7`
/// admits hybrid only when the CPU is within roughly 2.3x of the GPU, which leaves headroom
/// for that overhead.
pub const HYBRID_MAX_GPU_SHARE: f64 = 0.7;

/// Weight of the running split estimate when a new measurement is blended in.
pub const BLEND_KEEP_WEIGHT: f64 = 0.7;

/// Weight of the just-measured split in that blend; the two weights add up to one.
pub const BLEND_NEW_WEIGHT: f64 = 0.3;

/// Whether a measured GPU share still leaves the CPU enough of a contribution to be
/// worth the synchronisation -- see [`HYBRID_MAX_GPU_SHARE`].
fn cpu_is_worth_splitting_with(gpu_share_frac: f64) -> bool {
    gpu_share_frac < HYBRID_MAX_GPU_SHARE
}

/// What [`calibrate`] found. `GpuDeclined` means the GPU refused the probe, while
/// `GpuDominates` means the [`HYBRID_MAX_GPU_SHARE`] cutoff fired.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CalibrationOutcome {
    /// The GPU offered a share worth splitting for: `(gpu_share_frac, samples_consumed)`.
    Split(f64, u32),
    /// The GPU declined the probe dispatch itself (no adapter, an unsupported
    /// material, or a scene without a valid camera) -- the caller falls back to [`super::trace_samples_with_gpu_cancellable`]'s
    /// either/or behavior for the whole job.
    GpuDeclined,
    /// The GPU accepted the probe, but its measured throughput share meets or exceeds
    /// [`HYBRID_MAX_GPU_SHARE`]. Carries the measured share for logging; the job runs
    /// GPU-only.
    GpuDominates { gpu_share_frac: f64 },
    /// `cancel` was observed set during calibration. A scene can make the 3-sample probe
    /// slow, so it honours cancellation like every other sub-batch.
    ///
    /// `consumed` is how many of the 3 probe samples were traced and already folded into
    /// `out` (0, 1 or 2) with nothing else mixed in. The caller must count them, as with
    /// [`Self::Split`]. A cancelled CPU probe sample is left out whole, so that case reports
    /// the `2` GPU samples.
    Cancelled { consumed: u32 },
}

/// Times one real sample per pixel on each engine (GPU, then CPU) and returns a
/// [`CalibrationOutcome`].
///
/// Spends exactly 3 real samples from the front of `[first_sample, first_sample +
/// samples)` and folds them into `out` like any sub-batch. Requires `samples >= 3`, which
/// callers gating on [`HYBRID_MIN_SPP`] always satisfy.
///
/// The GPU side dispatches two 1-spp samples. The first pays one-time adapter and pipeline
/// warm-up, so only the second is timed, which keeps the estimate a steady-state read.
///
/// `cancel` is checked before each of the 3 probe samples. See
/// [`CalibrationOutcome::Cancelled`] for what `consumed` means.
///
/// `input.tray` is the request's resolved Stone Shadow and Tray Reflection. The probe samples
/// carry it like every other sub-batch.
#[must_use]
pub fn calibrate(gpu: &GpuBackend, input: HybridInput<'_>, out: &mut [Vec3]) -> CalibrationOutcome {
    // A scene the GPU cannot trace (see `scene_uses_gpu`) is CPU-only: there is nothing to
    // calibrate a split against.
    if input.range.samples < 3 || !scene_uses_gpu(input.scene, gpu) {
        return CalibrationOutcome::GpuDeclined;
    }
    calibrate_with(gpu, input, out)
}

/// One GPU sample of the probe. What a finished one lost to failed crystal boundary solves
/// goes to the request's collector with its sums (the caller drops both of a discarded probe).
fn probe_share<G: GpuShare>(
    gpu: &G,
    prep: &CpuKit<'_>,
    share: GpuShareRange<'_, '_, '_>,
    out: &mut [Vec3],
    cancel: &AtomicBool,
) -> GpuAccumulate {
    let mut lost = FrameSolveReport::default();
    let outcome = gpu.accumulate(share, out, cancel, &mut lost);
    prep.add_gpu_lost(lost);
    outcome
}

/// [`calibrate`] past its guards, over any engine that traces the GPU's samples: the real
/// backend, or a test double that traces on the CPU and can decline or cancel, so the probe's
/// outcomes are testable without an adapter.
fn calibrate_with<G: GpuShare>(
    gpu: &G,
    input: HybridInput<'_>,
    out: &mut [Vec3],
) -> CalibrationOutcome {
    let HybridInput {
        scene,
        range: SampleSpan { first_sample, .. },
        threads,
        cancel,
        tray,
        prepared,
        rows,
    } = input;
    if cancel.load(Ordering::Relaxed) {
        return CalibrationOutcome::Cancelled { consumed: 0 };
    }
    // A scene without a valid camera cannot be probed; the CPU path that follows refuses it.
    let Ok(camera) = scene_camera(scene) else {
        return CalibrationOutcome::GpuDeclined;
    };
    // The studio rig, or the HDR map the request path resolved -- see
    // `crate::assets::resolved_hdr_map`.
    let hdr_map = crate::assets::resolved_hdr_map(scene);
    let environment = crate::assets::environment_for(scene, hdr_map.as_deref(), tray, &camera);
    // The request's own, or built here once for the whole probe.
    let (owned_trace, owned_zones, owned_kit);
    let prep = if let Some(kit) = prepared {
        kit
    } else {
        owned_trace = PreparedTrace::new(scene);
        // A material the preparation refuses cannot be probed; the CPU path that follows
        // refuses it.
        let Ok(zones) = build_zones(&owned_trace) else {
            return CalibrationOutcome::GpuDeclined;
        };
        owned_zones = zones;
        owned_kit = CpuKit::unpooled(&owned_trace, &owned_zones).counting(rows);
        &owned_kit
    };
    let gpu_scene = prep.gpu_scene(&camera, environment);
    let surface = prep.surface_scene();
    // Untimed warm-up sample: real and counted, just not the one whose wall-clock cost
    // feeds the split.
    match probe_share(
        gpu,
        prep,
        GpuShareRange {
            scene: &gpu_scene,
            tools: &scene.tools,
            surface: &surface,
            first_sample,
            samples: 1,
        },
        out,
        cancel,
    ) {
        GpuAccumulate::Done => {}
        GpuAccumulate::Declined(reason) => {
            tracing::debug!(reason, "GPU declined the warm-up sample of the calibration");
            return CalibrationOutcome::GpuDeclined;
        }
        GpuAccumulate::Refused(error) => {
            tracing::warn!(%error, "GPU refused the warm-up sample of the calibration");
            return CalibrationOutcome::GpuDeclined;
        }
        // `out` is guaranteed untouched, so `consumed: 0` is exact.
        GpuAccumulate::Cancelled => return CalibrationOutcome::Cancelled { consumed: 0 },
    }
    if cancel.load(Ordering::Relaxed) {
        return CalibrationOutcome::Cancelled { consumed: 1 };
    }

    let start = Instant::now();
    match probe_share(
        gpu,
        prep,
        GpuShareRange {
            scene: &gpu_scene,
            tools: &scene.tools,
            surface: &surface,
            first_sample: first_sample + 1,
            samples: 1,
        },
        out,
        cancel,
    ) {
        GpuAccumulate::Done => {}
        GpuAccumulate::Declined(reason) => {
            tracing::debug!(reason, "GPU declined the timed sample of the calibration");
            return CalibrationOutcome::GpuDeclined;
        }
        GpuAccumulate::Refused(error) => {
            tracing::warn!(%error, "GPU refused the timed sample of the calibration");
            return CalibrationOutcome::GpuDeclined;
        }
        // The warm-up sample already folded into `out`, so `consumed: 1` is exact.
        GpuAccumulate::Cancelled => return CalibrationOutcome::Cancelled { consumed: 1 },
    }
    let (gpu_elapsed, fixed_cpu_time) = gpu.probe_times(start.elapsed());
    let gpu_time = gpu_elapsed.as_secs_f64().max(1e-9);
    if cancel.load(Ordering::Relaxed) {
        return CalibrationOutcome::Cancelled { consumed: 2 };
    }

    cpu_probe(
        prep,
        (SampleSpan::new(first_sample + 2, 1), threads),
        (&camera, environment),
        (out, cancel),
        (gpu_time, fixed_cpu_time),
    )
}

/// The CPU sample of the probe and the outcome of the whole probe given the GPU's `gpu_time`
/// (seconds).
///
/// The sample is traced into a frame of its own and added to `out` only when it is complete, so
/// a cancelled one (`cancel` fired while it queued for CPU permits or between rows) leaves the
/// two GPU samples in `out` bit for bit. The frame is dropped with this call.
///
/// Only the tracing is timed: the wait for CPU permits (another slot of this process tracing) is
/// not CPU speed, and would make this processor look slow. `fixed_time` replaces the measured
/// tracing time where the GPU share states one ([`GpuShare::probe_times`]).
fn cpu_probe(
    prep: &CpuKit<'_>,
    (span, threads): (SampleSpan, usize),
    (camera, environment): (&Camera, EnvironmentSource<'_>),
    (out, cancel): (&mut [Vec3], &AtomicBool),
    (gpu_time, fixed_time): (f64, Option<Duration>),
) -> CalibrationOutcome {
    let mut sample = vec![Vec3::ZERO; out.len()];
    let traced = trace_prepared_timed(
        prep,
        span,
        threads,
        camera,
        environment,
        &mut sample,
        cancel,
    );
    if traced.done {
        for (sum, value) in out.iter_mut().zip(&sample) {
            *sum += *value;
        }
    }
    let cpu_time = fixed_time.unwrap_or(traced.tracing).as_secs_f64().max(1e-9);
    finish_probe(traced.done, gpu_time, cpu_time)
}

/// The outcome of a probe whose two GPU samples are in `out` and were timed at `gpu_time`
/// seconds, and whose CPU sample took `cpu_time` seconds (both at least `1e-9`).
///
/// `cpu_traced` is `false` when the CPU sample was cancelled, either while it queued for CPU
/// permits or between rows. Either way the wait or the cut-short pass is no CPU time, so no split
/// is derived from it, and `out` holds the two GPU samples alone: the probe is
/// `Cancelled { consumed: 2 }`, which [`calibrate_cached`] never caches.
fn finish_probe(cpu_traced: bool, gpu_time: f64, cpu_time: f64) -> CalibrationOutcome {
    if !cpu_traced {
        return CalibrationOutcome::Cancelled { consumed: 2 };
    }
    // GPU share proportional to measured throughput (1/time per engine).
    let frac = (cpu_time / (gpu_time + cpu_time)).clamp(0.0, 1.0);
    // A dominant GPU runs GPU-only, with no split overhead. This returns GpuDominates rather
    // than Split(1.0, 3) so the caller takes the plain path.
    //
    // On this path the three probe samples in `out` are discarded: the caller re-traces the
    // full range from first_sample. That is three samples once per job.
    if !cpu_is_worth_splitting_with(frac) {
        return CalibrationOutcome::GpuDominates {
            gpu_share_frac: frac,
        };
    }
    CalibrationOutcome::Split(frac, 3)
}

/// A resource profile: what a hybrid calibration decision ([`calibrate_cached`]) or a converged
/// sub-batch size (`stream_emit::sizing`) depends on.
///
/// See [`job_key`] for why material, geometry and lighting are left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct JobKey {
    /// [`ComputeMode`]'s discriminant, reduced to a small ordered tag (that type derives
    /// neither `Ord` nor `Hash`) -- see [`compute_mode_tag`].
    compute_mode: u8,
    /// The identity of `gpu`'s adapter ([`adapter_identity`]): a hash of its label, `0` for no
    /// adapter. It is stable across backends, so each Start in the window (a new backend) sees
    /// the decisions measured for the same adapter, and a backend at a reused address can never
    /// inherit the decisions of another adapter.
    gpu_id: u64,
    /// The realized thread count (`0` resolved through [`super::effective_thread_count`]),
    /// so `0` and the machine's actual core count share an entry.
    threads: usize,
    /// `scene.width * scene.height`, bucketed to the power of two at or below it (the floor of
    /// its base-2 logarithm).
    resolution_bucket: u32,
    /// The concave-tool count, bucketed by [`tool_bucket`]. `0` for a stone without tools.
    tool_bucket: u8,
    /// The scene's estimator as a small ordered tag (see [`estimator_tag`]). The two
    /// estimators reach different throughput on both engines.
    estimator: u8,
}

/// Reduces `estimator` to a small, totally-ordered tag for [`JobKey`], since the type derives
/// no `Ord`.
const fn estimator_tag(estimator: Estimator) -> u8 {
    match estimator {
        Estimator::Branching => 0,
        Estimator::ExitCollection => 1,
    }
}

/// The tool-count tag of [`JobKey`]: `0` for no tools, else `1 + floor(log2(count))` (1 tool:
/// 1; 2-3: 2; 4-7: 3; and so on). Stones with a similar tool cost share a calibration.
#[must_use]
pub fn tool_bucket(tool_count: usize) -> u8 {
    if tool_count == 0 {
        0
    } else {
        // `ilog2` of a nonzero usize is below 64, so the sum fits u8.
        u8::try_from(tool_count.ilog2() + 1).unwrap_or(u8::MAX)
    }
}

/// Reduces `mode` to a small, totally-ordered tag for [`JobKey`] -- [`ComputeMode`]
/// itself derives neither `Ord` nor `Hash`, so this is the one place that mapping lives.
const fn compute_mode_tag(mode: ComputeMode) -> u8 {
    match mode {
        ComputeMode::Hybrid => 0,
        ComputeMode::OnlyGpu => 1,
        ComputeMode::OnlyCpu => 2,
    }
}

/// The stable identity of an adapter: an FNV-1a hash of its label, `0` for no adapter.
///
/// A label hashes to a nonzero value, so "no adapter" is never mistaken for a real one.
#[must_use]
pub fn adapter_identity(label: Option<&str>) -> u64 {
    label.map_or(0, |label| {
        let hash = label.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        hash.max(1)
    })
}

/// Builds the [`JobKey`] for `gpu`, `scene`, `threads` and `compute_mode`.
///
/// It is keyed on six things:
/// - `compute_mode`: the three modes reach different throughput, and only `Hybrid`
///   calibrates a split at all.
/// - `gpu`'s adapter ([`adapter_identity`]): a different adapter, or none, has different
///   throughput; a new backend of the same adapter shares its decisions.
/// - the realized `threads` count.
/// - `scene`'s resolution, bucketed to the power of two at or below it. [`calibrate`] includes
///   fixed per-dispatch and per-call overhead, which a small preview amortizes far worse
///   than a full-size frame, so the GPU/CPU ratio shifts with resolution. Bucketing lets
///   nearby sizes share a decision.
/// - `scene`'s concave-tool count ([`tool_bucket`]). The tool carve costs the GPU kernels
///   and the CPU tracer differently, so a split measured on one stone must not seed another.
/// - `scene`'s estimator ([`estimator_tag`]). The two estimators cost the engines
///   differently.
///
/// Material, planes, lighting, environment and the sampled range are not keyed. They shift
/// both engines' per-sample cost together, not their relative split. [`calibrate`] and
/// `stream_emit`'s adaptive ramp re-measure per job anyway, so a wrong guess self-corrects
/// within one job.
#[must_use]
pub fn job_key(
    gpu: &GpuBackend,
    scene: &SceneState,
    threads: usize,
    compute_mode: ComputeMode,
) -> JobKey {
    let pixels = u64::from(scene.width) * u64::from(scene.height);
    JobKey {
        compute_mode: compute_mode_tag(compute_mode),
        gpu_id: adapter_identity(gpu.adapter_label().as_deref()),
        threads: super::effective_thread_count(threads),
        resolution_bucket: pixels.max(1).ilog2(),
        tool_bucket: tool_bucket(scene.tools.len()),
        estimator: estimator_tag(scene.estimator),
    }
}

/// What [`calibrate_cached`]'s cache stores per [`JobKey`]: the DECISION a job starts from,
/// not the raw measurement. It never holds [`CalibrationOutcome::GpuDeclined`], since a
/// decline can depend on the request's material, or `Cancelled`, which is not a decision.
#[derive(Debug, Clone, Copy, PartialEq)]
enum CachedDecision {
    /// [`CalibrationOutcome::GpuDominates`] fired: this resource profile's GPU share
    /// meets or exceeds [`HYBRID_MAX_GPU_SHARE`], so later jobs should skip straight to
    /// the single-engine path without probing again. One contended moment must not pin a
    /// machine to the GPU for the process lifetime, so the decision is checked again at the
    /// first job after [`GPU_ONLY_RECHECK`] (see [`cached_decision`]).
    GpuOnly {
        /// When the decision was made.
        since: Instant,
    },
    /// [`CalibrationOutcome::Split`] fired: later jobs should seed `gpu_frac` at this
    /// value rather than probing from scratch. Kept fresh by [`finalize_split_cache`] as
    /// each job's own EMA blend improves on it.
    Split {
        /// The seed a new job's `gpu_frac` should start from.
        gpu_frac: f64,
    },
}

/// The process-wide cache [`calibrate_cached`] reads and writes -- a `BTreeMap` (not a
/// hash map) purely to keep iteration/debug output deterministic; lookups are by exact
/// key equality either way, not by iteration order.
static CALIBRATION_CACHE: LazyLock<Mutex<BTreeMap<JobKey, CachedDecision>>> =
    LazyLock::new(|| Mutex::new(BTreeMap::new()));

/// How long a cached GPU-only decision stands before the next job probes again.
const GPU_ONLY_RECHECK: Duration = Duration::from_mins(5);

/// The cached decision for `key` at time `now`. A GPU-only decision older than
/// [`GPU_ONLY_RECHECK`] is removed and reads as absent, so the caller probes again.
fn cached_decision(key: &JobKey, now: Instant) -> Option<CachedDecision> {
    let mut cache = crate::blocks::lock::lock(&CALIBRATION_CACHE);
    let decision = cache.get(key).copied();
    let expired = matches!(
        decision,
        Some(CachedDecision::GpuOnly { since })
            if now.saturating_duration_since(since) >= GPU_ONLY_RECHECK
    );
    if expired {
        cache.remove(key);
    }
    drop(cache);
    if expired { None } else { decision }
}

/// The keys being calibrated right now, with the condition that wakes their waiters. A slot
/// that wants a key another slot is probing waits for that probe and reads its decision,
/// instead of probing at the same time and timing the other's tracing as its own.
static CALIBRATING: LazyLock<(Mutex<BTreeSet<JobKey>>, Condvar)> =
    LazyLock::new(|| (Mutex::new(BTreeSet::new()), Condvar::new()));

/// How often a waiter for another slot's probe looks at its own `cancel`.
const CALIBRATION_WAIT_POLL: Duration = Duration::from_millis(50);

/// The claim on probing one key; releases it and wakes the waiters when dropped.
struct CalibrationClaim(JobKey);

impl CalibrationClaim {
    /// Claims `key`, or waits until the slot that holds it has finished. Returns `None` if
    /// `cancel` fired while waiting. After a wait the caller reads the cache again, and
    /// probes only when the other probe left no decision.
    fn take(key: JobKey, cancel: &AtomicBool) -> Option<Self> {
        let (lock, freed) = &*CALIBRATING;
        let mut busy = crate::blocks::lock::lock(lock);
        while busy.contains(&key) {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            busy = crate::blocks::lock::wait_timeout(freed, busy, CALIBRATION_WAIT_POLL).0;
        }
        busy.insert(key);
        drop(busy);
        Some(Self(key))
    }
}

impl Drop for CalibrationClaim {
    fn drop(&mut self) {
        let (lock, freed) = &*CALIBRATING;
        crate::blocks::lock::lock(lock).remove(&self.0);
        freed.notify_all();
    }
}

/// What [`calibrate_cached`] decided. Mirrors [`CalibrationOutcome`]'s payloads, but
/// `consumed` is always `0` on a cache hit: a hit skips [`calibrate`]'s 3-sample probe
/// entirely, so there is nothing to fold into `out`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CachedCalibration {
    /// Take the hybrid split path, seeded at `gpu_frac`. `consumed` probe samples (`3` on
    /// a fresh calibration, `0` on a cache hit) are already folded into `out`.
    Split {
        /// The initial `gpu_frac` the caller's sub-batch loop should start from.
        gpu_frac: f64,
        /// Real probe samples already folded into `out` -- fold this into the caller's
        /// own `produced` count exactly as [`CalibrationOutcome::Split`]'s `consumed` is.
        consumed: u32,
    },
    /// Take the single-engine (GPU-only) path for this whole job -- either a fresh
    /// [`CalibrationOutcome::GpuDominates`] or a cached [`CachedDecision::GpuOnly`].
    /// `consumed` is always `0` (see this enum's own doc comment).
    GpuOnly {
        /// Always `0` -- kept for symmetry with the other variants' fold-in contract.
        consumed: u32,
    },
    /// The GPU declined the probe itself, or there weren't enough samples to probe with.
    /// Never cached (see [`CachedDecision`]'s own doc comment), so this only ever comes
    /// from a fresh [`calibrate`] call.
    GpuDeclined,
    /// `cancel` fired mid-probe; `consumed` real samples (`0..=2`) already folded into
    /// `out`. Never produced on a cache hit -- a hit dispatches nothing, so nothing can
    /// cancel mid-probe.
    Cancelled {
        /// Real probe samples already folded into `out` before `cancel` fired.
        consumed: u32,
    },
}

/// Wraps [`calibrate`] with a process-wide cache of the calibration DECISION per [`JobKey`].
///
/// A cache hit skips the 3-sample probe and returns the cached split or GPU-only choice, so jobs
/// with the same resource profile pay the probe once.
///
/// `key` must be the result of [`job_key`] for the same `gpu`, `scene`, `threads` and
/// `compute_mode`. It is passed in so the caller builds it once and reuses it for
/// [`finalize_split_cache`].
///
/// `range` bundles `first_sample` and `samples`. Only `range.samples` (`>= 3`) matters to
/// the probe.
///
/// The decision is logged at `info` when a [`JobKey`] is calibrated, and at `debug` on
/// each later cache hit.
///
/// `input` goes to [`calibrate`] as it is, tray included.
#[must_use]
pub fn calibrate_cached(
    key: JobKey,
    gpu: &GpuBackend,
    input: HybridInput<'_>,
    out: &mut [Vec3],
) -> CachedCalibration {
    cached_or_probed(key, input.cancel, || calibrate(gpu, input, out))
}

/// The cached decision for `key`, or the outcome of `probe`, run under the key's claim and
/// settled into the cache.
fn cached_or_probed(
    key: JobKey,
    cancel: &AtomicBool,
    probe: impl FnOnce() -> CalibrationOutcome,
) -> CachedCalibration {
    if let Some(hit) = cache_hit(&key) {
        return hit;
    }
    // One probe per key at a time: a slot that finds the key being probed waits for it and
    // takes its decision, so two probes never time each other's tracing.
    let Some(_claim) = CalibrationClaim::take(key, cancel) else {
        return CachedCalibration::Cancelled { consumed: 0 };
    };
    if let Some(hit) = cache_hit(&key) {
        return hit;
    }
    settle_calibration(key, probe())
}

/// [`calibrate_cached`] with the samples of a test's GPU share instead of an adapter's.
#[cfg(test)]
pub fn calibrate_fixed_cached(
    key: JobKey,
    gpu: &twin::FixedGpu,
    input: HybridInput<'_>,
    out: &mut [Vec3],
) -> CachedCalibration {
    cached_or_probed(key, input.cancel, || calibrate_with(gpu, input, out))
}

/// Whether the cache holds a decision for `key`.
#[cfg(test)]
pub fn is_cached_for_test(key: &JobKey) -> bool {
    crate::blocks::lock::lock(&CALIBRATION_CACHE).contains_key(key)
}

/// The cached decision for `key` as a [`CachedCalibration`] with nothing consumed, if any.
fn cache_hit(key: &JobKey) -> Option<CachedCalibration> {
    let decision = cached_decision(key, Instant::now())?;
    tracing::debug!(
        ?key,
        ?decision,
        "hybrid split: cache hit, reusing calibration decision"
    );
    Some(match decision {
        CachedDecision::GpuOnly { .. } => CachedCalibration::GpuOnly { consumed: 0 },
        CachedDecision::Split { gpu_frac } => CachedCalibration::Split {
            gpu_frac,
            consumed: 0,
        },
    })
}

/// Turns a fresh probe's `outcome` into what the caller gets, and caches the decision it
/// carries: a `Split` or a dominating GPU. A decline and a `Cancelled` probe are never cached
/// (a cancelled probe measured nothing, or a wait for permits, and no decision).
fn settle_calibration(key: JobKey, outcome: CalibrationOutcome) -> CachedCalibration {
    match outcome {
        CalibrationOutcome::Split(gpu_frac, consumed) => {
            crate::blocks::lock::lock(&CALIBRATION_CACHE)
                .insert(key, CachedDecision::Split { gpu_frac });
            tracing::info!(
                ?key,
                gpu_frac,
                "hybrid split: calibrated and cached a new decision"
            );
            CachedCalibration::Split { gpu_frac, consumed }
        }
        CalibrationOutcome::GpuDominates { gpu_share_frac } => {
            crate::blocks::lock::lock(&CALIBRATION_CACHE).insert(
                key,
                CachedDecision::GpuOnly {
                    since: Instant::now(),
                },
            );
            tracing::info!(
                ?key,
                gpu_share_pct = gpu_share_frac * 100.0,
                "hybrid CPU+GPU split declined: measured GPU share exceeds the hybrid \
                 cutoff, so this job runs GPU-only (splitting measured slower on this \
                 hardware) -- cached for this resource profile"
            );
            CachedCalibration::GpuOnly { consumed: 0 }
        }
        CalibrationOutcome::GpuDeclined => CachedCalibration::GpuDeclined,
        CalibrationOutcome::Cancelled { consumed } => CachedCalibration::Cancelled { consumed },
    }
}

/// Writes back what a job that ran on the hybrid split path converged to, when the job ends.
///
/// Callers invoke it only after [`calibrate_cached`] returned `Split` for the job, not for
/// `GpuOnly`, `GpuDeclined`, `Cancelled`, or the `OnlyGpu` and `OnlyCpu` modes. See
/// `stream_emit::tracer::run_tracer`.
///
/// `Some(frac)`: the job ended still on a live split. The cache gets this job's final
/// EMA-blended fraction (see [`hybrid_trace_into`]), so the next job seeds from it.
///
/// `None`: the GPU declined mid-job (device loss, where [`hybrid_trace_into`] clears `gpu_frac`
/// on [`GpuAccumulate::Declined`]), and the job fell back to CPU-only. The cached decision
/// is evicted rather than overwritten with a stale split, so the next job recalibrates.
pub fn finalize_split_cache(key: JobKey, gpu_frac: Option<f64>) {
    let mut cache = crate::blocks::lock::lock(&CALIBRATION_CACHE);
    match gpu_frac {
        // The blend reached the cutoff (`blend_gpu_frac` returns `1.0`): the job went GPU-only,
        // so it is stored as the GPU-only decision, which is checked again after
        // `GPU_ONLY_RECHECK`, not as a split that nothing would ever question.
        Some(frac) if !cpu_is_worth_splitting_with(frac) => {
            cache.insert(
                key,
                CachedDecision::GpuOnly {
                    since: Instant::now(),
                },
            );
        }
        Some(frac) => {
            cache.insert(key, CachedDecision::Split { gpu_frac: frac });
        }
        None => {
            cache.remove(&key);
        }
    }
}

/// Seeds the cache with a split at `gpu_frac` for `key`, so the next hybrid job starts on the
/// split path without probing (the probe's outcome depends on the machine).
#[cfg(test)]
pub fn seed_split_for_test(key: JobKey, gpu_frac: f64) {
    crate::blocks::lock::lock(&CALIBRATION_CACHE).insert(key, CachedDecision::Split { gpu_frac });
}

#[cfg(test)]
mod tests;
