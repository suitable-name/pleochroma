//! The free-running tracer: [`run_tracer`] traces a sample range in adaptive sub-batches.
//!
//! Each sub-batch is folded into a shared buffer and never touches the socket; see
//! `crate::serve`'s module docs for why that separation matters.

mod reporter;

pub(super) use reporter::Reporter;

use super::{
    emitter::PendingDelta,
    sizing::{BatchRamp, SubbatchSeeds, TARGET_SUBBATCH_FINAL_ONLY},
};
use crate::{
    assets::{self, TrayRef, TrayStop},
    cli::ComputeMode,
    render_core,
    render_core::{
        hybrid::{CachedCalibration, HybridBuffers, HybridInput, JobKey},
        prepared::KitError,
    },
};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::gpu_backend::GpuBackend};
use pleochroma_net::{
    SceneState,
    messages::{ErrorMsg, error_codes},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

/// State shared by `run_tracer` (the writer) and the emitter in `run_stream` (the reader),
/// behind a `Mutex`. The lock is held only for brief updates and drains.
///
/// # The double-buffer swap protocol
///
/// `pending_delta` is the only per-pixel buffer here. The emitter (`emitter::EmitterAccum`)
/// keeps the running total, so the tracer never touches it. `PendingDelta::swap_with`
/// exchanges buffers in O(1) under the lock; the frame build, the fold, downsampling and
/// all socket writes happen after the lock is released.
///
/// A buffer left behind by a swap holds stale data and is never re-zeroed: the next
/// [`PendingDelta::add`] overwrites it entirely rather than accumulating.
pub(super) struct SharedState {
    pub(super) pending_delta: PendingDelta,
    pub(super) samples_done: u32,
    pub(super) finished: bool,
    /// Set when tracing panics. Pathological geometry can get past validation, so tracing
    /// runs inside `catch_unwind`. `run_stream` reports [`StreamOutcome::TracePanicked`].
    pub(super) panicked: bool,
    /// Set when the producer ends early without completion or cancellation (see
    /// [`super::ProducerSink`]). `run_stream` sends it as an `ERROR` with no `DONE`, via
    /// [`super::StreamOutcome::Failed`].
    pub(super) failed: Option<ErrorMsg>,
    /// The producer's own final sum of the whole request, when it has a better one than
    /// the emitter's running total (the coordinator's deterministic chunk-order merge,
    /// see `pleochroma_dispatch::Merger`). Used for the final `FRAME` under
    /// `TransferMode::FinalOnly`, the final `DISPLAY_FRAME`, and `FINAL_IMAGE`; `None`
    /// falls back to the running total. Always `None` for [`run_tracer`].
    pub(super) final_total: Option<Vec<Vec3>>,
    /// Samples of a `FinalImageRequest`'s viewer-reserved range that the coordinator rendered
    /// itself, because the viewer's `CONTRIBUTION` was late or invalid. Always `0` for
    /// [`run_tracer`].
    pub(super) reclaimed_samples: u32,
    /// Set when the coordinator ended the request itself (`ProducerOutcome::Replaced`): the
    /// emitter then answers `DONE { cancelled: true }` as for a viewer `CANCEL`.
    pub(super) replaced: bool,
    /// What the producer registered to be told when the cancel flag is raised
    /// (`ProducerSink::on_cancel`), so a producer that sleeps wakes without polling.
    pub(super) cancel_hook: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Image rows the CPU tracer finished over the whole request, bumped by the tracer threads
    /// without the lock (see `render_core::row_progress`). The heartbeat carries it as
    /// `Progress::rows_done`, so a long sub-batch still shows progress. The tracer carries this
    /// counter into every CPU pass ([`Reporter`]); production holds an `AtomicU64`, a test may
    /// hold a counter that also runs a callback per row.
    pub(super) rows_done: Arc<dyn crate::render_core::row_progress::RowSink>,
    /// How many samples each engine traced in the hybrid sub-batches so far (in-process
    /// statistics, never on the wire). A job that never splits leaves it at zero. Only the
    /// tests read it (the hybrid split check, which needs the `gpu` feature), so only those
    /// test builds keep it.
    #[cfg(all(test, feature = "gpu"))]
    pub(super) engines: crate::render_core::hybrid::EngineSamples<u64>,
    /// The controls and observations of a watched request (tests only).
    #[cfg(test)]
    pub(super) probe: Option<Arc<crate::render_core::hybrid::observe::RequestProbe>>,
    /// What the producer asked to keep until the stream is over
    /// (`ProducerSink::hold_until_emitted`). Last, so it outlives this state's buffers.
    pub(super) held_until_emitted: Option<Box<dyn Send>>,
}

impl SharedState {
    /// A fresh state for a `pixel_count`-pixel request: nothing traced, nothing pending.
    pub(super) fn new(pixel_count: usize) -> Self {
        Self {
            pending_delta: PendingDelta::new(pixel_count),
            samples_done: 0,
            finished: false,
            panicked: false,
            failed: None,
            final_total: None,
            reclaimed_samples: 0,
            replaced: false,
            cancel_hook: None,
            rows_done: Arc::new(AtomicU64::new(0)),
            #[cfg(all(test, feature = "gpu"))]
            engines: crate::render_core::hybrid::EngineSamples::default(),
            #[cfg(test)]
            probe: None,
            held_until_emitted: None,
        }
    }
}

/// One tracer job's fixed inputs, bundled so [`run_tracer`] takes them as one value.
pub(super) struct TracerJob {
    pub(super) scene: SceneState,
    pub(super) first_sample: u32,
    pub(super) samples: u32,
    pub(super) threads: usize,
    /// `--only-gpu`, `--only-cpu` or the hybrid default. Only hybrid attempts a split
    /// calibration.
    pub(super) compute_mode: ComputeMode,
    /// The request's Stone Shadow and Tray Reflection, resolved by [`run_tracer`] before its
    /// first sub-batch and held for the whole run. A coordinator lane shares one pin across
    /// the chunks of a job, so the map and mirror are built once per job, not per chunk.
    pub(super) pin: Arc<assets::TrayPin>,
    /// The duration the sub-batches adapt toward: short for a streamed request, long for one
    /// that sends its radiance once (see `super::sizing`'s "Why two targets").
    pub(super) subbatch: Duration,
    /// The converged sub-batch sizes this job starts from and stores into: the process-wide
    /// store in production, a store of its own in a test.
    pub(super) seeds: SubbatchSeeds,
    /// Keeps the split a calibration (or the cache) gave for the whole job instead of letting
    /// the sub-batches blend it toward the measured throughputs. Only a test sets it, to pin
    /// the share each engine takes.
    pub(super) hold_split: bool,
}

/// Traces `[job.first_sample, job.first_sample + job.samples)` in adaptive sub-batches (see
/// [`next_batch_size`]) and folds each into `state.pending_delta`. Never touches the socket.
///
/// `cancel` is checked between sub-batches and mid-dispatch: the GPU path stops within its chunk
/// and the CPU path whenever a thread claims an image row (pinned by
/// `a_cpu_pass_claims_no_row_once_cancel_is_raised`), so the latency is one row (CPU) or
/// one chunk (GPU), not a whole sub-batch. A cancelled dispatch folds nothing.
/// Ray-Traced scenes take the deterministic path in [`trace_all_batches`] instead.
///
/// # Hybrid CPU+GPU
///
/// Only `ComputeMode::Hybrid` with `samples >= render_core::hybrid::HYBRID_MIN_SPP` on a
/// scene the GPU can trace (`render_core::scene_uses_gpu`) attempts a split, through
/// [`render_core::hybrid::calibrate_cached`]. `OnlyGpu` and `OnlyCpu` use a single engine:
/// GPU-first with per-frame CPU fallback, or CPU only through [`GpuBackend::disabled`].
///
/// The calibration cache is keyed on the job's [`JobKey`], so later jobs with the same resource
/// profile reuse the decision instead of probing again. See [`CachedCalibration`] for the
/// outcomes. A job that ran a split writes its final blend back through
/// [`render_core::hybrid::finalize_split_cache`]. The sub-batch size is cached the same way, via
/// [`SubbatchSeeds`], for every compute mode.
///
/// Runs inside `catch_unwind`: a panic in the tracer sets `state.panicked` rather than
/// silently ending this thread.
///
/// # The Stone Shadow and the Tray Reflection
///
/// The map and the mirror are resolved through `job.pin` before the first sub-batch and held
/// until the run ends, so the build is not timed as part of a sub-batch. A map or mirror that
/// cannot be built ends the run with `state.failed` set to a `VALIDATION_FAILED` error carrying
/// `TrayShadowOff::message()` or `TrayMirrorOff::message()`. A cancellation during the build
/// ends it like any other cancellation. Nothing is traced without the shadow or the mirror the
/// scene asked for.
pub(super) fn run_tracer(
    job: &TracerJob,
    gpu: &GpuBackend,
    state: &Arc<Mutex<SharedState>>,
    cancel: &AtomicBool,
    progress_tx: &mpsc::Sender<()>,
) {
    run_reported(job, gpu, &Reporter::new(state, progress_tx), cancel);
}

fn run_reported(job: &TracerJob, gpu: &GpuBackend, reporter: &Reporter<'_>, cancel: &AtomicBool) {
    let state = reporter.state;
    // The coordinator may share a live backend among lanes. Geometry eligibility
    // alone does not enforce a lane's CPU-only choice.
    let disabled = (job.compute_mode == ComputeMode::OnlyCpu).then(GpuBackend::disabled);
    let gpu = disabled.as_ref().unwrap_or(gpu);
    // Computed once so the calibration and sub-batch sizing caches share one key (see
    // `render_core::hybrid::job_key`).
    let key = render_core::hybrid::job_key(gpu, &job.scene, job.threads, job.compute_mode);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match job.pin.resolve(&job.scene, cancel) {
            Ok(tray) => {
                render_core::note_tray_route(&job.scene, gpu);
                trace_all_batches(key, job, tray.view(), gpu, reporter, cancel)
                    .err()
                    .map(|error| error.to_string())
            }
            Err(TrayStop::Cancelled) => None,
            Err(TrayStop::Refused(message)) => Some(message.to_owned()),
        }
    }));

    let mut guard = crate::blocks::lock::lock(state);
    guard.finished = true;
    guard.panicked = result.is_err();
    if let Ok(Some(message)) = &result {
        guard.failed = Some(ErrorMsg {
            code: error_codes::VALIDATION_FAILED,
            request_id: None,
            message: (*message).clone(),
        });
    }
    if job.scene.engine.is_ray()
        && guard.failed.is_none()
        && !guard.panicked
        && !cancel.load(Ordering::Acquire)
        && guard.samples_done != job.samples
    {
        guard.failed = Some(ErrorMsg {
            code: error_codes::UNSUPPORTED_REQUEST,
            request_id: None,
            message: "the renderer could not trace the complete requested sample range".to_owned(),
        });
    }
    drop(guard);
    let _ = reporter.progress_tx.send(());
}

