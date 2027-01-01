//! The coordinator's [`WorkerLane`]s: [`JoinedWorkerLane`] over a checked-out joined
//! worker connection and [`OwnLane`] over this machine's own tracer (`serve --render`).
//!
//! # How a joined lane holds its connection
//!
//! A job checks its workers out of the [`Registry`] when it starts (and later for every
//! worker that becomes available while it runs), and each
//! [`JoinedWorkerLane`] keeps its connection across chunks while they succeed back to
//! back. Holding per job rather than re-checking out per chunk means a lane never loses
//! its worker to another job between two chunks, and a connection's stream is always
//! drained to `DONE`/`ERROR` before anything else is written to it.
//!
//! Between two chunks the connection can genuinely sit idle for a while: a lane with
//! nothing left to claim waits (`pleochroma_dispatch::pool::epoch::Epoch::claim`) while
//! another lane's straggling chunk is still in flight, and the registry's own liveness
//! `PING` only reaches CHECKED-IN (idle-in-the-registry) connections -- a checked-out one
//! is invisible to it. Left alone, that combination lets a perfectly healthy connection
//! sit past the 45 s a joined worker hangs up at (`join::session::JOIN_IDLE_TIMEOUT`)
//! with no traffic at all, and the worker drops it out from under the job. Each
//! `JoinedWorkerLane` therefore runs its own small heartbeat thread
//! ([`held_ping_loop`]) for as long as it holds a connection idle between chunks,
//! `PING`ing it well before that deadline (see `held` for the one state the lane and the
//! heartbeat share). The heartbeat only touches a connection that is between
//! chunks and holds the state lock only to lift the connection out and put it back, never
//! across the `PING`/`PONG` round trip, which has an absolute deadline. A chunk that arrives
//! while the ping is out waits for it and then runs on that same connection. The heartbeat's
//! clock is the connection's own last byte, which the registry hands over at checkout, so a connection that idled before the job took it is pinged at once.
//!
//! On any failed chunk the lane lets go before the pool's backoff pause: a broken stream
//! is [`WorkerHandle::discard`]ed (unregistered; `join` reconnects by itself), a worker
//! that merely refused the chunk is checked back in (idle, pinged again). The next chunk
//! then checks out an idle eligible connection of the SAME computer (its own id, or one with
//! its certificate label: the machine reconnected under a new id) and never another
//! computer's, so the rate and the load a job books under the lane's key are those of the
//! machine that did the work; with none to take the lane reports `lost` and the job's
//! late-lane feed gives a replacement computer a lane of its own. No idle
//! connection is ever held through a pause. When the job
//! ends the lanes are dropped and every connection still held is checked back in.
//!
//! Lanes come and go while a job runs. A worker that registers (or becomes idle) while a
//! fan-out job is running is given a lane in it within one scheduler tick: the job's
//! `late::LateLanes` feed checks the idle eligible workers out (the same [`LaneNeed`] and
//! worker-count rules as at job start, and the same memory budget per lane) and the pool
//! starts a lane for each against the shared sample cursor. A lane whose connection broke
//! (a chunk or a heartbeat found it dead, [`WorkerLane::lost`]) is removed from the pool as
//! soon as its unfinished range is back on the cursor, as long as another lane remains; a
//! worker that reconnects under a new id is simply a new worker and gets a new lane the
//! same way. The one lane left in a pool is never removed: it keeps retrying (and may pick
//! up a replacement connection, subject to the job's [`LaneNeed`]) until the pool's failure
//! schedule retires it.
//!
//! # Chunk sizing across lanes of very different speed
//!
//! Each lane's next chunk is sized tail-aware and share-aware
//! (`pleochroma_dispatch::pool::epoch::Epoch::want` ->
//! `pleochroma_dispatch::ChunkPolicy::tail_aware_samples`): the smaller of the plain
//! target-duration chunk and this lane's proportional share (by rate) of the run's
//! outstanding samples. A fast joined worker is thus never left idle in `Epoch::claim`
//! behind a much slower lane (the coordinator's own GPU, for example) that grabbed an
//! oversized last chunk. The rates that sizing and the `Interactive` worker ranking read
//! come from `super::job::Coordinator::rates`, a book shared coordinator-wide. A joined
//! worker's calibration therefore carries across a GUI export's one-shot connections and,
//! keyed by its certificate label, across its reconnects. A live-view (`Interactive`)
//! request takes every idle joined worker besides the own lane by default
//! (`serve --interactive-workers all`); `--interactive-workers 0` serves it from the own
//! lane alone and `--interactive-workers <n>` caps it at the `n` fastest.
//!
//! A joined lane reports the rate of its tracing alone: the samples between the worker's
//! first and its last `PROGRESS` that advanced the count, over the time between those
//! two reports. The `FinalOnly` `FRAME` that follows the last advance (encode, upload,
//! decode) and the `DONE` after it are not part of the span, so a worker's rate does not
//! sink with the size of the picture it uploads and the proportional share it is given
//! stays in line with what it traces. A chunk too short for two advancing reports reports
//! first-report-to-`DONE` instead (see `chunk::rate_from_progress`).
//!
//! # HDR jobs
//!
//! Every lane of a job shares one [`JobLanes`]: what a replacement connection must
//! accept ([`LaneNeed`] -- the pixel count and, for an HDR scene, `hdr`), the map the
//! coordinator holds for the job, and the workers that refused that map. A joined
//! worker lacking the map answers the chunk's `RENDER_REQUEST` with `NEED_ASSET`; the
//! lane answers with `ASSET` from the held copy (see `chunk`). A worker that refuses the
//! map anyway (`ASSET_FAILED`, or `UNSUPPORTED_REQUEST`) costs the lane that one chunk:
//! the chunk returns to the pool and the worker is excluded from the rest of the job,
//! so it never counts toward retiring a lane more than once.

