//! Executing a viewer's request on the coordinator: routing, job fan-out, final
//! pictures and the job limits.
//!
//! # Routes
//!
//! [`plan::plan`] decides per request. A request only the own lane would serve (every
//! `Interactive` request of a `serve --render --interactive-workers 0` coordinator, and
//! any request no joined worker could take) is streamed **directly**, exactly like a plain
//! worker. Anything else is a **job**: a `pleochroma_dispatch::LanePool` over
//! `[first_sample, first_sample + samples)` with one lane per checked-out joined worker
//! plus the own lane, run on a producer thread ([`producer`]) while this connection's
//! thread emits through the same `crate::stream_emit` emitter a plain worker uses.
//!
//! # Small pictures
//!
//! A `Batch` request that is little work -- its estimated render time on the fastest
//! eligible joined worker is under [`JobConfig::whole_image_secs`] (from that computer's
//! whole throughput in the load book, else one connection's rate from the rate book), or,
//! with no rate measured yet, its `pixels * samples` is at most
//! [`JobConfig::whole_image_pixel_samples`] -- is a **whole-image** job: one lane renders
//! the whole picture (one chunk once that lane's rate is known). Splitting a picture that
//! takes milliseconds would only wait for the slowest lane. The picture goes where it is
//! expected to be done first (`load::decide`): an idle joined connection, the own lane
//! (whose pictures share its GPU), or a busy joined computer it then waits for, behind the
//! pictures that have waited longer. While a speed that choice weighs is not measured yet,
//! the fastest idle joined worker takes it, else the own lane. Such jobs do not queue in the
//! viewer's FIFO: one viewer runs up to [`JobConfig::jobs_per_viewer`] of them at once (a
//! GUI batch keeps several pictures in flight on separate connections), each on its own
//! worker connection, bounded by the memory budget. The request's log line says
//! `whole_image`, the number of lanes it ran on and on which machines (`on`).
//!
//! # What the viewer receives from a job
//!
//! - `FRAME`: the sum of every chunk merged since the last emit, `first_sample =
//!   request.first_sample`, `samples` exact -- a SET of samples inside the request, not
//!   a contiguous range (see `pleochroma_net`'s `FrameHeader` docs). Encoded with the
//!   viewer's negotiated encoding. Under `FinalOnly` the one `FRAME` is the pool's
//!   deterministic chunk-order merge (`pleochroma_dispatch::Merger`).
//! - `PREVIEW`: downsampled from the coordinator's own merged total.
//! - `DISPLAY_FRAME` (`TransferMode::DisplayOnly`): the merged sum averaged, denoised
//!   and tone-mapped with the GUI's own `pleochroma::renderer::frame_denoise`, guides
//!   from the coordinator's own primary-ray prepass (computed once per request from its
//!   pose and geometry), at most one denoise in flight -- the same for a job and for the
//!   direct own-lane route (see `crate::stream_emit`'s display module).
//! - `FINAL_IMAGE` (`FinalImageRequest`): the merged sum tone-mapped with the GUI
//!   export's own function (see `crate::stream_emit`'s picture module).
//! - `PROGRESS` at least every 2 s, also while the job waits for its turn or a worker.
//! - `DONE` exactly once, `samples_done == samples`, when complete.
//! - A viewer `CANCEL` or a pipelined request cancels the pool; every joined lane sends
//!   `CANCEL` to its worker and waits (bounded, 10 s) for `DONE { cancelled }`; then
//!   `DONE { cancelled: true }`.
//! - Every lane lost: `ERROR(ALL_WORKERS_LOST)` and no `DONE`.
//!
//! # Limits
//!
//! Jobs charge [`limits::job_estimate_bytes`] against the coordinator's memory budget
//! (`--max-job-memory-mib`, default 2 GiB) and are refused past it: the job's own
//! frame buffers ([`limits::FRAME_BUFFERS_PER_JOB`]), the viewer contribution's and the
//! HDR map's bytes when it has them, and [`limits::FRAME_BUFFERS_PER_LANE`] frame
//! buffers for every lane, and the job's own allowance of chunks parked ahead of the merge
//! frontier ([`limits::parked_bytes`]: one frame per lane plus one). The lane part is charged
//! once the lanes are checked out; a job whose lanes do not all fit runs on as many as do and
//! is refused only when not even one fits (a maximum-size 8K job needs about 3.7 GiB with one
//! lane, so it needs a raised `--max-job-memory-mib`). A job whose frontier chunk stalls
//! parks only up to its own allowance and then holds its lanes back; it never takes memory
//! other jobs were promised.
//!
//! The per-viewer limit follows what a job takes, not its transfer mode. A job that takes
//! joined workers and is not a live view (`Batch` with any transfer mode, and every
//! `FinalImageRequest`) waits in its viewer's FIFO: one active job per viewer certificate;
//! whole-image jobs count against [`JobConfig::jobs_per_viewer`] instead. A live view
//! (`Interactive`) that takes workers is not queued: the newest request of a viewer wins and
//! the coordinator itself ends the older ones ([`supersede`]), whether or not the client
//! cancels them. Direct own-lane requests are exempt: they behave exactly like a plain
//! worker's.
//!
//! # Waiting for a worker
//!
//! A request that finds every worker connection busy waits for its turn; it does not fail
//! ([`waiting`]). The requests wait in one first-come-first-served queue, the viewer is
//! heartbeated with `PROGRESS` meanwhile, and a request fails only when no joined worker
//! can take it at all or it is cancelled. A running job's late-lane feed leaves an idle
//! connection to a waiting request that could use it.
//!
//! # HDR scenes
//!
//! Before an HDR request gets here the request loop holds its map
//! (`crate::assets::ensure_held`: the coordinator's own cache, else one `NEED_ASSET` to
//! the viewer). The job then takes only joined workers that advertise `hdr`
//! ([`super::LaneNeed`]), and each of them that lacks the map asks the coordinator,
//! which answers from the held copy (see `super::lanes`).
//!
//! # Load balancing across lanes of very different speed
//!
//! [`RateBook`] is shared coordinator-wide ([`Coordinator::rates`]), not per viewer
//! connection, so a GUI export's successive one-shot connections (a fresh `ViewerSession`
//! per chunk, see `crate::serve::connection::worker`) keep the calibrated rate of each
//! joined worker instead of re-probing it on every chunk. Keyed by [`WorkerIdentity`] (a
//! worker's certificate fingerprint when it has one, else its ephemeral registration id), so
//! the rate also survives that worker's own reconnects.
//!
//! `pleochroma_dispatch::pool::epoch::Epoch::want` sizes each lane's next chunk with
//! `pleochroma_dispatch::ChunkPolicy::tail_aware_samples`: the smaller of the plain
//! target-duration chunk and that lane's proportional share of the run's remaining
//! samples (by rate, summed over every lane of the job). Ordinary chunk sizing is
//! unaffected while samples are plentiful; only the run's tail shrinks. This keeps a slow
//! lane (the coordinator's own GPU, for example) from claiming an oversized last slice
//! and leaving a fast joined worker idle in `Epoch::claim` for that whole chunk.

