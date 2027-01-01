//! The tracer entry points of the `render` and `serve` paths, starting with
//! [`trace_samples_with_gpu_cancellable`].
//!
//! They trace an explicit `[first_sample, first_sample + samples)` range across a whole
//! frame and returns the summed (never averaged) per-pixel XYZ radiance -- exactly what
//! a caller accumulating contributions from multiple workers needs to add into its own
//! running total. See `pleochroma_net`'s crate docs for why sample-index partitioning
//! (not screen-space tiling) is what makes that additive.
//!
//! # Keeping the sample draws in sync with the viewer
//!
//! The per-sample seed and jitter draws come from `pleochroma`'s `sample_draws`, the one
//! formula the viewer's renderers use too. It is a function of `(global_pixel_idx,
//! sample_num)` alone, `sample_num` being the absolute sample index, never a batch-relative
//! offset: that is what makes a remote worker's range match the viewer's numbers for the same
//! range. A second copy of the formula would drift silently into a wrong but plausible image.
//!
//! # A process-wide permit pool bounds CPU-tracer threads across connections
//!
//! Every request spawns its own tracer threads, so concurrent requests would each ask for the
//! whole machine and fight over the same cores. `THREAD_PERMITS` (in `permits.rs`) caps the total: a
//! pool sized to `effective_thread_count(0)`, from which every [`trace_prepared_timed`] call takes its
//! thread count before its `thread::scope` and returns it right after. A request asking for more than
//! the pool holds is clamped to the pool's capacity (see `ThreadPermits::acquire`), so it never
//! waits for permits that could not all be free at once. Permits are held per `trace_prepared_timed`
//! call (one sub-batch), and waiters are served first in, first out, so a large request is neither
//! starved by small ones nor starves them.
//!
//! The GPU submitter thread takes no permits: it is not a CPU tracer, and the core it needs is
//! already left out of the CPU request by [`hybrid::cpu_threads_beside_gpu`].

use glam::Vec3;
use pleochroma::optics::raytracer::{
    Camera, CameraError, DEFAULT_FOV_DEG, EnvironmentSource, FacetFinish, FrameSolveReport,
    StudioLights, add_finite_sample, pixel_rotations, sample_draws,
    surface::SurfaceScene,
    transport::{PreparedMaterial, TraceRay, TraceRequest, trace_spectral_ray_prepared_reported},
};
use pleochroma_net::SceneState;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use whitted::TraceOutcome;

use pleochroma::{
    geometry::StoneGeometry,
    renderer::gpu_backend::{GpuBackend, GpuRouteDecline, scene_routes_to_gpu_with_tools},
};

use crate::assets::TrayRef;

/// The reason of a scene the GPU is not asked to trace (the compute mode, the scene's features).
const DECLINE_SCENE_ON_CPU: &str = "The scene is traced on the CPU";

/// The absolute sample indices `[first_sample, first_sample + samples)` one tracer call
/// covers: a plain argument bundle for the tracing functions here.
///
/// Not the scheduler's `pleochroma_dispatch::SampleRange`: that type is validated (its end
/// fits `u32`) because the pool does arithmetic on it. The tracers only count up from
/// `first_sample` with wrapping adds, and a request's range was validated when it was
/// accepted, so they take the two numbers as they come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleSpan {
    /// The first absolute sample index.
    pub first_sample: u32,
    /// How many samples, starting at `first_sample`.
    pub samples: u32,
}

impl SampleSpan {
    /// `[first_sample, first_sample + samples)`.
    #[must_use]
    pub const fn new(first_sample: u32, samples: u32) -> Self {
        Self {
            first_sample,
            samples,
        }
    }
}

/// The absolute index of the sample `offset` places after `first_sample`.
///
/// The one definition both CPU tracers use (this module's row tracer and the live pass), so
/// the same absolute sample draws the same numbers in both. It wraps like the tracers always
/// have; a request's range is validated to stay below `u32::MAX` long before it gets here.
#[must_use]
pub(crate) const fn absolute_sample(first_sample: u32, offset: u32) -> u32 {
    first_sample.wrapping_add(offset)
}