mod chunk;
mod fault;
#[cfg(test)]
pub(in crate::coordinator) mod fixtures;
mod held;
mod reader;
#[cfg(test)]
mod release_tests;
mod stall;

pub use reader::LaneTimeouts;
pub(in crate::coordinator) use reader::{POLL, PROGRESS_STALL, PatientReader, WRITE_TIMEOUT};
pub(in crate::coordinator) use stall::StallClock;

use super::registry::{Registry, WorkerHandle, WorkerInfo};
use crate::{
    assets::{HeldAsset, TrayPin},
    blocks::thread_start::spawn_named,
    cli::ComputeMode,
    validate::MAX_SAMPLES_PER_REQUEST,
};
use held::{ChunkEnd, Held, held_ping_loop};
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_dispatch::{CancelToken, ChunkResult, SampleRange, WorkerLane};
use pleochroma_net::{
    SceneState,
    messages::{LostLight, RequestIntent, error_codes},
    radiance::PayloadDecoder,
    tls::Fingerprint,
};
use std::{
    sync::{
        Arc, Mutex, TryLockError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread,
};

/// What a joined worker must accept to take part in a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaneNeed {
    /// The job's `width * height`: the worker's `max_pixels` must cover it.
    pub pixels: u32,
    /// The scene is lit by an HDR map: the worker must advertise `hdr`.
    pub hdr: bool,
}

impl LaneNeed {
    /// A studio-lit job of `pixels` pixels.
    #[must_use]
    pub const fn pixels(pixels: u32) -> Self {
        Self { pixels, hdr: false }
    }

    /// Whether the worker `info` describes can take the job.
    #[must_use]
    pub const fn accepts(self, info: &WorkerInfo) -> bool {
        info.capability.max_pixels >= self.pixels && (!self.hdr || info.capability.hdr)
    }
}

/// One job's state shared by all its joined lanes (see the module doc comment).
pub struct JobLanes {
    need: LaneNeed,
    asset: Option<Arc<HeldAsset>>,
    timeouts: LaneTimeouts,
    /// Workers that refused this job's HDR map: never checked out again for it.
    excluded: Mutex<Vec<u32>>,
    /// The intent every chunk request to a joined worker carries. It picks the worker's
    /// Stone Shadow quality, which must match the coordinator's own lane and the viewer's
    /// local half, whose samples are summed with these.
    intent: RequestIntent,
}

impl JobLanes {
    /// The shared state of a job needing `need`, holding `asset` (an HDR scene's map). Chunks
    /// go out with the `Batch` intent until [`Self::with_intent`] says otherwise.
    #[must_use]
    pub const fn new(
        need: LaneNeed,
        asset: Option<Arc<HeldAsset>>,
        timeouts: LaneTimeouts,
    ) -> Self {
        Self {
            need,
            asset,
            timeouts,
            excluded: Mutex::new(Vec::new()),
            intent: RequestIntent::Batch,
        }
    }