mod acquire;
#[cfg(test)]
mod admission_bytes_tests;
mod batches;
mod config;
mod errors;
mod final_image;
mod finish;
#[cfg(test)]
mod lane_books_tests;
#[cfg(test)]
mod lane_end_tests;
mod late;
mod limits;
mod load;
#[cfg(test)]
mod memory_tests;
#[cfg(test)]
mod own_lane_tests;
mod own_slot;
mod place;
mod plan;
mod producer;
mod rates;
mod served;
#[cfg(test)]
mod share_refusal_tests;
#[cfg(test)]
mod stream_tests;
mod supersede;
#[cfg(test)]
mod viewer_share_tests;
mod waiting;
#[cfg(test)]
mod waiting_tests;
#[cfg(test)]
mod whole_image_tests;
#[cfg(test)]
mod wiring_tests;

pub use config::JobConfig;
#[cfg(test)]
use final_image::final_image_preview_config;
pub use final_image::serve_final_image;
use limits::{MemoryBudget, ViewerQueues};
pub use limits::{job_bytes, lane_bytes, parked_bytes};
pub(in crate::coordinator) use load::{LoadBook, Ticket};
pub use own_slot::{OwnLaneSlot, OwnLaneState};
pub use plan::InteractivePin;
use plan::{Ask, JobPlan, Route, WorkerPick};
#[cfg(test)]
pub use rates::WorkerIdentity;
pub use rates::{LaneKey, RateBook};
pub(in crate::coordinator) use served::machines_text;
use supersede::Supersession;
use waiting::WaitQueue;

