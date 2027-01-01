//! The batch render loop: per-batch dispatch and the CPU scanline batch tracer. The hybrid
//! CPU+GPU split is in `hybrid`.

use super::{
    cache_run::CacheRun,
    sample_cursor::SampleCursor,
    scene_snapshot::SceneSnapshot,
    stop_step::{StopStep, stop_step},
};
use crate::{
    bridge::{
        StopCheck,
        progress_note::ProgressNote,
        solve_note::{merge_report, warn_solve_failures},
    },
    gui::background::run_parts,
    settings::LocalComputeTarget,
};
use glam::Vec3;
#[cfg(any(test, feature = "adaptive-sampling"))]
use pleochroma::renderer::adaptive::Pass;
use pleochroma_dispatch::RateModel;
use pleochroma::{
    geometry::tool::StoneGeometry,
    optics::raytracer::{
        Camera, EnvironmentSource, FrameSolveReport, build_plane_soa,
        surface::{SurfaceScene, merged_facet_finishes},
        transport::{PreparedMaterial, PreparedMaterialError},
    },
    renderer::gpu_backend::{
        GpuAccumulate, GpuBackend, GpuPass, GpuRouteDecline, GpuSceneRef,
    },
};
use std::{
    sync::{
        Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Below this many samples per pixel, calibration costs more than it saves, so a single engine
/// renders.
pub(super) const HYBRID_MIN_SPP: u32 = 8;

#[cfg(test)]
mod batch_end_tests;
#[cfg(test)]
mod cancel_tests;
mod end;
#[cfg(test)]
mod gpu_probe;
mod halves;
mod hybrid;
mod row;
mod split;
mod stop;
pub(super) use end::{BatchEnd, cpu_batch_end};
use row::BatchTrace;
use hybrid::hybrid_batch;
use split::{CPU_PROBE_ROWS, RowPlan, all_cpu_threads, hybrid_claim_size};
#[cfg(test)]
use split::{
    HYBRID_MAX_GPU_SHARE, HYBRID_REBALANCE_RATIO, cpu_threads_beside_gpu, gcd, next_split,
    settled_gpu_share, spread_step,
};

#[cfg(test)]
pub(super) use gpu_probe::GpuProbe;
#[cfg(all(test, feature = "gpu"))]
pub(super) use hybrid::calibrate_split;
pub(super) use hybrid::calibrate_split_confirmed;
pub(super) use split::ClaimSize;
pub(super) use stop::{LaneStop, PollHook, StopOnPanic};

/// How many batches the local hybrid loop targets across the FULL export, not just
/// whatever share local ends up claiming (see [`local_chunk_size`]).
const TARGET_BATCHES: u32 = 40;

/// The most samples one local claim holds. A claim is the unit between two progress reports
/// and, on the GPU, between two cancel checks (the CPU loops check inside a claim), so without
/// this bound a 32768-sample export would claim 819 samples of every pixel at once.
pub(super) const MAX_LOCAL_CHUNK: u32 = 64;

/// The local lane's claim size for [`SampleCursor::claim_local_bounded`]: a fortieth of the
/// export's total `samples_per_pixel`, at least one sample and at most [`MAX_LOCAL_CHUNK`]. It
/// comes from the export's total, so batch granularity and cancel latency do not depend on whether
/// a remote worker takes part. Exports up to 2560 samples keep their fortieth. A claim that the
/// CPU and the GPU split can be larger (`hybrid_claim_size`).
pub(super) fn local_chunk_size(samples_per_pixel: u32) -> u32 {
    (samples_per_pixel / TARGET_BATCHES).clamp(1, MAX_LOCAL_CHUNK)
}

#[cfg(test)]
mod chunk_tests;

/// How long the local lane sleeps between re-checks of `SampleCursor::claim_local_bounded`
/// when it momentarily finds nothing to claim but the remote lane hasn't signalled
/// done yet. Export batches run for seconds at a time, so this poll interval only
/// matters in the closing moments.
const LOCAL_RETRY_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Everything one export batch needs, bundled to keep the helper signatures short.
pub(super) struct ExportCtx<'a> {
    /// Frozen GPU uploads for this frame, reused by all local claims.
    pub(super) ray_gpu: Option<(
        &'a pleochroma::renderer::gpu_backend::whitted::WhittedGpuBackend,
        &'a pleochroma::renderer::gpu_backend::whitted::WhittedGpuPrepared,
    )>,
    /// The frame, its preparation and its plane arena, shared by every absolute-tap claim of a
    /// Ray-Traced export.
    pub(super) ray: Option<super::worker::export_ray::RayTrace<'a>>,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) camera: &'a Camera,
    pub(super) scene: &'a SceneSnapshot,
    /// The traced material prepared once for this frame (refused before the context exists when
    /// it is invalid), shared by every CPU batch.
    pub(super) prepared: PreparedMaterial<'a>,
    pub(super) gpu: &'a GpuBackend,
    pub(super) gpu_scene: &'a GpuSceneRef<'a>,
    /// The tray effects this computer's graphics card cannot trace; empty when no card is the
    /// reason.
    pub(super) tray_declines: Vec<GpuRouteDecline>,
    /// The stone's facet surfaces, faceting machine and abraded edge
    /// (`SceneSnapshot::surface_scene`; `SurfaceScene::IDEAL` for a polished stone): the CPU
    /// tracer reads it in `render_batch`, the GPU through [`Self::try_gpu`].
    pub(super) surface: SurfaceScene<'a>,
    /// Set when a GPU thread panics in [`hybrid_batch`] and never cleared for this export. The
    /// backend's own `lost` flag does not catch a raw thread panic, so every GPU call checks this
    /// first, and the backend stays retired for later batches too.
    pub(super) gpu_retired: &'a AtomicBool,
    /// The path cache this render shades from (`RenderTaps::path_cache`), if one was chosen.
    pub(super) path_cache: Option<CacheRun<'a>>,
    /// The path-cache progress note (size line, or why it is off), taken by the next progress
    /// report. A cached pass that left tiles unbuilt queues one more sentence behind it
    /// ([`ExportCtx::queue_cache_note`]).
    pub(super) cache_note: Mutex<Option<ProgressNote>>,
    /// The render asked for a path cache it does not keep, so it has none.
    pub(super) cache_not_kept: bool,
    /// Raised at the first pass that lost light to a failed field solve, and kept.
    pub(super) lost_light: AtomicBool,
    /// Raised with [`Self::lost_light`] until [`ExportCtx::take_lost_light`] took it.
    pub(super) lost_light_waiting: AtomicBool,
    /// Reads the cancel flag for this export's CPU loops.
    pub(super) polls: PollHook,
    /// The scripted graphics card of a test.
    #[cfg(test)]
    pub(super) gpu_probe: GpuProbe,
}

impl ExportCtx<'_> {
    /// Whether this export's CPU loops have to end (`cancel` is raised).
    pub(super) fn stop_requested(&self, cancel: &AtomicBool) -> bool {
        PollHook::stop(&self.polls, cancel)
    }

    /// Runs this CPU share on every core, against the same prepared environment as the GPU share.
    ///
    /// `false` when `cancel` ended it: `accum` then holds a part of the batch.
    fn render_cpu(&self, spp: u32, first: u32, accum: &mut [Vec3], cancel: &AtomicBool) -> bool {
        self.render_cpu_on(all_cpu_threads(), (spp, first), accum, cancel)
    }

    /// [`Self::render_cpu`] on exactly `threads` threads.
    fn render_cpu_on(
        &self,
        threads: usize,
        (spp, first): (u32, u32),
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> bool {
        let (.., report) = render_prepared_batch(
            (self.width, self.height),
            (spp, first),
            self.camera,
            (self.scene, &self.prepared),
            accum,
            (threads, RowPlan::ALL, &|| self.stop_requested(cancel)),
            self.gpu_scene.environment,
        );
        self.note_solve_failures(&report);
        !cancel.load(Ordering::Relaxed)
    }

    /// Logs a pass that lost light to failed field solves and records the export's first loss.
    pub(super) fn note_solve_failures(&self, report: &FrameSolveReport) {
        warn_solve_failures(report);
        if !report.is_clean() && !self.lost_light.swap(true, Ordering::Relaxed) {
            self.lost_light_waiting.store(true, Ordering::Relaxed);
        }
    }

    /// Whether a pass of this export lost light.
    pub(super) fn lost_light(&self) -> bool {
        self.lost_light.load(Ordering::Relaxed)
    }

    /// True once after the first loss of light: the next progress report says it.
    pub(super) fn take_lost_light(&self) -> bool {
        self.lost_light_waiting.swap(false, Ordering::Relaxed)
    }

    /// Times the CPU tracer on a few rows spread over the frame, for at most `budget`: returns the
    /// rows it finished and the time they took. The rows are sample `first` of their pixels and
    /// are discarded; nothing of the export's buffers is touched.
    fn probe_cpu(&self, first: u32, budget: Duration, cancel: &AtomicBool) -> (usize, Duration) {
        if self.width == 0 || self.height == 0 {
            return (0, Duration::ZERO);
        }
        let rows = (self.height as usize).min(CPU_PROBE_ROWS);
        let mut scratch = vec![Vec3::ZERO; rows * self.width as usize];
        // The probe's rows are discarded, so is what they lost.
        let (rows_done, took, _) = render_prepared_batch(
            (self.width, self.height),
            (1, first),
            self.camera,
            (self.scene, &self.prepared),
            &mut scratch,
            (
                all_cpu_threads(),
                RowPlan::probe(self.height, budget),
                &|| self.stop_requested(cancel),
            ),
            self.gpu_scene.environment,
        );
        (rows_done, took)
    }

    /// The path-cache note, once: the next progress report takes it.
    pub(super) fn take_cache_note(&self) -> Option<ProgressNote> {
        self.waiting_note().take()
    }

    /// Queues `note` after the path-cache note still waiting for a progress report, so the next
    /// report carries it.
    pub(super) fn queue_cache_note(&self, note: &str) {
        let mut slot = self.waiting_note();
        *slot = ProgressNote::joined(slot.take(), Some(ProgressNote::new(note)));
    }

    /// Queues `note` in front of the note still waiting for a progress report.
    pub(super) fn queue_note_first(&self, note: &str) {
        let mut slot = self.waiting_note();
        *slot = ProgressNote::joined(Some(ProgressNote::new(note)), slot.take());
    }

    fn waiting_note(&self) -> MutexGuard<'_, Option<ProgressNote>> {
        self.cache_note
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a graphics card can trace batches of this render: a path-traced picture without a
    /// path cache, on a backend that has an adapter and is not retired.
    #[must_use]
    pub(super) fn gpu_may_trace(&self) -> bool {
        let adapter = self.gpu.adapter_label().is_some();
        #[cfg(test)]
        let adapter = adapter || self.gpu_probe.is_scripted();
        adapter
            && !self.scene.engine.is_ray()
            && self.path_cache.is_none()
            && !self.gpu_retired.load(Ordering::Relaxed)
    }

    /// The buffer for the card's sums, for a render that may use a card on `local_compute`.
    #[must_use]
    pub(super) fn card_buffer(
        &self,
        local_compute: LocalComputeTarget,
        pixels: usize,
    ) -> Option<Vec<Vec3>> {
        (local_compute != LocalComputeTarget::Cpu && self.gpu_may_trace())
            .then(|| vec![Vec3::ZERO; pixels])
    }

    /// Offers `spp` samples from `first_sample` to the GPU with the scene's tools and surface
    /// finish. Only [`GpuAccumulate::Done`] adds to `accum`; a raised `cancel` ends the pass at
    /// the card's next turn.
    pub(super) fn try_gpu(
        &self,
        first_sample: u32,
        spp: u32,
        accum: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        #[cfg(test)]
        if let Some(scripted) = self.gpu_probe.answer(first_sample, spp) {
            return scripted;
        }
        let mut lost = FrameSolveReport::default();
        let outcome = self.gpu.try_accumulate_geom_surface_cancellable(
            GpuPass {
                scene: self.gpu_scene,
                tools: &self.scene.tools,
                surface: &self.surface,
                sample_offset: first_sample,
                spp,
            },
            accum,
            cancel,
            &mut lost,
        );
        // A declined or cancelled picture leaves the report clean, which is not noted.
        self.note_solve_failures(&lost);
        outcome
    }

    /// Offers one adaptive pass to the GPU: the samples of `pass` for the pixels of its live
    /// tiles, added to `sum`, and the odd-index ones to `half_b`, with the scene's tools and
    /// surface finish. [`GpuAccumulate::Declined`] leaves both buffers untouched, and so does
    /// [`GpuAccumulate::Cancelled`].
    #[cfg(any(test, feature = "adaptive-sampling"))]
    pub(super) fn try_gpu_live(
        &self,
        pass: &Pass,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
        cancel: &AtomicBool,
    ) -> GpuAccumulate {
        if let Some(cache) = &self.path_cache {
            return cache.try_gpu_live(self, pass, sum, half_b, cancel);
        }
        let mut lost = FrameSolveReport::default();
        let outcome = self.gpu.try_accumulate_geom_surface_live_cancellable(
            GpuPass {
                scene: self.gpu_scene,
                tools: &self.scene.tools,
                surface: &self.surface,
                sample_offset: pass.first_sample,
                spp: pass.spp,
            },
            &pass.live,
            sum,
            half_b,
            cancel,
            &mut lost,
        );
        self.note_solve_failures(&lost);
        outcome
    }
}

/// The local lane's measured speed in samples per second, for the lane beside it.
#[derive(Default)]
pub(super) struct LocalRate(
    /// The bits of an `f64`; 0 before the first claim has ended.
    AtomicU64,
);

impl LocalRate {
    /// A speed carried over from an earlier render, if there is one.
    #[must_use]
    pub(super) fn starting_at(rate: Option<f64>) -> Self {
        let local = Self::default();
        if let Some(rate) = rate {
            local.set(rate);
        }
        local
    }

    /// The speed, when it is a finite number above zero.
    #[must_use]
    pub(super) fn get(&self) -> Option<f64> {
        let rate = f64::from_bits(self.0.load(Ordering::Relaxed));
        (rate.is_finite() && rate > 0.0).then_some(rate)
    }

    pub(super) fn set(&self, rate: f64) {
        self.0.store(rate.to_bits(), Ordering::Relaxed);
    }
}

/// What the local hybrid loop ([`run_local_batches`]) and the remote lane
/// (`export_thread::remote::run_remote_lane`) of one export share: the claim point both draw
/// from, the flags that stop both, and the flag by which the remote lane tells the local loop
/// that no more ranges will come back to the cursor.
#[derive(Clone, Copy)]
pub(super) struct SharedLanes<'a> {
    /// The claim point both lanes draw samples from.
    pub(super) cursor: &'a SampleCursor,
    /// The user's Cancel and the flag of a lane that failed the render.
    pub(super) stop: LaneStop<'a>,
    /// Stored `true` by the remote lane after its last `return_to_local`; a local loop
    /// with no remote lane gets a flag that is `true` from the start.
    pub(super) remote_lane_done: &'a AtomicBool,
    /// The speed the local loop publishes, which the remote lane sizes its claims by.
    pub(super) local_rate: &'a LocalRate,
}