    /// This job's chunk requests carry `intent` (the viewer request's own).
    #[must_use]
    pub const fn with_intent(mut self, intent: RequestIntent) -> Self {
        self.intent = intent;
        self
    }

    /// What a worker must accept to take part in this job.
    #[must_use]
    pub(in crate::coordinator) const fn need(&self) -> LaneNeed {
        self.need
    }

    /// The intent of the viewer request this job serves (see [`Self::with_intent`]).
    #[must_use]
    pub(in crate::coordinator) const fn intent(&self) -> RequestIntent {
        self.intent
    }

    /// Whether `info`'s worker can take a chunk of this job now.
    pub(in crate::coordinator) fn accepts(&self, info: &WorkerInfo) -> bool {
        self.need.accepts(info) && !self.lock_excluded().contains(&info.worker_id)
    }

    /// Keeps `worker_id` out of the rest of this job.
    pub(in crate::coordinator) fn exclude(&self, worker_id: u32) {
        let mut excluded = self.lock_excluded();
        if !excluded.contains(&worker_id) {
            excluded.push(worker_id);
        }
    }

    fn lock_excluded(&self) -> std::sync::MutexGuard<'_, Vec<u32>> {
        crate::blocks::lock::lock(&self.excluded)
    }
}

/// Coordinator-local `request_id`s for requests sent to joined workers -- unique per
/// process, so a late event of an earlier chunk can never be mistaken for the current
/// chunk's.
static NEXT_WORKER_REQUEST_ID: AtomicU32 = AtomicU32::new(1);

/// A fresh coordinator-local request id.
pub(in crate::coordinator) fn next_worker_request_id() -> u32 {
    NEXT_WORKER_REQUEST_ID.fetch_add(1, Ordering::Relaxed)
}

/// The one computer a [`JoinedWorkerLane`] works on: the id of the connection it started with
/// and the certificate fingerprint shared by every connection of that computer, across
/// reconnects (the label is a name two computers can share).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Computer {
    worker_id: u32,
    fingerprint: Option<Fingerprint>,
}

impl Computer {
    const fn of(info: &WorkerInfo) -> Self {
        Self {
            worker_id: info.worker_id,
            fingerprint: info.fingerprint,
        }
    }

    /// Whether `info`'s connection belongs to this computer: the connection the lane started
    /// with (given back after a refused chunk), or another that carries the same certificate.
    /// A connection without one is told apart by its id alone.
    fn owns(&self, info: &WorkerInfo) -> bool {
        info.worker_id == self.worker_id
            || (self.fingerprint.is_some() && info.fingerprint == self.fingerprint)
    }
}

/// A lane over one joined worker connection (see the module doc comment for how it
/// holds and replaces its connection).
pub struct JoinedWorkerLane {
    name: String,
    registry: Arc<Registry>,
    /// The job's shared lane state: what a replacement connection must accept, the
    /// held HDR map, the excluded workers.
    job: Arc<JobLanes>,
    held: Arc<Held>,
    /// The computer this lane was made for: its first connection's id and certificate
    /// label. A lane only ever takes connections of this computer, so the rate and the load the
    /// job books under the lane's key are always those of the machine that did the work.
    computer: Computer,
    /// The payload decoder every chunk of this lane reuses, so its plane buffer (one
    /// frame, ~25 MB at 1080p) and zstd context are allocated once, not per request.
    /// Only locked inside `run_on`, which only one chunk at a time reaches.
    decoder: Mutex<PayloadDecoder>,
    /// Why the worker's own answer ended the job, until [`WorkerLane::fatal`]
    /// hands it over once.
    fatal: Mutex<Option<String>>,
    heartbeat_stop: Arc<AtomicBool>,
    heartbeat: Option<thread::JoinHandle<()>>,
    /// The connection the lane started with, for [`Self::yield_check`].
    started_with: WorkerInfo,
    /// Asked between chunks with [`Self::started_with`]: `true` when a request that waits for a
    /// worker could use this one, and the lane then gives its connection up if the
    /// job keeps another lane ([`WorkerLane::should_yield`]).
    yield_check: Option<YieldCheck>,
}

/// What a lane asks about its worker between two chunks, see [`JoinedWorkerLane::with_yield_check`].
pub type YieldCheck = Arc<dyn Fn(&WorkerInfo) -> bool + Send + Sync>;