/// Traces a Ray-Traced (Whitted) job against `tray`: one sample first, then up to four at a
/// time, folding each part in through `reporter` until the job's samples are done, `cancel` is
/// set or the tracer refuses the job.
fn trace_ray_job(job: &TracerJob, tray: TrayRef<'_>, reporter: &Reporter<'_>, cancel: &AtomicBool) {
    let mut produced: u32 = 0;
    let mut pass = Vec::new();
    let pixels = job.scene.width as usize * job.scene.height as usize;
    // No spectral probes consume or repeat these absolute deterministic taps.
    while produced < job.samples && !cancel.load(Ordering::Acquire) {
        let count = if produced == 0 {
            1
        } else {
            (job.samples - produced).min(4)
        };
        let first = job.first_sample + produced;
        if !reporter.single_pass((first, count), &mut produced, &mut pass, pixels, |target| {
            let outcome = render_core::whitted::trace_frame_counted(
                &job.scene,
                tray,
                (first, count),
                (job.threads, job.compute_mode != ComputeMode::OnlyCpu),
                cancel,
                target,
                Some(&*reporter.rows),
            );
            if let render_core::whitted::TraceOutcome::Refused(reason) = &outcome {
                tracing::warn!("pleochroma-worker: a Ray-Traced job was refused: {reason}");
            }
            outcome.is_done()
        }) {
            break;
        }
    }
}