/// Runs the local hybrid loop. It claims ranges from the shared `lanes.cursor`, so local takes
/// as much of the budget as remains. It runs on one thread of a `thread::scope` while the remote
/// lane (`export_thread::remote::run_remote_lane`) runs on another.
///
/// `claim_size` maps the samples traced so far to the size the next claim should have and how
/// far a split may enlarge it ([`ClaimSize`]). Callers normally pass [`local_chunk_size`]. A
/// render with snapshots caps both, so each claim ends on a snapshot point. With a split the
/// claim is as large as `hybrid_claim_size` says.
///
/// `gpu_accum` receives the card's sums; without it the card is asked nothing.
///
/// # Knowing when to stop
///
/// An empty claim does not mean done: the remote lane may still return a failed chunk's
/// remainder to the retry pile (`SampleCursor::return_to_local`, `Both` only). The loop stops
/// only when the shared pool and retry pile are empty and `lanes.remote_lane_done` is set.
/// Callers with no remote lane pass a flag that is `true`, so the loop stops when the cursor is
/// empty. A returned range is claimed like fresh work, at most one claim size at a time.
///
/// The flag is read before each claim, never after it. The remote lane stores `true` only after
/// its last `return_to_local`, so an empty claim that follows a `true` read has seen every
/// returned range. The batch lanes follow the same rule (`gui::batch::batch_queue`).
///
/// Returns [`BatchEnd::Cancelled`] if cancellation was observed (a cancelled export must not be
/// reported done just because the local half stopped), [`BatchEnd::Abandoned`] when another lane
/// failed the render, [`BatchEnd::Failed`] with the reason when the CPU refused a batch, else
/// [`BatchEnd::Done`].
pub(super) fn run_local_batches(
    ctx: &ExportCtx<'_>,
    lanes: SharedLanes<'_>,
    claim_size: impl Fn(u32) -> ClaimSize,
    gpu_frac: &mut Option<f64>,
    (accum, mut gpu_accum): (&mut [Vec3], Option<&mut [Vec3]>),
    mut on_batch: impl FnMut(u32, &[Vec3], Option<&[Vec3]>),
) -> BatchEnd {
    let SharedLanes {
        cursor,
        stop,
        remote_lane_done,
        local_rate,
    } = lanes;
    let cancel = stop.cancel;
    let mut local_traced = 0u32;
    let mut speed = local_rate
        .get()
        .map_or_else(|| RateModel::new(0.0), RateModel::calibrated);

    loop {
        if stop.cancelled() {
            return BatchEnd::Cancelled;
        }
        // Not `raised`: a Cancel that arrives between the two reads is still a Cancel.
        if stop.abandoned.load(Ordering::Relaxed) {
            return BatchEnd::Abandoned;
        }

        // The flag is read BEFORE the claim (see `stop_step`).
        let claimed = match stop_step(remote_lane_done, || {
            cursor.claim_local_bounded(claim_samples(ctx, claim_size(local_traced), *gpu_frac))
        }) {
            StopStep::Claimed(range) => range,
            StopStep::Finished => return BatchEnd::Done,
            StopStep::Wait => {
                // The remote lane may still return a failed chunk's remainder.
                thread::sleep(LOCAL_RETRY_POLL_INTERVAL);
                continue;
            }
        };
        let (start, count) = (claimed.first_sample(), claimed.samples());
        let began = Instant::now();

        if let Some(ray) = ctx.ray {
            if super::worker::export_ray::accumulate(ctx, ray, start, count, accum, cancel) {
                return BatchEnd::Cancelled;
            }
        } else if let Some(cache) = &ctx.path_cache {
            // One engine per batch: the cached GPU entry, else the cached CPU tracer.
            let end = cache.accumulate(ctx, start, count, accum, cancel);
            if end.stopped() {
                return end;
            }
        } else {
            let done = match gpu_accum.as_deref_mut() {
                Some(card) if gpu_frac.is_some() => {
                    hybrid_batch(ctx, start, count, gpu_frac, (accum, card), cancel)
                }
                card => unsplit_batch(ctx, (start, count), accum, card, cancel),
            };
            if !done {
                return BatchEnd::Cancelled;
            }
        }
        // Timed without the progress report behind it.
        speed.observe(count, began.elapsed(), None);
        if let Some(rate) = speed.estimate() {
            local_rate.set(rate);
        }
        local_traced += count;
        on_batch(local_traced, accum, gpu_accum.as_deref());
    }
}