impl JoinedWorkerLane {
    /// The lane gives its connection up between chunks whenever `check` says a waiting request
    /// could use the worker (and the pool still has another lane for the job).
    #[must_use]
    pub fn with_yield_check(mut self, check: YieldCheck) -> Self {
        self.yield_check = Some(check);
        self
    }

    /// A lane starting on the checked-out `handle`, for the job `job` describes.
    ///
    /// Spawns this lane's own heartbeat thread (see the module doc comment); a spawn failure
    /// (vanishingly unlikely) just means no heartbeat, not a construction failure -- the ordinary
    /// liveness deadlines still apply, just without the extra margin.
    #[must_use]
    pub fn new(mut handle: WorkerHandle, registry: Arc<Registry>, job: Arc<JobLanes>) -> Self {
        let name = format!("joined worker #{}", handle.info().worker_id);
        let computer = Computer::of(handle.info());
        let started_with = handle.info().clone();
        // The connection's own last byte, not the moment the lane got it.
        handle.track_traffic();
        let held = Arc::new(Held::new(handle));
        let heartbeat_stop = Arc::new(AtomicBool::new(false));
        let heartbeat = {
            let held = Arc::clone(&held);
            let stop = Arc::clone(&heartbeat_stop);
            spawn_named(&format!("{name}-heartbeat"), move || {
                held_ping_loop(&held, &stop);
            })
            .ok()
        };
        Self {
            name,
            registry,
            job,
            held,
            computer,
            decoder: Mutex::new(PayloadDecoder::new()),
            fatal: Mutex::new(None),
            heartbeat_stop,
            heartbeat,
            started_with,
            yield_check: None,
        }
    }

    fn set_fatal(&self, reason: String) {
        crate::blocks::lock::lock(&self.fatal).get_or_insert(reason);
    }

    /// Gives the connection this lane holds back to the registry (idle again, so another
    /// job or request can take it) and returns whether it held one.
    ///
    /// For a lane the pool has ended (retired, removed or finished): the pool keeps the lane
    /// object until the run returns, and without this its worker would stay checked out and
    /// idle for the rest of the run. A lane that is inside a chunk right now keeps
    /// its connection (the chunk's own end decides); so does a lane that later renders again,
    /// which checks out a worker like any lane that lost its connection.
    pub fn release(&self) -> bool {
        self.held.release()
    }

    /// Frees the decoder's plane buffer, one frame of this lane's memory charge: an ended
    /// lane's object stays in the pool until the run returns, its reservation does not. A
    /// decoder in use belongs to a running chunk and is left alone.
    pub fn free_buffers(&self) {
        match self.decoder.try_lock() {
            Ok(mut decoder) => *decoder = PayloadDecoder::new(),
            Err(TryLockError::Poisoned(poisoned)) => {
                *poisoned.into_inner() = PayloadDecoder::new();
            }
            Err(TryLockError::WouldBlock) => {}
        }
    }