/// Traces the whole job against the resolved `tray`: a hybrid split when the job qualifies,
/// then the adaptive sub-batch loop, folding each result in through `reporter`.
///
/// The caches are written back only on normal completion. A panic unwinds past that step, so
/// a partial job never stores a bogus value.
///
/// # Errors
///
/// [`KitError`] when a Path-Traced scene has no valid camera or its material cannot be
/// prepared; nothing is traced then.
fn trace_all_batches(
    key: JobKey,
    job: &TracerJob,
    tray: TrayRef<'_>,
    gpu: &GpuBackend,
    reporter: &Reporter<'_>,
    cancel: &AtomicBool,
) -> Result<(), KitError> {
    if job.scene.engine.is_ray() {
        trace_ray_job(job, tray, reporter, cancel);
        return Ok(());
    }
    let mut produced: u32 = 0;
    let mut ramp = BatchRamp::seeded(job.seeds.seeded(key, job.subbatch), job.subbatch);

    let mut hybrid_bufs = HybridBuffers::default();
    // Only `Hybrid` attempts a split. A scene the GPU cannot trace is CPU-only and never
    // calibrates one either.
    let gpu_frac: Option<f64> = if matches!(job.compute_mode, ComputeMode::Hybrid)
        && job.samples >= render_core::hybrid::HYBRID_MIN_SPP
        && (reporter.host_double() || render_core::scene_uses_gpu(&job.scene, gpu))
    {
        calibrate_hybrid_split(
            key,
            gpu,
            (job, tray),
            reporter,
            cancel,
            &mut produced,
            &mut hybrid_bufs.sum,
        )
    } else {
        None
    };
    // Only a job that started on the split path finalizes the split cache, so it never
    // evicts an entry it did not create.
    let started_on_split_path = gpu_frac.is_some();
    let final_split = trace_path_batches(
        (job, tray),
        gpu,
        reporter,
        cancel,
        produced,
        &mut ramp,
        (gpu_frac, hybrid_bufs),
    )?;

    // Store the converged size for later jobs with the same resource profile and target.
    job.seeds.remember(key, job.subbatch, ramp.converged());
    if started_on_split_path {
        render_core::hybrid::finalize_split_cache(key, final_split);
    }
    Ok(())
}