/// The samples of the next claim: enlarged when a split divides it between the CPU and the GPU,
/// which neither the ray engine nor a path cache does.
fn claim_samples(ctx: &ExportCtx<'_>, size: ClaimSize, gpu_frac: Option<f64>) -> u32 {
    match gpu_frac {
        Some(frac) if ctx.ray.is_none() && ctx.path_cache.is_none() => {
            hybrid_claim_size(size.samples, size.limit, frac)
        }
        _ => size.samples,
    }
}

/// One batch without a split: the card alone, or the CPU when there is no card buffer, the card
/// is retired or it does not take the batch. `false` when `cancel` ended it.
fn unsplit_batch(
    ctx: &ExportCtx<'_>,
    (first, count): (u32, u32),
    accum: &mut [Vec3],
    card: Option<&mut [Vec3]>,
    cancel: &AtomicBool,
) -> bool {
    // A retired GPU is not called again, since a panic may have corrupted its state.
    let card = card.filter(|_| !ctx.gpu_retired.load(Ordering::Relaxed));
    match card.map(|card| ctx.try_gpu(first, count, card, cancel)) {
        Some(GpuAccumulate::Done) => true,
        Some(GpuAccumulate::Cancelled) => false,
        None | Some(GpuAccumulate::Declined(_) | GpuAccumulate::Refused(_)) => {
            ctx.render_cpu(count, first, accum, cancel)
        }
    }
}