use super::{Registry, Router};
use crate::{
    assets::{AssetCache, HeldAsset},
    cli::ComputeMode,
    stream_emit::{
        self, FinalEncoder, Output, StreamOutcome, StreamSpec, TimeoutRead, TimeoutWrite, Tonemap,
    },
    validate,
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::{
    ErrorMsg, NetError, PayloadEncoding, RenderCapability, RenderRequest, StreamEvent,
    adaptive::PeerLink, error_codes,
};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    sync::{Arc, Mutex},
    time::Instant,
};

/// The coordinator's own render lane (`serve --render`).
#[derive(Clone)]
pub struct OwnLaneSetup {
    /// The process's GPU backend (disabled for `--only-cpu`).
    pub gpu: Arc<GpuBackend>,
    /// CPU tracer threads.
    pub threads: usize,
    /// `--only-gpu`/`--only-cpu`/hybrid.
    pub compute_mode: ComputeMode,
}

/// The process-wide coordinator state every viewer connection shares.
pub struct Coordinator {
    registry: Option<Arc<Registry>>,
    /// The own lane, switchable while the coordinator runs (see [`OwnLaneSlot`]); shared with
    /// the batch router.
    own: Arc<OwnLaneSlot>,
    interactive_workers: u32,
    /// `--pin-interactive-worker` (advanced), see [`InteractivePin`].
    interactive_pin: Option<InteractivePin>,
    budget: MemoryBudget,
    queues: ViewerQueues,
    /// The requests that have no lane yet and wait for a worker, first come first served.
    waiting: WaitQueue,
    /// Which live-view job of each viewer is the newest (the older ones are ended).
    supersession: Supersession,
    config: Mutex<JobConfig>,
    /// The 8-bit conversion of every `FINAL_IMAGE` this coordinator writes: [`Tonemap`], the GUI
    /// export's own, unless a test holds it (see `Self::set_final_encoder`).
    final_encoder: Mutex<Arc<dyn FinalEncoder>>,
    /// The HDR asset cache every job's map is held through.
    assets: Option<Arc<AssetCache>>,
    /// Every joined worker's (and the own lane's) measured rate, shared by every
    /// viewer connection this process serves -- see [`Self::rates`].
    rates: Arc<Mutex<RateBook>>,
    /// The whole-image pictures each machine holds and its measured whole throughput (see
    /// [`load`]).
    load: Arc<LoadBook>,
    /// The batch router, when viewers' preview batches are routed over every machine (see
    /// [`Self::with_batches`]).
    batches: Option<Arc<Router>>,
}