    /// Runs `range` on `handle`, split into requests of at most
    /// [`MAX_SAMPLES_PER_REQUEST`] samples, summing their radiance; stops at the first
    /// short one. Also returns why the connection broke, if it did.
    fn run_on(
        &self,
        handle: &mut WorkerHandle,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> (ChunkResult, Option<String>) {
        let worker_id = handle.info().worker_id;
        // No frame is allocated up front: the first part's sum is moved in, and only a second
        // part of a split range adds to it.
        let mut total = ChunkResult::complete(Vec::new(), 0, None);
        let mut rest = range;
        let mut parts = 0;
        let pixels = u64::from(scene.width) * u64::from(scene.height);
        while !rest.is_empty() {
            let take = rest.samples().min(MAX_SAMPLES_PER_REQUEST);
            let request = chunk::worker_request(
                next_worker_request_id(),
                scene,
                (rest.first_sample(), take),
                self.job.intent,
            );
            let exchange = chunk::Exchange {
                worker_id,
                cancel,
                timeouts: self.job.timeouts,
                asset: self.job.asset.as_deref(),
                preparing: self.registry.preparing_counts(),
            };
            let mut reply = {
                let mut decoder = crate::blocks::lock::lock(&self.decoder);
                chunk::run_request(handle.stream(), request, &mut decoder, exchange)
            };
            parts += 1;
            if reply.assets_sent > 0 {
                self.registry.note_assets_forwarded(reply.assets_sent);
            }
            if self.job.need.hdr
                && matches!(
                    reply.worker_code,
                    Some(error_codes::ASSET_FAILED | error_codes::UNSUPPORTED_REQUEST)
                )
            {
                tracing::info!(
                    "coordinator job: worker #{worker_id} refused the job's HDR map; it takes no further \
                     chunk of this job"
                );
                self.job.exclude(worker_id);
            }
            if let Some(reason) = reply.fatal.take() {
                self.set_fatal(reason);
            }
            // `settle` already dropped what is not a prefix of the chunk.
            let usable = reply.done;
            if usable > 0 {
                if parts == 1 {
                    // `total.sum` is still all +0.0 here, and `reply.sum` also started at
                    // +0.0 and only ever received `+=` of validated non-negative finite
                    // samples (`PayloadDecoder::decode_and_add`, `is_valid_sample`), so it
                    // never holds -0.0 and `0.0 + x == x` bit for bit: moving it is
                    // identical to the zero-fill-and-add, minus a full-frame pass.
                    total.sum = std::mem::take(&mut reply.sum);
                } else {
                    for (acc, v) in total.sum.iter_mut().zip(&reply.sum) {
                        *acc += *v;
                    }
                }
                total.done += usable;
                total.lost = total.lost.add(reply.lost, pixels);
            }
            total.rate = if parts == 1 { reply.rate } else { None };
            if usable < take || reply.broken.is_some() {
                total.rate = None;
                total.error = reply
                    .error
                    .or_else(|| cancel.is_cancelled().then(|| "cancelled".to_string()))
                    .or_else(|| Some(format!("worker #{worker_id} ended the chunk early")));
                return (total, reply.broken);
            }
            rest = rest.after_prefix(take);
        }
        (total, None)
    }
}

impl WorkerLane for JoinedWorkerLane {
    fn name(&self) -> &str {
        &self.name
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        let handle = self.held.begin_chunk().or_else(|| {
            Registry::checkout(&self.registry, |w| {
                self.computer.owns(w) && self.job.accepts(w)
            })
        });
        let Some(mut handle) = handle else {
            self.held.end_chunk(ChunkEnd::Lost);
            return ChunkResult::failed("no idle joined worker to take the chunk".to_string());
        };
        // The lane reads the connection's bytes, so its own record of the last one is ours.
        handle.track_traffic();
        let (result, broken) = self.run_on(&mut handle, scene, range, cancel);
        handle.note_traffic();
        match broken {
            Some(why) => {
                self.held.end_chunk(ChunkEnd::Lost);
                handle.discard(&why);
            }
            // A clean chunk keeps the connection for the next one; a refused one goes
            // back to the registry before the pool's backoff pause.
            None if result.error.is_none() => self.held.end_chunk(ChunkEnd::Keep(handle)),
            None => {
                self.held.end_chunk(ChunkEnd::Released);
                drop(handle);
            }
        }
        result
    }

    /// The connection broke, or no worker was left to carry on with: the pool removes
    /// the lane while others remain, and a worker that registers again (under a new id)
    /// is then given a lane of its own.
    fn lost(&self) -> bool {
        self.held.lost()
    }

    /// The worker's own answer says no other worker can do better with this job:
    /// the pool ends the run with this reason instead of retrying. Reported once.
    fn fatal(&self) -> Option<String> {
        crate::blocks::lock::lock(&self.fatal).take()
    }