/// [`render_batch_with_threads`] on all available cores, never stopped, for the tests.
///
/// # Errors
///
/// As [`render_batch_with_threads`].
#[cfg(test)]
pub fn render_batch(
    width: u32,
    height: u32,
    batch_spp: u32,
    samples_already_done: u32,
    camera: &Camera,
    scene: &SceneSnapshot,
    accum: &mut [Vec3],
) -> Result<FrameSolveReport, PreparedMaterialError> {
    let num_threads = thread::available_parallelism().map_or(8, std::num::NonZero::get);
    render_batch_with_threads(
        (width, height),
        batch_spp,
        samples_already_done,
        camera,
        scene,
        accum,
        (num_threads, &|| false),
    )
}

/// Traces `batch_spp` samples per pixel of the whole image into `accum` on exactly
/// `num_threads` threads (at least one).
///
/// A non-finite sample is dropped but still counted (`add_finite_sample`), the rule every
/// backend follows, so the buffers merge by plain addition. Rows are claimed from a shared
/// atomic counter rather than split into fixed bands, because rows through the stone cost far
/// more than background rows; each row goes to exactly one thread.
///
/// Returns what the batch lost to failed field solves; the caller shows it, since the
/// sums keep only the valid samples' light.
///
/// Preview lanes pass their share of the process-wide permit pool
/// (`preview_render::cpu_permits`), so concurrent CPU fallbacks share the cores. Each pixel's
/// sum depends only on its index, so the result is the same for any `num_threads`.
///
/// `stop` is asked before every sample. Once it says `true` the batch ends and `accum` holds a
/// part of it, which the caller discards.
///
/// # Errors
///
/// [`PreparedMaterialError`] when the scene's traced material is invalid; nothing is traced.
pub fn render_batch_with_threads(
    (width, height): (u32, u32),
    batch_spp: u32,
    samples_already_done: u32,
    camera: &Camera,
    scene: &SceneSnapshot,
    accum: &mut [Vec3],
    (num_threads, stop): (usize, StopCheck<'_>),
) -> Result<FrameSolveReport, PreparedMaterialError> {
    let material = scene.traced_material();
    let prepared = PreparedMaterial::try_new(&material)?;
    let (.., report) = render_prepared_batch(
        (width, height),
        (batch_spp, samples_already_done),
        camera,
        (scene, &prepared),
        accum,
        (num_threads, RowPlan::ALL, stop),
        batch_lighting(scene, camera),
    );
    // A preview keeps the picture of its valid samples.
    warn_solve_failures(&report);
    Ok(report)
}

/// The lighting of a CPU batch seen through `camera`, at the scene's own camera yaw.
fn batch_lighting<'a>(scene: &'a SceneSnapshot, camera: &Camera) -> EnvironmentSource<'a> {
    scene.lighting_for(camera, scene.yaw)
}