impl Coordinator {
    /// A coordinator over `registry` (the worker port's, if open) and `own` (with `--render`).
    ///
    /// It takes at most `interactive_workers` workers per `Interactive`
    /// request (`0`: none besides the own lane, `u32::MAX`: every idle eligible one) and
    /// holding at most `max_job_bytes` in in-flight jobs.
    #[must_use]
    pub fn new(
        registry: Option<Arc<Registry>>,
        own: Option<OwnLaneSetup>,
        interactive_workers: u32,
        max_job_bytes: u64,
    ) -> Self {
        Self {
            registry,
            own: Arc::new(OwnLaneSlot::new(own)),
            interactive_workers,
            interactive_pin: None,
            budget: MemoryBudget::new(max_job_bytes),
            queues: ViewerQueues::default(),
            waiting: WaitQueue::default(),
            supersession: Supersession::default(),
            config: Mutex::new(JobConfig::default()),
            final_encoder: Mutex::new(Arc::new(Tonemap)),
            assets: None,
            rates: Arc::new(Mutex::new(RateBook::default())),
            load: Arc::new(LoadBook::default()),
            batches: None,
        }
    }

    /// Gives the coordinator its HDR asset cache: HDR jobs hold their map through it and forward it
    /// to joined workers.
    ///
    /// Without one, HDR scenes are refused (see `crate::assets::policy`).
    #[must_use]
    pub fn with_assets(mut self, assets: Option<Arc<AssetCache>>) -> Self {
        self.assets = assets;
        self
    }

    /// Sets the small-picture knobs of the job config (`serve --whole-image-secs`,
    /// `--whole-image-pixel-samples`, `--jobs-per-viewer`; see [`JobConfig`]).
    ///
    /// A `jobs_per_viewer` of 0 becomes 1.
    #[must_use]
    pub fn with_small_pictures(
        self,
        whole_image_secs: f64,
        whole_image_pixel_samples: u64,
        jobs_per_viewer: u32,
    ) -> Self {
        self.set_job_config(JobConfig {
            whole_image_secs,
            whole_image_pixel_samples,
            jobs_per_viewer: jobs_per_viewer.max(1),
            ..self.job_config()
        });
        self
    }

    /// The HDR asset cache, if the coordinator keeps one.
    #[must_use]
    pub const fn assets(&self) -> Option<&Arc<AssetCache>> {
        self.assets.as_ref()
    }

    /// Pins `label`'s worker for `Interactive` requests that take workers (`serve
    /// --pin-interactive-worker`, see [`InteractivePin`]).
    ///
    /// `None` keeps the plain fastest-first pick.
    #[must_use]
    pub fn with_interactive_pin(mut self, label: Option<String>) -> Self {
        self.interactive_pin = label.map(InteractivePin::new);
        self
    }

    /// The pinned interactive worker, if any.
    #[must_use]
    pub const fn interactive_pin(&self) -> Option<&InteractivePin> {
        self.interactive_pin.as_ref()
    }

    /// The current job scheduling knobs.
    #[must_use]
    pub fn job_config(&self) -> JobConfig {
        *crate::blocks::lock::lock(&self.config)
    }

    /// Replaces the job scheduling knobs for jobs started from now on.
    pub fn set_job_config(&self, config: JobConfig) {
        *crate::blocks::lock::lock(&self.config) = config;
    }

    /// Changes the job scheduling knobs in one step: `edit` runs on a copy of the knobs under
    /// the lock, so two changes at once cannot lose each other's fields. Returns whether
    /// anything changed; an edit that leaves the knobs as they were stores nothing.
    pub fn update_job_config(&self, edit: impl FnOnce(&mut JobConfig)) -> bool {
        let mut config = crate::blocks::lock::lock(&self.config);
        let mut next = *config;
        edit(&mut next);
        if next == *config {
            return false;
        }
        *config = next;
        true
    }

    /// The conversion a job's `FINAL_IMAGE` goes through.
    fn final_encoder(&self) -> Arc<dyn FinalEncoder> {
        Arc::clone(&crate::blocks::lock::lock(&self.final_encoder))
    }

    /// Replaces the conversion of the `FINAL_IMAGE`s written from now on, so a test can hold it at
    /// a known point.
    #[cfg(test)]
    pub fn set_final_encoder(&self, encoder: Arc<dyn FinalEncoder>) {
        *crate::blocks::lock::lock(&self.final_encoder) = encoder;
    }