    /// A request is waiting for a worker like this one: the pool ends this lane
    /// between chunks, when the job has another lane, and the connection goes back (see
    /// [`Self::release`]).
    fn should_yield(&self) -> bool {
        self.yield_check
            .as_ref()
            .is_some_and(|check| check(&self.started_with))
    }
}

impl Drop for JoinedWorkerLane {
    /// Stops this lane's heartbeat thread and joins it. The thread is woken at once
    /// (`unpark`), so ending a job -- which checks the connection in and hands the viewer
    /// its result only after its lanes are dropped -- waits for nothing but a heartbeat
    /// `PING` already in flight (bounded by its absolute deadline, and only after a long
    /// silence), not for the thread's next poll.
    fn drop(&mut self) {
        self.heartbeat_stop.store(true, Ordering::Release);
        if let Some(thread) = self.heartbeat.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// The coordinator's own CPU/GPU lane (`serve --render`).
///
/// Each chunk runs the same tracer a streamed request uses
/// ([`crate::stream_emit::trace_range`]), the shared [`GpuBackend`] taking its FIFO turn
/// with every other request on this machine.
pub struct OwnLane {
    gpu: Arc<GpuBackend>,
    threads: usize,
    compute_mode: ComputeMode,
    /// The job's Stone Shadow and Tray Reflection, resolved by the first chunk and read by
    /// every later one, so both are built once per job (a lane lives for one job).
    pin: Arc<TrayPin>,
}

impl OwnLane {
    /// The own lane over `gpu` (disabled for `--only-cpu`) and `threads` CPU threads. Its chunks
    /// take the Final Stone Shadow map until [`Self::with_intent`] says otherwise.
    #[must_use]
    pub fn new(gpu: Arc<GpuBackend>, threads: usize, compute_mode: ComputeMode) -> Self {
        Self {
            gpu,
            threads,
            compute_mode,
            pin: Arc::new(TrayPin::new(None)),
        }
    }

    /// This lane traces the chunks of a job whose viewer request carries `intent`.
    ///
    /// Its Stone Shadow has the quality that intent picks (the same as the job's joined workers
    /// and the viewer's local half).
    #[must_use]
    pub fn with_intent(mut self, intent: RequestIntent) -> Self {
        self.pin = Arc::new(TrayPin::new(Some(intent)));
        self
    }

    /// The CPU tracer threads this lane's chunks use (`0`: all cores).
    #[must_use]
    pub const fn threads(&self) -> usize {
        self.threads
    }
}

/// Runs `run` with the plain flag of a [`CancelToken::mirror`], which the tracer takes:
/// `cancel()` raises it at once, with no thread and no delay, and the link ends when `run`
/// returns.
fn with_mirror_flag<R>(cancel: &CancelToken, run: impl FnOnce(&AtomicBool) -> R) -> R {
    let mirror = cancel.mirror();
    run(mirror.flag())
}

impl WorkerLane for OwnLane {
    fn name(&self) -> &'static str {
        "coordinator's own lane"
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        let traced = with_mirror_flag(cancel, |flag| {
            crate::stream_emit::trace_range(
                scene,
                (range.first_sample(), range.samples()),
                self.threads,
                self.compute_mode,
                &self.gpu,
                flag,
                &self.pin,
            )
        });
        let lost = LostLight::of_report(
            &traced.lost,
            u64::from(scene.width) * u64::from(scene.height),
        );
        let result = if traced.panicked {
            ChunkResult::partial(
                traced.sum,
                traced.done,
                "the own lane's tracer panicked on this scene".to_string(),
            )
        } else if let Some(error) = traced.failed {
            ChunkResult::partial(traced.sum, traced.done, error.message)
        } else if traced.done < range.samples() {
            ChunkResult::partial(traced.sum, traced.done, "cancelled".to_string())
        } else {
            ChunkResult::complete(traced.sum, traced.done, None)
        };
        result.with_lost(lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The flag handed to the tracer is raised by `cancel()` itself: it is read right
    /// after, with no wait (a polling watcher needed up to 5 ms and could fail this), and it
    /// starts up when the token was cancelled before the call.
    #[test]
    fn the_tracers_flag_is_raised_by_cancel_without_a_wait() {
        let token = CancelToken::new();
        let seen = with_mirror_flag(&token, |flag| {
            assert!(!flag.load(Ordering::Acquire), "an uncancelled token");
            token.cancel();
            flag.load(Ordering::Acquire)
        });
        assert!(seen, "the flag was up right after cancel()");
        assert!(with_mirror_flag(&token, |flag| flag.load(Ordering::Acquire)));
    }

    /// A lane over a worker that answers its first chunk with `ERROR` of `code`.
    fn refused_with(code: u32) -> (JoinedWorkerLane, ChunkResult) {
        let (handle, far, registry) = fixtures::checked_out_handle();
        fixtures::refuse_one_request(far, code);
        let job = Arc::new(JobLanes::new(
            LaneNeed::pixels(1),
            None,
            LaneTimeouts::default(),
        ));
        let lane = JoinedWorkerLane::new(handle, registry, job);
        let range = SampleRange::new(0, 1).expect("one sample is a range");
        let result = lane.render_chunk(
            &crate::test_support::tiny_scene(),
            range,
            &CancelToken::new(),
        );
        assert!(result.error.is_some(), "a refused chunk reports its error");
        (lane, result)
    }

    fn info(worker_id: u32, label: Option<&str>) -> WorkerInfo {
        WorkerInfo {
            worker_id,
            capability: pleochroma_net::messages::RenderCapability {
                backend: pleochroma_net::messages::Backend::Cpu { threads: 1 },
                max_pixels: 1_000,
                min_cadence_ms: 100,
                hdr: false,
            },
            peer: None,
            label: label.map(str::to_owned),
            fingerprint: label.map(crate::coordinator::test_fingerprint),
            payload_encoding: pleochroma_net::messages::PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        }
    }

    /// Two computers that carry the same label are two computers: a lane made for one
    /// never takes a connection of the other.
    #[test]
    fn a_lane_tells_two_computers_with_one_label_apart() {
        let mut other = info(8, Some("studio"));
        other.fingerprint = Some([0xEE; 32]);
        let first = Computer::of(&info(3, Some("studio")));
        assert!(!first.owns(&other), "same label, another certificate");
        assert!(
            first.owns(&info(9, Some("studio"))),
            "the same certificate again"
        );
    }

    /// A lane takes back its own connection or one of its computer's certificate (a
    /// reconnect), and never another computer's, so rates and load are booked under the key of
    /// the machine that did the work.
    #[test]
    fn a_lane_never_changes_computer() {
        let labelled = Computer::of(&info(3, Some("studio")));
        assert!(
            labelled.owns(&info(3, Some("studio"))),
            "its own connection"
        );
        assert!(
            labelled.owns(&info(7, Some("studio"))),
            "the same computer, reconnected"
        );
        assert!(!labelled.owns(&info(8, Some("laptop"))), "another computer");
        assert!(
            !labelled.owns(&info(9, None)),
            "an unlabelled connection is another computer"
        );

        let bare = Computer::of(&info(4, None));
        assert!(bare.owns(&info(4, None)), "its own connection");
        assert!(
            !bare.owns(&info(5, None)),
            "without a label only the id tells computers apart"
        );
        assert!(!bare.owns(&info(6, Some("studio"))));
    }

    /// A lane whose computer left reports itself lost instead of taking another worker.
    #[test]
    fn a_lane_whose_computer_is_gone_reports_lost_not_another_worker() {
        let (handle, far, registry) = fixtures::checked_out_handle();
        let job = Arc::new(JobLanes::new(
            LaneNeed::pixels(1),
            None,
            LaneTimeouts::default(),
        ));
        let lane = JoinedWorkerLane::new(handle, Arc::clone(&registry), job);
        // The lane's computer disconnects while another computer stands idle.
        drop(far);
        let (_other, _other_far) = fixtures::insert_worker(&registry, Some("laptop"));
        assert!(lane.release(), "the lane gives its idle connection back");
        let own_id = lane.computer.worker_id;
        registry.remove(own_id, "test: the computer left");
        let range = SampleRange::new(0, 1).expect("one sample is a range");
        let result = lane.render_chunk(
            &crate::test_support::tiny_scene(),
            range,
            &CancelToken::new(),
        );
        assert!(
            result.error.is_some(),
            "no connection of its own computer to carry the chunk"
        );
        assert!(
            lane.lost(),
            "the lane is lost, for the job's late-lane feed to replace"
        );
        assert_eq!(
            result.error.as_deref(),
            Some("no idle joined worker to take the chunk")
        );
        assert!(
            Registry::checkout(&registry, |_| true).is_some(),
            "the other computer was never taken"
        );
    }

    /// A final refusal ends the job once. The viewer gets the coordinator's own wording
    /// and the trusted code name, without the worker's message.
    #[test]
    fn a_worker_refusing_the_job_makes_the_lane_report_it_once() {
        let (lane, result) = refused_with(error_codes::VALIDATION_FAILED);
        // A failed chunk carries no full-frame zero buffer to the pool.
        assert!(
            result.sum.is_empty(),
            "no frame is allocated for a failed chunk"
        );
        let reason = lane.fatal().expect("the job is refused for good");
        assert_eq!(
            reason,
            format!(
                "joined worker #{} refused the job (VALIDATION_FAILED)",
                lane.computer.worker_id
            )
        );
        assert!(!reason.contains("the worker says no"), "{reason}");
        assert!(lane.fatal().is_none(), "reported once");
    }

    /// A worker that is merely busy costs the chunk a retry, not the job.
    #[test]
    fn a_busy_worker_leaves_the_job_to_the_pools_retries() {
        let (lane, _) = refused_with(error_codes::REQUEST_IN_FLIGHT);
        assert!(lane.fatal().is_none());
        assert!(!lane.lost(), "a refusal does not break the connection");
    }
}