/// Runs the adaptive loop from the calibrated sample count and returns the final split.
/// Both paths reuse the same prepared scene and CPU workers for every batch.
fn trace_path_batches(
    (job, tray): (&TracerJob, TrayRef<'_>),
    gpu: &GpuBackend,
    reporter: &Reporter<'_>,
    cancel: &AtomicBool,
    mut produced: u32,
    ramp: &mut BatchRamp,
    (mut gpu_frac, mut hybrid_bufs): (Option<f64>, HybridBuffers),
) -> Result<Option<f64>, KitError> {
    let held_split = gpu_frac.filter(|_| job.hold_split);

    let pixel_count = job.scene.width as usize * job.scene.height as usize;
    // A cached GPU-only decision or a declined probe leaves no hybrid pass to run.
    if gpu_frac.is_none() {
        hybrid_bufs.sum = Vec::new();
    }
    #[cfg(test)]
    {
        hybrid_bufs.host_double = reporter.host_double();
    }
    // What both engines read of the scene, the zone kernels of its material and the CPU threads,
    // built or started once for the request and not per sub-batch.
    render_core::with_cpu_kit(
        &job.scene,
        tray,
        job.threads,
        Some(&*reporter.rows),
        |prepared| -> Result<(), KitError> {
            let prepared = &prepared.reporting(&reporter.pass_lost);
            while produced < job.samples {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let this_batch = ramp.next(job.samples - produced);
                let batch_first = job.first_sample + produced;

                let start = Instant::now();
                if gpu_frac.is_some() {
                    let done = render_core::hybrid::hybrid_trace_into(
                        gpu,
                        HybridInput {
                            scene: &job.scene,
                            range: render_core::SampleSpan::new(batch_first, this_batch),
                            threads: job.threads,
                            cancel,
                            tray,
                            prepared: Some(prepared),
                            rows: None,
                        },
                        &mut gpu_frac,
                        &mut hybrid_bufs,
                    )?;
                    if !done {
                        break;
                    }
                    if let Some(held) = held_split {
                        gpu_frac = Some(held);
                    }
                    #[cfg(all(test, feature = "gpu"))]
                    reporter.record_engines(hybrid_bufs.engines);
                    reporter.fold_owned(
                        batch_first,
                        this_batch,
                        &mut hybrid_bufs.sum,
                        &mut produced,
                    );
                    #[cfg(test)]
                    reporter.observe(&hybrid_bufs.shares);
                } else if !reporter.single_pass(
                    (batch_first, this_batch),
                    &mut produced,
                    &mut hybrid_bufs.sum,
                    pixel_count,
                    |target| {
                        render_core::trace_samples_with_gpu_prepared(
                            gpu,
                            prepared,
                            (batch_first, this_batch),
                            job.threads,
                            cancel,
                            target,
                            tray,
                        )
                        .is_done()
                    },
                ) {
                    break;
                }
                let elapsed = start.elapsed();
                #[cfg(test)]
                crate::test_support::trace::observed::note(
                    crate::test_support::trace::observed::Event::Pass(batch_first, this_batch),
                );

                // The controller is told the samples really traced, not the ramp's size.
                ramp.record(this_batch, elapsed);
            }
            Ok(())
        },
    )??;
    Ok(gpu_frac)
}

/// What [`trace_range`] traced: the summed radiance of a PREFIX of the range.
pub struct TracedRange {
    /// Summed radiance of the first `done` samples, `width * height` long.
    pub sum: Vec<Vec3>,
    /// Samples traced (a prefix: tracing stops between sub-batches on cancel).
    pub done: u32,
    /// The tracer panicked (`sum`/`done` still hold what came before it).
    pub panicked: bool,
    /// What the `done` samples lost to failed field solves.
    pub lost: FrameSolveReport,
    /// Tracing stopped short without cancellation or a panic.
    pub failed: Option<ErrorMsg>,
    /// Samples each engine traced in the hybrid sub-batches (zero for a job that never
    /// split, and for the calibration probe's own samples). Only the `gpu` test builds keep it.
    #[cfg(all(test, feature = "gpu"))]
    pub engines: crate::render_core::hybrid::EngineSamples<u64>,
}

/// Traces `[first_sample, first_sample + samples)` of `scene` synchronously on this thread, with
/// the same tracer a streamed request uses ([`run_tracer`]).
///
/// It stops between sub-batches once `cancel` is set. A coordinator lane runs this per chunk.
///
/// `pin` is the chunk's job's Stone Shadow and Tray Reflection pin ([`TracerJob::pin`]).
/// A lane keeps one per job, so every chunk reads the map and mirror the first chunk
/// resolved. A map or mirror that cannot be built comes back as `failed`, as in [`run_tracer`].
pub fn trace_range(
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    threads: usize,
    compute_mode: ComputeMode,
    gpu: &GpuBackend,
    cancel: &AtomicBool,
    pin: &Arc<assets::TrayPin>,
) -> TracedRange {
    trace_range_seeded(
        scene,
        (first_sample, samples),
        (threads, compute_mode),
        gpu,
        (cancel, pin),
        &SubbatchSeeds::process(),
    )
}

/// [`trace_range`] with the store of converged sub-batch sizes named by the caller (a test
/// passes [`SubbatchSeeds::isolated`], so it shares no seed with any other test).
pub fn trace_range_seeded(
    scene: &SceneState,
    range: (u32, u32),
    (threads, compute_mode): (usize, ComputeMode),
    gpu: &GpuBackend,
    (cancel, pin): (&AtomicBool, &Arc<assets::TrayPin>),
    seeds: &SubbatchSeeds,
) -> TracedRange {
    trace_range_inner(
        scene,
        range,
        (threads, compute_mode),
        gpu,
        (cancel, pin),
        (seeds, false),
        None,
    )
}

/// [`trace_range_seeded`] counting its CPU rows on `rows` instead of its own counter, so a test
/// can run code after every row (see `render_core::row_progress::OnRow`).
#[cfg(test)]
pub fn trace_range_counting(
    scene: &SceneState,
    range: (u32, u32),
    (threads, compute_mode): (usize, ComputeMode),
    gpu: &GpuBackend,
    (cancel, pin): (&AtomicBool, &Arc<assets::TrayPin>),
    (seeds, rows): (&SubbatchSeeds, Arc<dyn render_core::row_progress::RowSink>),
) -> TracedRange {
    trace_range_inner(
        scene,
        range,
        (threads, compute_mode),
        gpu,
        (cancel, pin),
        (seeds, false),
        Some(rows),
    )
}

/// [`trace_range_seeded`] that keeps the split the job starts on (a calibration or a cache
/// entry) for every sub-batch, so a test reads the share each engine takes without the blend
/// moving it. Its one user, the hybrid split test, needs the `gpu` feature.
#[cfg(all(test, feature = "gpu"))]
pub fn trace_range_held_split(
    scene: &SceneState,
    range: (u32, u32),
    (threads, compute_mode): (usize, ComputeMode),
    gpu: &GpuBackend,
    (cancel, pin): (&AtomicBool, &Arc<assets::TrayPin>),
    seeds: &SubbatchSeeds,
) -> TracedRange {
    trace_range_inner(
        scene,
        range,
        (threads, compute_mode),
        gpu,
        (cancel, pin),
        (seeds, true),
        None,
    )
}

fn trace_range_inner(
    scene: &SceneState,
    (first_sample, samples): (u32, u32),
    (threads, compute_mode): (usize, ComputeMode),
    gpu: &GpuBackend,
    (cancel, pin): (&AtomicBool, &Arc<assets::TrayPin>),
    (seeds, hold_split): (&SubbatchSeeds, bool),
    rows: Option<Arc<dyn render_core::row_progress::RowSink>>,
) -> TracedRange {
    let pixel_count = scene.width as usize * scene.height as usize;
    // No emitter races this run. Keep its only pending frame local to the reporter.
    let state = Arc::new(Mutex::new(SharedState::new(0)));
    if let Some(rows) = rows {
        crate::blocks::lock::lock(&state).rows_done = rows;
    }
    let (progress_tx, _progress_rx) = mpsc::channel();
    let reporter = Reporter::synchronous(&state, &progress_tx);
    let job = TracerJob {
        // The job's scene is held as received (a joined worker poses its own copy), so each
        // chunk poses it here.
        scene: render_core::pose::posed_scene(scene).into_owned(),
        first_sample,
        samples,
        threads,
        compute_mode,
        pin: Arc::clone(pin),
        // The chunk's sum is returned once, at the end.
        subbatch: TARGET_SUBBATCH_FINAL_ONLY,
        seeds: seeds.clone(),
        hold_split,
    };
    run_reported(&job, gpu, &reporter, cancel);
    reporter.finish_synchronous();
    let mut range = take_traced_range(&state);
    // A refused job or a cancellation before the first dispatch allocated no pixels.
    if range.sum.is_empty() {
        range.sum.resize(pixel_count, Vec3::ZERO);
    }
    range
}

/// The result of a finished synchronous run, taken out of its own `state`: the pending buffer
/// itself becomes [`TracedRange::sum`], with no second full-frame buffer allocated to swap it
/// into and no copy of it.
pub(super) fn take_traced_range(state: &Mutex<SharedState>) -> TracedRange {
    let mut guard = crate::blocks::lock::lock(state);
    let mut delta = std::mem::replace(&mut guard.pending_delta, PendingDelta::new(0));
    let lost = delta.take_lost();
    let (mut sum, range) = delta.into_parts();
    let panicked = guard.panicked;
    let failed = guard.failed.take();
    #[cfg(all(test, feature = "gpu"))]
    let engines = guard.engines;
    drop(guard);
    // A panic may have interrupted a first direct CPU pass after writing some rows.
    if panicked && range.is_none() {
        sum.fill(Vec3::ZERO);
    }
    TracedRange {
        sum,
        done: range.map_or(0, |(_, n)| n),
        panicked,
        lost,
        failed,
        #[cfg(all(test, feature = "gpu"))]
        engines,
    }
}

/// Calibrates a hybrid split for a job that already qualifies for one (see [`run_tracer`]).
///
/// Folds the samples the probe produced (`0` on a cache hit; see [`CachedCalibration`]) and
/// returns the initial `gpu_frac` for the sub-batch loop. Only `Split` returns `Some`; every
/// other outcome leaves the job on the single-engine path.
fn calibrate_hybrid_split(
    key: JobKey,
    gpu: &GpuBackend,
    (job, tray): (&TracerJob, TrayRef<'_>),
    reporter: &Reporter<'_>,
    cancel: &AtomicBool,
    produced: &mut u32,
    calib_buf: &mut Vec<Vec3>,
) -> Option<f64> {
    let pixel_count = job.scene.width as usize * job.scene.height as usize;
    calib_buf.resize(pixel_count, Vec3::ZERO);
    // A kit of the probe's own, so its CPU sample reports what it loses. A material that
    // cannot be prepared declines the split; the pass that follows refuses it.
    let calibration =
        render_core::prepared::with_unpooled_kit(&job.scene, Some(&*reporter.rows), |kit| {
            render_core::hybrid::calibrate_cached(
                key,
                gpu,
                HybridInput {
                    scene: &job.scene,
                    range: render_core::SampleSpan::new(job.first_sample, job.samples),
                    threads: job.threads,
                    cancel,
                    tray,
                    prepared: Some(&kit.reporting(&reporter.pass_lost)),
                    rows: None,
                },
                calib_buf,
            )
        })
        .unwrap_or(CachedCalibration::GpuDeclined);
    fold_calibration(calibration, job.first_sample, reporter, calib_buf, produced)
}

/// Folds the samples a calibration left in `calib_buf`, the first of them `first_sample`, and
/// returns the split the job starts on. Only `Split` returns `Some`.
pub(super) fn fold_calibration(
    calibration: CachedCalibration,
    first_sample: u32,
    reporter: &Reporter<'_>,
    calib_buf: &mut Vec<Vec3>,
    produced: &mut u32,
) -> Option<f64> {
    let (split, consumed) = match calibration {
        CachedCalibration::Split { gpu_frac, consumed } => (Some(gpu_frac), consumed),
        CachedCalibration::GpuOnly { consumed } | CachedCalibration::Cancelled { consumed } => {
            (None, consumed)
        }
        CachedCalibration::GpuDeclined => (None, 0),
    };
    if consumed == 0 {
        // The probe's samples are discarded, and what they lost with them.
        drop(reporter.take_pass_lost());
    } else {
        reporter.fold_owned(first_sample, consumed, calib_buf, produced);
        #[cfg(test)]
        reporter.observe(&crate::render_core::hybrid::observe::EngineRange::of_probe(
            first_sample,
            consumed,
        ));
    }
    split
}