    /// The joined-worker registry, if the worker port is open.
    #[must_use]
    pub const fn registry(&self) -> Option<&Arc<Registry>> {
        self.registry.as_ref()
    }

    /// The own lane as it is now: `Some` while this computer renders with its own lane.
    ///
    /// A copy: the lane can be switched while the coordinator runs ([`Self::own_slot`]), so
    /// each user asks when it needs the lane and keeps what it got.
    #[must_use]
    pub fn own(&self) -> Option<OwnLaneSetup> {
        self.own.current()
    }

    /// The own lane's live setting, for the one place that switches it and for the status.
    #[must_use]
    pub const fn own_slot(&self) -> &Arc<OwnLaneSlot> {
        &self.own
    }

    /// Makes the own lane one that can be switched on later although it is off now: the batch
    /// router is made for it, and `idle` is what the lane comes back as.
    #[must_use]
    pub fn with_switchable_own_lane(self, idle: OwnLaneSetup) -> Self {
        self.own.make_switchable(idle);
        self
    }

    /// Jobs queued for or holding a viewer's FIFO turn, over every viewer (a test waits on it to
    /// know a request is parked in its viewer's queue).
    #[cfg(test)]
    #[must_use]
    pub fn queued_jobs(&self) -> usize {
        self.queues.queued_total()
    }

    /// Requests parked in the coordinator's first-come-first-served wait for an idle worker (a
    /// test waits on it to know a request is parked in `acquire_lanes`).
    #[cfg(test)]
    #[must_use]
    pub fn jobs_waiting_for_workers(&self) -> usize {
        self.waiting.len()
    }

    /// The in-flight job memory budget.
    #[must_use]
    pub const fn budget(&self) -> &MemoryBudget {
        &self.budget
    }

    /// The process-wide lane rate book, shared by every viewer connection this coordinator serves.
    ///
    /// Sharing it means a live view's chunk sizing converges across requests and a
    /// GUI export's one-shot connections reuse calibration. Callers clone the `Arc` into
    /// their own `ViewerSession`/`Job`. Nothing here is persisted to disk.
    #[must_use]
    pub const fn rates(&self) -> &Arc<Mutex<RateBook>> {
        &self.rates
    }

    /// The process-wide load book: the whole-image pictures each machine holds.
    const fn load(&self) -> &Arc<LoadBook> {
        &self.load
    }

    /// Drops what the rate and load books keep for workers that are no longer registered:
    /// the rates of workers keyed by their per-registration id and the idle machines of
    /// joined workers. A coordinator without certificates, with workers that
    /// reconnect often, would otherwise grow both for the life of the process. Called
    /// when a job starts, so no job scans the books of a registry it did not look at.
    /// Returns how many entries went.
    pub fn forget_departed_workers(&self) -> usize {
        let Some(registry) = &self.registry else {
            return 0;
        };
        let registered: BTreeSet<LaneKey> = registry
            .workers()
            .iter()
            .map(|(info, _)| LaneKey::for_worker(info))
            .collect();
        let rates = crate::blocks::lock::lock(&self.rates).forget_departed(&registered);
        rates + self.load.forget_departed(&registered)
    }
}

/// One viewer connection's view of the coordinator.
pub struct ViewerSession {
    /// The shared coordinator.
    pub coordinator: Arc<Coordinator>,
    /// The viewer's identity for the per-viewer FIFO: its certificate fingerprint (or
    /// its address without TLS).
    pub viewer: Arc<str>,
    /// The encoding negotiated in this connection's `WELCOME`.
    pub payload_encoding: PayloadEncoding,
    /// This connection's adaptive-compression state (`None` pins every frame to
    /// [`Self::payload_encoding`]); shared by every request the viewer sends on it.
    pub link: Option<Arc<PeerLink>>,
    /// What `WELCOME.render` said (the baseline for `CapabilityChanged`).
    pub advertised: Option<RenderCapability>,
    /// The own lane's capability, if any (for re-advertising).
    pub own_capability: Option<RenderCapability>,
    /// The own lane's generation when `own_capability` was read (`None`: not known); a later
    /// generation means the lane changed and the viewer is told.
    pub own_generation: Option<u64>,
    /// The time bounds of this connection (the listener's): the streaming write bound of its
    /// renders and the standing write bound put back after a request.
    pub timeouts: crate::serve::ConnectionTimeouts,
}