pub(crate) mod dispatch;
pub(crate) use dispatch::{Frame, trace_samples_with_gpu_prepared};
pub(crate) mod hybrid;
pub use hybrid::{BLEND_KEEP_WEIGHT, BLEND_NEW_WEIGHT, HYBRID_MAX_GPU_SHARE};
#[cfg(feature = "adaptive-sampling")]
pub(crate) mod live;
#[cfg(feature = "adaptive-sampling")]
pub(crate) mod live_cache;
mod permits;
pub(crate) mod pose;
pub(crate) mod prepared;
pub(crate) mod row_pool;
pub(crate) mod row_progress;
mod rows;
pub(crate) mod whitted;

#[cfg(test)]
pub(crate) use permits::wait_for_permit_waiter;
use permits::{PermitGuard, THREAD_PERMITS};
pub(crate) use permits::{hold_cpu_threads, hold_cpu_threads_for_chunk, wanted_threads};
pub(crate) use prepared::{CpuKit, PreparedTrace, with_cpu_kit};

/// The camera `scene` looks through: its angles, distance, roll and pan at the app's field of
/// view. The one place the tracers build it from a scene.
///
/// # Errors
///
/// [`CameraError`] when the scene's angles or distance do not make a camera.
pub(crate) fn scene_camera(scene: &SceneState) -> Result<Camera, CameraError> {
    camera_from_pose(
        (scene.yaw, scene.pitch, scene.distance),
        scene.camera_roll,
        scene.camera_pan,
    )
}

/// The camera of a pose given as numbers, at the app's field of view.
///
/// The pose is `(yaw, pitch, distance)`, the roll and the pan. [`scene_camera`] and every caller
/// that holds the pose without its scene (the display denoiser's guide pass) build their camera
/// here.
///
/// # Errors
///
/// [`CameraError`] when the angles or the distance do not make a camera.
pub(crate) fn camera_from_pose(
    (yaw, pitch, distance): (f32, f32, f32),
    roll: f32,
    pan: [f32; 2],
) -> Result<Camera, CameraError> {
    Ok(Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)?
        .with_roll(roll)
        .with_pan(pan))
}

/// The stone `scene` describes: its planes with its concave tools subtracted.
///
/// A borrow, so every tracer entry point below builds it for free per call.
#[must_use]
pub(crate) fn stone_geometry(scene: &SceneState) -> StoneGeometry<'_> {
    StoneGeometry {
        planes: &scene.planes,
        tools: &scene.tools,
    }
}

/// Whether `scene` may be offered to the GPU at all (`scene_routes_to_gpu_with_tools`): the
/// material must be GPU-supported, the stone have at most `GPU_MAX_TOOL_PRIMITIVES` concave
/// tools, the material not be fluorescent and the lighting not excite fluorescence.
///
/// Concave tools are passed to the GPU with the scene. A scene the GPU cannot trace is traced
/// entirely on the CPU, never by a hybrid split, which would hand part of the samples to a GPU
/// that cannot trace them. An HDR panorama has no lamp, so the preset only counts for the
/// analytic rig.
///
/// A zoned material routes through `GemMaterial::gpu_supported` (inside
/// `scene_routes_to_gpu_with_tools`). A zone the GPU kernels do not support (a mesh-shell zone,
/// a scattering zoned stone, an oversized band set) sends the whole scene to the CPU, never a
/// silent fallback to its base zone.
///
/// The surface finish (`scene.effects`) rides with each GPU request; inclusions and
/// play-of-color ride in the traced material.
///
/// A scene with the Stone Shadow goes to the GPU only when `gpu` can sample the map
/// (`GpuBackend::supports_tray_shadow`), and one with the Tray Reflection only when `gpu` can
/// trace the mirror (`GpuBackend::supports_tray_mirror`). Otherwise it is traced on the CPU,
/// which [`note_tray_route`] reports.
#[must_use]
pub(crate) fn scene_uses_gpu(scene: &SceneState, gpu: &GpuBackend) -> bool {
    // Ray uses its independent small kernel, never spectral hybrid calibration.
    if scene.engine.is_ray() {
        return false;
    }
    if scene.stone_shadow && !gpu.supports_tray_shadow() {
        return false;
    }
    if scene.tray_reflection > 0.0 && !gpu.supports_tray_mirror() {
        return false;
    }
    let lighting = match scene.environment {
        pleochroma_net::scene::SceneEnvironment::Studio => scene.lighting_preset,
        pleochroma_net::scene::SceneEnvironment::Hdr(_) => {
            pleochroma::optics::raytracer::LightingPreset::default()
        }
    };
    scene_routes_to_gpu_with_tools(
        &scene.traced_material(),
        stone_geometry(scene),
        &scene.fluorescence,
        lighting,
    )
}