/// Traces a CPU batch into `accum`.
///
/// `plan` picks the rows. [`RowPlan::ALL`] traces every image row. [`RowPlan::probe`] traces
/// a few spread rows, stopping when its budget runs out. Returns the rows finished and the time
/// the row loop took, excluding preparation, with what the rows lost to failed field solves.
fn render_prepared_batch(
    (width, height): (u32, u32),
    (batch_spp, samples_already_done): (u32, u32),
    camera: &Camera,
    (scene, prepared): (&SceneSnapshot, &PreparedMaterial<'_>),
    accum: &mut [Vec3],
    (num_threads, plan, stop): (usize, RowPlan, StopCheck<'_>),
    environment: EnvironmentSource<'_>,
) -> (usize, Duration, FrameSolveReport) {
    let num_threads = num_threads.max(1);
    let width_usize = width as usize;
    let height_usize = height as usize;

    let rows: Vec<Option<&mut [Vec3]>> = accum.chunks_mut(width_usize).map(Some).collect();
    // Row slots this batch fills: every image row for a plain batch, the probe's few otherwise.
    let claims = height_usize.min(rows.len()).min(plan.max_rows);
    let rows = Mutex::new(rows);
    let next_row = AtomicUsize::new(0);
    let rows_done = AtomicUsize::new(0);

    // Built once per batch: the plane arena depends on `scene.active_planes` alone (the
    // tools have none), and the kernel's output is the same as building it per sample.
    let plane_soa = build_plane_soa(&scene.active_planes);
    // Each tool's pieces are built once per batch.
    let prepared_tools = pleochroma::geometry::tool::PreparedTools::new(&scene.tools);
    let facet_surfaces = scene.facet_surfaces();
    let surface = scene.surface_scene(&facet_surfaces);
    let finishes = merged_facet_finishes(&scene.facet_finishes, surface.facet_surfaces);

    // The studio lights of the batch's environment, built once for every sample.
    let lights = environment.studio_lights();
    let trace = BatchTrace {
        camera,
        scene,
        size: (width, height),
        samples: (batch_spp, samples_already_done),
        environment,
        geom: StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        plane_soa: &plane_soa,
        prepared_tools: &prepared_tools,
        prepared,
        finishes: &finishes,
        lights: lights.as_ref(),
        surface,
        stop,
    };
    let began = Instant::now();
    let deadline = plan.budget.and_then(|budget| began.checked_add(budget));
    let solve_report = Mutex::new(FrameSolveReport::default());
    // The fault a test injects on the calling thread reaches the row threads too.
    #[cfg(test)]
    let injected = pleochroma::optics::raytracer::InjectedFieldSolveFailure::current();

    run_parts("export-rows", num_threads, |_| {
        #[cfg(test)]
        let _injected =
            pleochroma::optics::raytracer::InjectedFieldSolveFailure::inherit(injected);
        let mut mine = FrameSolveReport::default();
        loop {
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                break;
            }
            let claim = next_row.fetch_add(1, Ordering::Relaxed);
            if claim >= claims {
                break;
            }
            // This claim traces image row `y` into row slot `claim`. A plain batch
            // has step 1, so the two are equal.
            let y = claim * plan.step % height_usize;

            let row = rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)[claim]
                .take()
                .expect("each row slot is claimed by exactly one thread via fetch_add");

            if !trace.trace_row(y, row, &mut mine) {
                break;
            }
            rows_done.fetch_add(1, Ordering::Relaxed);
        }
        merge_report(&solve_report, mine);
    })
    // The export guard reports lane panics as a failed export.
    .unwrap_or_else(|text| std::panic::resume_unwind(Box::new(text)));
    let solve_report = solve_report
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    (rows_done.into_inner(), began.elapsed(), solve_report)
}

#[cfg(test)]
mod tests;