/// Writes `error` as a stream `ERROR`.
fn write_error<S: Write>(stream: &mut S, error: ErrorMsg) -> Result<(), NetError> {
    tracing::info!("coordinator: refusing/failing a request: {}", error.message);
    pleochroma_net::messages::write_stream_event(stream, &StreamEvent::Error(error), None)
}

/// The `TRACE_PANIC` error of request `request_id`, stamped with it: a viewer that
/// pipelines requests tells which one it answers.
fn trace_panic(request_id: u32) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::TRACE_PANIC,
        message: "internal error while tracing this request".to_string(),
        request_id: Some(request_id),
    }
}

/// A planning `refusal` of request `request_id`, stamped with it.
fn stamped(refusal: ErrorMsg, request_id: u32) -> ErrorMsg {
    ErrorMsg {
        request_id: Some(request_id),
        ..refusal
    }
}

/// Sends whatever a stream's outcome still owes the viewer.
fn report<S: Write>(
    stream: &mut S,
    outcome: StreamOutcome,
    request_id: u32,
) -> Result<(), NetError> {
    match outcome {
        StreamOutcome::Completed => Ok(()),
        StreamOutcome::TracePanicked => write_error(stream, trace_panic(request_id)),
        StreamOutcome::Failed(error) => write_error(stream, error),
    }
}

/// Serves one viewer `RenderRequest` (see the module doc comment); returns the viewer's
/// already-pipelined next `RenderRequest`, if the emitter pulled one off the wire.
///
/// `asset` is the HDR map the request loop already holds for an HDR scene
/// (`crate::assets::ensure_held`); joined workers asking for it get it from there.
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_render<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    mut request: RenderRequest,
    session: &ViewerSession,
    asset: Option<Arc<HeldAsset>>,
) -> Result<Option<RenderRequest>, NetError> {
    if let Err(message) =
        validate::validate_request(&request.scene, request.first_sample, request.samples)
            .and_then(|()| validate::validate_stream_config(&mut request.stream, &request.scene))
    {
        write_error(
            stream,
            ErrorMsg {
                code: if request.scene.engine.is_ray() {
                    error_codes::UNSUPPORTED_REQUEST
                } else {
                    error_codes::VALIDATION_FAILED
                },
                message,
                request_id: Some(request.request_id),
            },
        )?;
        return Ok(None);
    }
    let ask = Ask {
        intent: request.intent,
        transfer_mode: request.stream.transfer_mode,
        pixels: producer::scene_pixels(&request.scene),
        samples: request.samples,
        hdr: request.scene.hdr().is_some(),
    };
    stream_request(
        stream,
        &request,
        Output::Radiance,
        ask,
        session,
        asset,
        None,
    )
}

/// The route the status shows before any lane ran: this computer when the plan includes the
/// own lane, else (a job for joined computers only) that it waits for a render computer: it
/// is not this computer's work, and no computer can be named before a lane starts. What
/// actually ran replaces it as soon as the job has lanes (see [`served::LanesRun`]).
fn planned_route(route: &Route) -> crate::control::renders::RenderRoute {
    use crate::control::renders::RenderRoute;
    match route {
        Route::Job(plan) if !plan.own => RenderRoute::waiting(),
        Route::Direct | Route::Job(_) => RenderRoute::new(true, 0),
    }
}