/// Logs, once per request, a Stone Shadow or Tray Reflection scene that `gpu` cannot trace
/// (`GpuRouteDecline`). The log is the only report: there is no protocol message for it.
/// Silent for a CPU-only worker and for a scene with neither.
pub(crate) fn note_tray_route(scene: &SceneState, gpu: &GpuBackend) {
    if scene.stone_shadow
        && !scene.engine.is_ray()
        && gpu.adapter_label().is_some()
        && !gpu.supports_tray_shadow()
    {
        tracing::info!(
            reason = GpuRouteDecline::STONE_SHADOW_MESSAGE,
            "worker: GPU route declined"
        );
    }
    if scene.tray_reflection > 0.0
        && !scene.engine.is_ray()
        && gpu.adapter_label().is_some()
        && !gpu.supports_tray_mirror()
    {
        tracing::info!(
            reason = GpuRouteDecline::TRAY_REFLECTION_MESSAGE,
            "worker: GPU route declined"
        );
    }
}

/// Resolves the per-facet finish `scene.girdle_frosted` and `scene.frosted_planes` imply.
///
/// `pleochroma_net::SceneState` carries no `Vec<FacetFinish>`: the wire encoding is the
/// `girdle_frosted` bool plus the frosted plane indices. The worker re-derives the same list the
/// viewer does, via `pleochroma::geometry::facet_finishes_with_frosted` or
/// `pleochroma::geometry::girdle_facet_finishes`, which are pure functions of the scene. An
/// empty list means every facet is `FacetFinish::default()`, Polished.
#[must_use]
pub(crate) fn resolve_facet_finishes(scene: &SceneState) -> Vec<FacetFinish> {
    if !scene.frosted_planes.is_empty() {
        pleochroma::geometry::facet_finishes_with_frosted(
            &scene.planes,
            scene.girdle_frosted,
            &scene.frosted_planes,
        )
    } else if scene.girdle_frosted {
        pleochroma::geometry::girdle_facet_finishes(&scene.planes)
    } else {
        Vec::new()
    }
}

/// Resolves a `--threads`-style argument (`0` meaning "let the OS decide") to an actual
/// thread count.
///
/// Shared by [`trace_prepared_timed`]'s own chunking and by `serve`'s `Welcome` message (which
/// reports the thread count it actually renders with, not the literal `0` sentinel). The
/// one definition lives in `pleochroma::renderer::tonemap`, shared with the tone-mapper
/// and the denoiser.
pub use pleochroma::renderer::tonemap::effective_thread_count;

/// The whole-frame convenience entries `trace_samples` and `trace_samples_with_gpu` live in
/// `test_support::trace`: the request paths never call them (they resolve the tray first and
/// trace into buffers they own), only tests and the capture example do.
#[cfg(any(test, feature = "test-support"))]
pub use crate::test_support::trace::{trace_samples, trace_samples_with_gpu};

/// Why a trace ended without a picture: the caller's `cancel` fired, or the request cannot be
/// traced at all (the reason in plain words).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TraceStop {
    /// `cancel` fired first; nothing usable was traced.
    Cancelled,
    /// A request the engine refuses (see [`TraceOutcome::Refused`]): a Ray-Traced scene it
    /// declines, or a scene whose camera is not valid.
    Refused(String),
}

impl TraceOutcome {
    /// `value` when the trace is done, else why it ended without one.
    ///
    /// # Errors
    ///
    /// [`TraceStop::Cancelled`] or [`TraceStop::Refused`] for the matching outcome.
    pub fn into_result<T>(self, value: T) -> Result<T, TraceStop> {
        match self {
            Self::Done => Ok(value),
            Self::Cancelled => Err(TraceStop::Cancelled),
            Self::Refused(reason) => Err(TraceStop::Refused(reason)),
        }
    }
}