/// Plans and streams one validated request (direct or as a job).
///
/// `slot`, when `Some` (a `FinalImageRequest` that reserved a viewer share), always
/// forces a job route, because only a job has a `Merger` to fold the share into. It is
/// passed both to the emitter (which routes an incoming `CONTRIBUTION` into it) and to the
/// job's producer (which waits for it once its own lanes finish).
fn stream_request<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &RenderRequest,
    output: Output,
    ask: Ask,
    session: &ViewerSession,
    asset: Option<Arc<HeldAsset>>,
    slot: Option<&Arc<stream_emit::ContributionSlot>>,
) -> Result<Option<RenderRequest>, NetError> {
    let started = Instant::now();
    let coordinator = &session.coordinator;
    if ask.hdr && asset.is_none() {
        // The request loop holds every HDR scene's map before a request gets here.
        write_error(
            stream,
            ErrorMsg {
                code: error_codes::ASSET_FAILED,
                message: "internal error: the coordinator does not hold this scene's HDR map"
                    .to_string(),
                request_id: Some(request.request_id),
            },
        )?;
        return Ok(None);
    }
    let mut route = match plan::plan(coordinator, ask) {
        Ok(route) => route,
        Err(refusal) => {
            write_error(stream, stamped(refusal, request.request_id))?;
            return Ok(None);
        }
    };
    // A reserved viewer share needs a Merger to fold into, even when the own lane
    // would otherwise have served this request directly (no chunking, no pool) -- see
    // `stream_emit::ContributionSlot`'s and `coordinator::job::producer`'s doc
    // comments for how the fold happens.
    if slot.is_some() && matches!(route, Route::Direct) {
        route = Route::Job(JobPlan {
            own: true,
            workers: WorkerPick::None,
            fifo: true,
            whole_image: false,
            pool: coordinator.job_config().batch,
        });
    }
    // Who traces it, for the coordinator status's "rendering now" list.
    crate::control::renders::note_route(&planned_route(&route));
    // Only the direct route is a plain tracer whose silence means "wedged": a job
    // legitimately waits in its viewer's FIFO or for a joined worker with no sample
    // landing, and its lanes carry their own liveness deadlines.
    let direct = matches!(route, Route::Direct);
    let encoder = coordinator.final_encoder();
    let spec = StreamSpec {
        request,
        payload_encoding: session.payload_encoding,
        link: session.link.as_ref(),
        output,
        contribution: slot.map(Arc::as_ref),
        stall_timeout: direct.then_some(stream_emit::PRODUCER_STALL_TIMEOUT),
        // Every job ends with the merger's sum (`finish`); a direct request is traced locally.
        final_total_supplied: !direct,
        final_encoder: Some(&*encoder),
    };
    // The job's lanes update the render's route text as they start; this is the
    // connection thread, the one that serves the render.
    let lanes_run = Arc::new(served::LanesRun::reporting(
        crate::control::renders::route_sink(),
    ));
    let (outcome, next) = match (route, coordinator.own()) {
        (Route::Direct, Some(own)) => stream_emit::run_stream_timed(
            stream,
            &spec,
            &session.timeouts,
            stream_emit::local_tracer(request, own.threads, &own.gpu, own.compute_mode),
        )?,
        (Route::Job(plan), _) => {
            let job = (plan, asset);
            match stream_job(stream, &spec, (job, slot), (session, &lanes_run))? {
                Some(done) => done,
                None => return Ok(None),
            }
        }
        // `plan` routes Direct only with an own lane; the lane is switched off between the plan
        // and here, so the request is refused as a coordinator without a lane refuses it.
        (Route::Direct, None) => {
            write_error(
                stream,
                ErrorMsg {
                    code: error_codes::NO_RENDER_CAPACITY,
                    message: "this computer's own render lane was switched off while the request \
                              was being planned; ask again"
                        .to_string(),
                    request_id: Some(request.request_id),
                },
            )?;
            return Ok(None);
        }
    };
    let how = served::Served::new(route, &lanes_run);
    served::log(request, ask, &how, started.elapsed(), &outcome);
    report(stream, outcome, request.request_id)?;
    Ok(next)
}

/// A job's plan with its held asset, paired with the viewer's contribution slot if it has one.
type PlanAndSlot<'a> = (
    (JobPlan, Option<Arc<HeldAsset>>),
    Option<&'a Arc<stream_emit::ContributionSlot>>,
);

/// Streams the request of `spec` as a job over the lane pool. `None` when the request was
/// refused (its error is written), else how the stream ended and the viewer's pipelined next
/// request.
///
/// The memory-budget reservation itself happens inside `producer::run`, AFTER it waits its
/// turn in the viewer's FIFO (or for a whole-image slot) -- a job queued behind another one
/// of the same viewer must not hold budget while it hasn't even started.
fn stream_job<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    ((plan, asset), slot): PlanAndSlot<'_>,
    (session, lanes_run): (&ViewerSession, &Arc<served::LanesRun>),
) -> Result<Option<(StreamOutcome, Option<RenderRequest>)>, NetError> {
    let request = spec.request;
    let coordinator = &session.coordinator;
    // `range` is the SERVER's own share: `request.samples` (the whole range, used unchanged
    // as the emitter's tone-map/progress divisor) minus however many samples `slot`
    // reserved for the viewer.
    let viewer_samples = slot.map_or(0, |s| s.reserved().samples());
    let Some(range) = SampleRange::new(request.first_sample, request.samples - viewer_samples)
    else {
        // The request was validated on the way in, so this is unreachable; if it ever is
        // reached the request is refused rather than traced.
        write_error(
            stream,
            ErrorMsg {
                code: error_codes::VALIDATION_FAILED,
                message: "the sample range runs past the last sample index".to_string(),
                request_id: Some(request.request_id),
            },
        )?;
        return Ok(None);
    };
    let job = producer::Job {
        coordinator: Arc::clone(coordinator),
        viewer: Arc::clone(&session.viewer),
        // The one book planning reads too: there is no second handle.
        rates: Arc::clone(coordinator.rates()),
        scene: request.scene.clone(),
        range,
        intent: request.intent,
        plan,
        asset,
        // `spec.contribution` borrows through `slot` for the emitter's whole run; the job
        // gets its own clone of the same `Arc`.
        contribution: slot.cloned(),
        lanes_run: Arc::clone(lanes_run),
    };
    stream_emit::run_stream_timed(stream, spec, &session.timeouts, move |sink| {
        producer::run(&job, sink);
    })
    .map(Some)
}

/// The refusal past the memory budget. The protocol has no dedicated "busy" code, so
/// `CONNECTION_LIMIT_REACHED` ("this server is at capacity") is used; a viewer treats it
/// as a failed remote request and falls back to local rendering.
pub(super) fn over_budget(coordinator: &Coordinator, bytes: u64) -> ErrorMsg {
    over_budget_text(
        coordinator,
        &format!("this job needs {} MiB of in-flight buffers", mib(bytes)),
    )
}

/// [`over_budget`] for a job that already holds its base reservation and finds no room for
/// its first lane: `missing` is only that lane's frames, and the message says "more", so
/// the figures an operator sizes `--max-job-memory-mib` by do not count the job's own hold
/// twice.
pub(super) fn over_budget_for_lane(coordinator: &Coordinator, missing: u64) -> ErrorMsg {
    over_budget_text(
        coordinator,
        &format!(
            "this job needs {} MiB more of in-flight buffers",
            mib(missing)
        ),
    )
}

/// MiB, rounded up.
const fn mib(bytes: u64) -> u64 {
    bytes.div_ceil(1024 * 1024)
}

/// The refusal text around `needs`; the emitter stamps the request id on it.
fn over_budget_text(coordinator: &Coordinator, needs: &str) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::CONNECTION_LIMIT_REACHED,
        request_id: None,
        message: format!(
            "coordinator busy: {needs} but {} of {} MiB are already in use \
             (--max-job-memory-mib); try again later",
            mib(coordinator.budget.in_use()),
            coordinator.budget.cap() / (1024 * 1024)
        ),
    }
}

#[cfg(test)]
mod tests;