/// Traces a sample range across the whole frame, preferring `gpu`.
///
/// The range is `[first_sample, first_sample + samples)`; a decline falls back to the CPU
/// tracer, which is normal, not an error. Summed, never
/// averaged; disjoint ranges add up. Called by `render_cmd` and by the serve batch path
/// (`serve::connection::batch_trace`); the streaming tracer goes through
/// [`trace_samples_with_gpu_prepared`] instead.
///
/// A GPU sub-batch can be interrupted mid-dispatch rather than only between sub-batches,
/// which bounds the cancellation latency.
///
/// # Errors
///
/// Returns [`TraceStop::Cancelled`] if `cancel` was observed set before the dispatch finished;
/// the buffer is dropped then (a GPU pass adds nothing on a cancel, a CPU pass may hold some
/// rows), so the caller has nothing to fold in. A Ray-Traced request the engine refuses, or a
/// scene whose camera is not valid, is [`TraceStop::Refused`] with its reason.
/// A `Declined` GPU still falls back to the CPU tracer for the whole range; the CPU pass
/// stops at the next row once `cancel` is set.
///
/// `tray` is the request's resolved Stone Shadow and Tray Reflection
/// ([`crate::assets::resolve_tray`]): `shadow` is `Some` exactly when `scene.stone_shadow` is set
/// and `mirror` exactly when `scene.tray_reflection > 0.0`. `lost` collects what the CPU
/// passes lose to failed field solves.
pub fn trace_samples_with_gpu_cancellable(
    gpu: &GpuBackend,
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> Result<Vec<Vec3>, TraceStop> {
    trace_samples_with_gpu_counting(
        gpu,
        scene,
        (first_sample, samples),
        (threads, None),
        cancel,
        (tray, lost),
    )
}

/// [`trace_samples_with_gpu_cancellable`] counting the rows its CPU passes finish on `rows`,
/// the request's heartbeat counter (see [`row_progress`]); the serve batch path passes its
/// session's.
///
/// # Errors
///
/// As [`trace_samples_with_gpu_cancellable`].
pub fn trace_samples_with_gpu_counting(
    gpu: &GpuBackend,
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    (threads, rows): (usize, row_progress::RowCount<'_>),
    cancel: &AtomicBool,
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> Result<Vec<Vec3>, TraceStop> {
    let mut buffer = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
    trace_samples_counting_into(
        gpu,
        scene,
        (first_sample, samples),
        (threads, rows),
        cancel,
        (&mut buffer, tray, lost),
    )
    .into_result(buffer)
}

/// [`trace_samples_with_gpu_cancellable`] into a caller-owned `buffer`.
///
/// A loop of sub-batches reuses one frame-sized buffer instead of allocating a fresh one for
/// each.
///
/// `buffer` must be `width * height` long and all `Vec3::ZERO` on entry -- both backends
/// add into it, so the result is bit-identical to a freshly allocated zero buffer.
/// Returns [`TraceOutcome::Cancelled`] if `cancel` fired first; `buffer` then holds nothing
/// usable (the CPU pass stops between rows) and the caller discards it. A Ray-Traced request
/// the engine refuses, or a scene whose camera is not valid, is [`TraceOutcome::Refused`] with
/// the reason (`buffer` untouched).
///
/// `tray` is the request's resolved Stone Shadow and Tray Reflection, held by the caller for
/// every sub-batch (`shadow` `Some` exactly when `scene.stone_shadow` is set, `mirror` exactly
/// when `scene.tray_reflection > 0.0`); neither is rebuilt here.
pub fn trace_samples_with_gpu_into(
    gpu: &GpuBackend,
    scene: &SceneState,
    range: (u32, u32),
    threads: usize,
    cancel: &AtomicBool,
    buffer: &mut [Vec3],
    (tray, lost): (TrayRef<'_>, &mut FrameSolveReport),
) -> TraceOutcome {
    trace_samples_counting_into(
        gpu,
        scene,
        range,
        (threads, None),
        cancel,
        (buffer, tray, lost),
    )
}

/// [`trace_samples_with_gpu_into`] counting the finished CPU rows on `rows`.
pub fn trace_samples_counting_into(
    gpu: &GpuBackend,
    scene: &SceneState,
    range: (u32, u32),
    (threads, rows): (usize, row_progress::RowCount<'_>),
    cancel: &AtomicBool,
    (buffer, tray, lost): (&mut [Vec3], TrayRef<'_>, &mut FrameSolveReport),
) -> TraceOutcome {
    let collected = Mutex::new(FrameSolveReport::default());
    let outcome = prepared::with_unpooled_kit(scene, rows, |kit| {
        trace_samples_with_gpu_prepared(
            gpu,
            &kit.reporting(&collected),
            range,
            threads,
            cancel,
            Frame::Fresh(buffer),
            tray,
        )
    })
    .unwrap_or_else(|error| TraceOutcome::Refused(prepared::KitError::Material(error).to_string()));
    lost.merge(crate::blocks::lock::into_inner(collected));
    outcome
}

/// A one-off CPU pass, adding into an already-sized `buffer` (`width x height` entries,
/// row-major): it builds a kit of its own and runs [`trace_prepared_timed`], which every
/// production pass (the CPU fallback of [`trace_samples_with_gpu_into`], the hybrid split) calls
/// with the request's kit, so both use the same draws and thread split. Only the test-support
/// entries and the render core's tests call this form, so it exists in those builds only.
///
/// # Work distribution: a shared atomic row counter, not contiguous row bands
///
/// Rows through the stone cost far more than background rows, so threads claim rows from a
/// shared `AtomicUsize` counter. Each thread sends completed rows to the collector.
/// Each row goes to exactly one thread, so per-pixel sums do not depend on the split.
///
/// Returns `false` when `cancel` fired, either while queued for CPU permits or between rows.
/// A cancelled pass leaves `buffer` all zero, whatever rows it had traced, so a caller that
/// reads it by mistake never blends a partial picture.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trace_into(
    scene: &SceneState,
    range: SampleSpan,
    threads: usize,
    camera: &Camera,
    environment: EnvironmentSource<'_>,
    buffer: &mut [Vec3],
    cancel: &AtomicBool,
) -> bool {
    trace_into_timed(scene, range, threads, camera, environment, buffer, cancel).done
}

/// What [`trace_prepared_timed`] did: whether the pass ran to the end, and how long it traced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Traced {
    /// `true` when every row was traced; `false` when `cancel` fired (see [`trace_prepared_timed`]).
    pub(crate) done: bool,
    /// The time spent tracing: from the moment the permits were granted, so a wait behind
    /// another request's tracing is not counted. [`Duration::ZERO`] when the permit wait was
    /// cancelled. A ray scene (`whitted::trace`) takes its own permits and reports its whole
    /// call.
    pub(crate) tracing: Duration,
}

/// Logs a pass that lost light to failed field solves; a clean report says nothing.
fn warn_solve_failures(report: &FrameSolveReport) {
    if !report.is_clean() {
        tracing::warn!(
            pixels = report.pixel_count(),
            solves = report.solve_count(),
            "crystal boundary solves failed; those pixels of the pass are missing some light"
        );
    }
}

/// [`trace_into`], also reporting how long the tracing itself took (test builds only; the
/// hybrid split and its calibration time the CPU engine with [`trace_prepared_timed`]).
#[cfg(any(test, feature = "test-support"))]
fn trace_into_timed(
    scene: &SceneState,
    range: SampleSpan,
    threads: usize,
    camera: &Camera,
    environment: EnvironmentSource<'_>,
    buffer: &mut [Vec3],
    cancel: &AtomicBool,
) -> Traced {
    prepared::with_unpooled_kit(scene, None, |kit| {
        trace_prepared_timed(kit, range, threads, camera, environment, buffer, cancel)
    })
    .expect("the test scene's material must prepare")
}

/// One timed CPU pass over a kit the caller built once and holds for every sub-batch of its
/// request (the hybrid split shares one between its two engines). Contention for permits is
/// not counted, so it never reads as a slow processor.
///
/// With a pooled kit ([`prepared::with_cpu_kit`]) the rows go to the request's kept threads, and
/// they trace under the camera and environment the kit was built with (the same a request's
/// sub-batches pass); without a pool the call starts threads of its own for this one pass.
pub(crate) fn trace_prepared_timed(
    prep: &prepared::CpuKit<'_>,
    range: SampleSpan,
    threads: usize,
    camera: &Camera,
    environment: EnvironmentSource<'_>,
    buffer: &mut [Vec3],
    cancel: &AtomicBool,
) -> Traced {
    let scene = prep.scene();
    if scene.engine.is_ray() {
        let started = Instant::now();
        let outcome = whitted::trace_frame_counted(
            scene,
            TrayRef {
                shadow: environment.tray_shadow(),
                mirror: environment.tray_mirror(),
            },
            (range.first_sample, range.samples),
            (threads, false),
            cancel,
            Frame::Fresh(buffer),
            prep.rows(),
        );
        // The CPU path's `false` also covers a refusal, which only a Ray-Traced scene can
        // meet: its callers (`trace_samples`, `trace_samples_with_gpu_into`) take the outcome
        // from `whitted::trace` themselves.
        // The Ray-Traced engine has no crystal field solve that drops a channel's sum.
        return Traced {
            done: outcome.is_done(),
            tracing: started.elapsed(),
        };
    }
    trace_path_timed(
        prep,
        range,
        threads,
        camera,
        environment,
        Frame::Fresh(buffer),
        cancel,
    )
}

fn trace_path_timed(
    prep: &prepared::CpuKit<'_>,
    range: SampleSpan,
    threads: usize,
    camera: &Camera,
    environment: EnvironmentSource<'_>,
    mut frame: Frame<'_>,
    cancel: &AtomicBool,
) -> Traced {
    let width = prep.scene().width as usize;
    let requested_threads = wanted_threads(threads);
    // Take the process-wide CPU permits before spawning (see the module docs and
    // `THREAD_PERMITS`). `acquire` clamps to the pool's capacity and returns how many it
    // granted, which is exactly the number of threads spawned below. `_permits` releases
    // them when the call ends, even on panic. `false` here means `cancel` fired while waiting
    // for permits or after the rows started. Only a fresh frame is cleared.
    let Some((num_threads, tracing_started)) = THREAD_PERMITS.acquire_timed(
        requested_threads,
        cancel,
        || row_progress::note_queued(prep.rows()),
        Instant::now,
    ) else {
        frame.cancel();
        return Traced {
            done: false,
            tracing: Duration::ZERO,
        };
    };
    let _permits = PermitGuard(num_threads);

    let solve_report = Mutex::new(FrameSolveReport::default());
    let done = rows::Rows::run(&mut frame, width, prep.rows(), |rows| {
        if let Some(done) = prep
            .pool()
            .and_then(|pool| pool.run(range, num_threads, rows, cancel))
        {
            crate::blocks::lock::lock(&solve_report).merge(std::mem::take(&mut rows.lost));
            return done;
        }
        let tracer = RowTracer::new(prep, prep.zones(), camera, environment);
        rows.scoped(num_threads, cancel, |y, row| {
            let lost = tracer.trace_row(row, y, range);
            if !lost.is_clean() {
                crate::blocks::lock::lock(&solve_report).merge(lost);
            }
        })
    });
    let solve_report = crate::blocks::lock::into_inner(solve_report);
    warn_solve_failures(&solve_report);
    // A cancelled pass's samples are thrown away, and its losses with them.
    if done {
        prep.add_lost(solve_report);
    }
    Traced {
        done,
        tracing: tracing_started.elapsed(),
    }
}

/// The next row a CPU thread should trace, or `None` when the pass is over for it: `cancel` is
/// up (`abandoned` is raised and no row is claimed, so a cancelled pass is not held for the rest
/// of its sub-batch) or all `height` rows are taken.
pub(crate) fn claim_row(
    cancel: &AtomicBool,
    next_row: &AtomicUsize,
    height: usize,
    abandoned: &AtomicBool,
) -> Option<usize> {
    if cancel.load(Ordering::Acquire) {
        abandoned.store(true, Ordering::Relaxed);
        return None;
    }
    let y = next_row.fetch_add(1, Ordering::Relaxed);
    (y < height).then_some(y)
}

/// What every worker thread of one [`trace_prepared_timed`] call reads while tracing a row, bundled
/// so the per-row loop can be its own method.
struct RowTracer<'a> {
    scene: &'a SceneState,
    camera: &'a Camera,
    geom: StoneGeometry<'a>,
    /// Built once per `trace_prepared_timed` call from `geom.planes`, as the tracer requires.
    plane_soa: &'a pleochroma::simd::PlanesSoA32,
    /// The tools of `geom` with their pieces built once for the request.
    prepared_tools: &'a pleochroma::geometry::tool::PreparedTools,
    facet_finishes: &'a [FacetFinish],
    /// The scene's material with its inclusions and play-of-color applied, prepared once per
    /// `trace_prepared_timed` call (its zone kernels are shared by every traced sample).
    prepared: &'a PreparedMaterial<'a>,
    /// The facet surfaces, faceting machine and abraded edge (`SurfaceScene::IDEAL` without).
    surface: SurfaceScene<'a>,
    environment: EnvironmentSource<'a>,
    /// The studio lights of `environment`, built once per request (`None` for an HDR map).
    lights: Option<StudioLights>,
}

impl<'a> RowTracer<'a> {
    /// The tracer of `prep`'s scene under `camera` and `environment`, with `zones` the zone
    /// kernels of its material (built once per request, see [`prepared::CpuKit`]).
    fn new(
        prep: &'a PreparedTrace<'a>,
        zones: &'a PreparedMaterial<'a>,
        camera: &'a Camera,
        environment: EnvironmentSource<'a>,
    ) -> Self {
        let scene = prep.scene();
        Self {
            scene,
            camera,
            geom: stone_geometry(scene),
            plane_soa: prep.plane_soa(),
            prepared_tools: prep.prepared_tools(),
            facet_finishes: prep.merged_finishes(),
            prepared: zones,
            surface: prep.surface_scene(),
            environment,
            lights: environment.studio_lights(),
        }
    }

    /// Pixels per row.
    const fn width(&self) -> usize {
        self.scene.width as usize
    }

    /// Traces every pixel of row `y` over `span`, adding each pixel's summed samples into
    /// `row`. Rows are independent, so which thread traces which row never changes a pixel's
    /// sum. Returns what the row lost to failed field solves.
    fn trace_row(&self, row: &mut [Vec3], y: usize, span: SampleSpan) -> FrameSolveReport {
        let mut report = FrameSolveReport::default();
        let scene = self.scene;
        let width = scene.width;
        let height = scene.height;
        let width_usize = width as usize;
        for (x, pixel) in row.iter_mut().enumerate() {
            let global_pixel_idx = u32::try_from(y * width_usize + x)
                .expect("a pixel index within one frame fits in u32");
            let mut sample_sum = Vec3::ZERO;

            // Per-pixel Cranley-Patterson rotations for the jitter and hero draws below,
            // hoisted out of the sample loop. The three draws use different prime bases
            // (2, 3, 5), not one base rotated three ways.
            let rot = pixel_rotations(global_pixel_idx);

            for s_idx in 0..span.samples {
                let abs_sample = absolute_sample(span.first_sample, s_idx);
                // A pure function of the absolute sample index, so disjoint
                // sample ranges compose.
                let draws = sample_draws(global_pixel_idx, abs_sample, &rot);

                let ray = self.camera.generate_ray(
                    x as f32,
                    y as f32,
                    width as f32,
                    height as f32,
                    draws.jitter_x,
                    draws.jitter_y,
                );

                let (sample, failed) = trace_spectral_ray_prepared_reported(
                    TraceRequest {
                        ray: TraceRay {
                            initial_ray: ray,
                            max_bounces: scene.max_bounces,
                            environment: self.environment,
                            rng_seed: draws.seed,
                            hero_rand: draws.hero_rand,
                        },
                        geom: self.geom,
                        plane_soa: self.plane_soa,
                        prepared_tools: self.prepared_tools,
                        facet_finishes: self.facet_finishes,
                        fluorescence: &scene.fluorescence,
                        studio_lights: self.lights.as_ref(),
                    },
                    self.prepared,
                    None,
                    self.surface,
                );
                report.record(global_pixel_idx, failed);
                // A non-finite sample is dropped but still counted, the rule every backend
                // applies, so a client can merge this buffer with its own. No NaN or Inf
                // source is known on this path, but one would poison the accumulator for good.
                add_finite_sample(&mut sample_sum, sample);
            }

            *pixel += sample_sum;
        }
        report
    }
}

#[cfg(test)]
mod effects_tests;
#[cfg(test)]
mod estimator_tests;
#[cfg(test)]
mod gpu_lost_tests;
#[cfg(test)]
mod lighting_tests;
#[cfg(test)]
mod shadow_tests;
#[cfg(test)]
mod source_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod whitted_tests;
