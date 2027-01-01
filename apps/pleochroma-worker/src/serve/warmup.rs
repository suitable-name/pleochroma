//! The GPU shader warm-up of a render computer (`serve --render` and `join`), built in the
//! background as soon as the computer starts.
//!
//! The first Ray-Traced and Path-Traced picture of a process waits for its kernels to compile:
//! one Ray-Traced kernel, and a set of Path-Traced kernels per material type. This job compiles
//! them up front, like Pleochroma Cut's shader cache job: Ray-Traced first, because its one
//! kernel is quick, then every material type of the catalogue (`warm_plan::catalogue_steps`)
//! plain and on the tray. The Path-Traced steps run through `warm_plan::warm_in_parallel` on
//! the computer's own [`GpuBackend`] (the one its requests render on) and, when it keeps a disk
//! cache, on helper devices that compile shares of the steps in parallel into that cache. The
//! lane takes one FIFO turn per step, so a real request waits for at most one step.
//!
//! # Reading the state
//!
//! [`Tracker::state`] and [`Tracker::preparing`] never wait for a render: the state is a small
//! value behind a mutex that is only held for a copy, never across GPU work. The coordinator
//! window and the remote administration read it through `CoordinatorStatus::shader_cache`; the
//! stream emitter reads [`Tracker::preparing`] (through the render book its thread is bound to,
//! see `control::renders`) to send `PREPARING` instead of `PROGRESS` while a request has traced
//! nothing yet. The tracker is an instance: `serve` owns one (in `LiveRender`), `join` makes its
//! own, so nothing here is process-wide.
//!
//! # Joined computers
//!
//! A joined computer that warms up sends `PREPARING` to the coordinator like any viewer's
//! server would. The coordinator notes it per computer in a [`RemotePreparing`] (shared by its
//! worker registry and its tracker) and [`Tracker::preparing`] adds those to its own progress,
//! so a viewer behind the coordinator hears one combined `PREPARING` and never a `PROGRESS`
//! with no samples in between.

use pleochroma::renderer::gpu_backend::{
    GpuBackend, GpuWarmFamilies, GpuWarmUp,
    warm_plan::{StepDone, catalogue_steps, compile_threads, warm_in_parallel},
};
use pleochroma_net::admin::status::{ShaderCacheState, ShaderCacheStatus};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Instant,
};

/// A running job's cancel flag with a waker: [`Self::raise`] sets the flag and wakes everything
/// that blocks on it, so a thread that waits for the cancel never polls.
#[derive(Debug, Default)]
pub(super) struct Cancel {
    flag: AtomicBool,
    gate: Mutex<()>,
    raised: Condvar,
}

impl Cancel {
    /// Sets the flag and wakes the waiters. The gate is taken first, so a waiter that has seen
    /// the flag clear is already waiting (or not yet past its check) when the wake comes.
    fn raise(&self) {
        self.flag.store(true, Ordering::Release);
        drop(crate::blocks::lock::lock(&self.gate));
        self.raised.notify_all();
    }

    fn is_set(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }

    /// Blocks until [`Self::raise`] has been called (the hold of a test; the only such test
    /// needs a GPU, so only `gpu` test builds have the hold).
    #[cfg(all(test, feature = "gpu"))]
    pub(super) fn wait_raised(&self) {
        let gate = crate::blocks::lock::lock(&self.gate);
        drop(crate::blocks::lock::wait_while(&self.raised, gate, |()| {
            !self.is_set()
        }));
    }
}

/// A test's step, run once at the start of the next warm-up thread of one tracker with that
/// run's cancel: it holds the run "in progress" until the cancel comes.
#[cfg(all(test, feature = "gpu"))]
type Hold = Box<dyn FnOnce(&Cancel) + Send>;

/// Every kernel family this build has: the production kernels, the path cache's and, with
/// adaptive sampling built in, the live ones.
const ALL_FAMILIES: GpuWarmFamilies = GpuWarmFamilies {
    live: cfg!(feature = "adaptive-sampling"),
    path_cache: true,
};

/// What one step of the job did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// Built, or nothing to build on this device (a tray it cannot bind): the step is done.
    Built,
    /// The device could not build the step; the run goes on.
    Failed,
    /// A cancel arrived: the step is unbuilt.
    Cancelled,
    /// The device was lost: nothing more can be built.
    Lost,
}

/// One step's report to [`Progress`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct StepReport {
    outcome: Outcome,
    /// The step compiled a kernel from source instead of loading it from the disk cache.
    fresh: bool,
}

/// How a run of steps ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    Ready,
    Stopped,
    Unavailable,
    /// Every step ran, but a step failed to build, or the lane declined to load some a helper
    /// device built: the lane, the device that renders, does not hold them, so the warm-up is
    /// not ready for it. It shows as [`ShaderCacheState::Stopped`] with those steps not
    /// counted done (the wire has no state of its own for it).
    Incomplete,
}

/// What the lane showed after the parallel warm-up's load phase ([`Progress::conclude`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct LoadPhase {
    /// Steps a helper built that the lane declined to load.
    declined: usize,
    /// The lane's device was lost by the end of the load phase.
    lane_lost: bool,
}

/// What the tracker keeps behind its lock.
struct Slot {
    /// The state the readers see: the newest job's.
    status: ShaderCacheStatus,
    /// The generation of the newest job (0 before the first). Every job carries its own, and
    /// only the newest one may change [`Self::status`]: an older job that is still ending (its
    /// compile in the driver has not returned) can no longer flip the state of the job that
    /// replaced it.
    generation: u64,
    /// The newest job was told to stop, so a new start may replace it.
    cancelled: bool,
    /// The generations whose thread has not ended yet. A job waits for every older one to
    /// leave this set before it builds anything.
    alive: BTreeSet<u64>,
}

/// The warm-up state of one render computer. `LiveRender` owns the instance of its `serve`,
/// `join` makes its own, and a test builds its own: nothing is process-wide, so two coordinators
/// (or two tests) in one process never see each other's jobs, holds or counts.
pub struct Tracker {
    slot: Mutex<Slot>,
    /// The joined computers' `PREPARING` counts, added to this computer's own in
    /// [`Self::preparing`].
    remote: Arc<RemotePreparing>,
    /// Notified whenever a job ends.
    ended: Condvar,
    /// The step the next job's thread runs first (`gpu` tests only).
    #[cfg(all(test, feature = "gpu"))]
    hold: Mutex<Option<Hold>>,
}

impl fmt::Debug for Tracker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tracker").finish_non_exhaustive()
    }
}

impl Tracker {
    /// A tracker with no job and no joined computers.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Self::with_remote(Arc::default())
    }

    /// A tracker that adds the counts in `remote` (shared with the coordinator's worker
    /// registry) to its own warm-up.
    #[must_use]
    pub fn with_remote(remote: Arc<RemotePreparing>) -> Arc<Self> {
        Arc::new(Self {
            remote,
            slot: Mutex::new(Slot {
                status: ShaderCacheStatus {
                    state: ShaderCacheState::Idle,
                    done: 0,
                    total: 0,
                    fresh: false,
                },
                generation: 0,
                cancelled: false,
                alive: BTreeSet::new(),
            }),
            ended: Condvar::new(),
            #[cfg(all(test, feature = "gpu"))]
            hold: Mutex::new(None),
        })
    }

    /// The next job of this tracker starts by running `hold` with its cancel.
    #[cfg(all(test, feature = "gpu"))]
    pub(super) fn set_hold(&self, hold: impl FnOnce(&Cancel) + Send + 'static) {
        *crate::blocks::lock::lock(&self.hold) = Some(Box::new(hold));
    }

    fn lock(&self) -> MutexGuard<'_, Slot> {
        crate::blocks::lock::lock(&self.slot)
    }

    fn get(&self) -> ShaderCacheStatus {
        self.lock().status
    }

    /// Takes the job: `Running` with no count yet, under a new generation. `None` while a job
    /// that was not told to stop still runs; one that was told to stop (a restart in the same
    /// process) is replaced, and the new job waits for it to end ([`Job::wait_turn`]).
    fn claim(self: &Arc<Self>) -> Option<Job> {
        let mut slot = self.lock();
        if slot.status.state == ShaderCacheState::Running && !slot.cancelled {
            return None;
        }
        slot.generation += 1;
        slot.cancelled = false;
        slot.status = ShaderCacheStatus {
            state: ShaderCacheState::Running,
            done: 0,
            total: 0,
            fresh: false,
        };
        let generation = slot.generation;
        slot.alive.insert(generation);
        drop(slot);
        Some(Job {
            tracker: Arc::clone(self),
            generation,
        })
    }

    /// Marks job `generation` as told to stop, when it is still the newest.
    fn cancel_generation(&self, generation: u64) {
        let mut slot = self.lock();
        if slot.generation == generation {
            slot.cancelled = true;
        }
    }

    /// Back to `Idle` after the thread of job `generation` could not start.
    fn reset_idle(&self, generation: u64) {
        let mut slot = self.lock();
        if slot.generation == generation {
            slot.status.state = ShaderCacheState::Idle;
        }
    }

    /// Waits until the thread of job `generation` has ended, or `end` has passed. `true` when
    /// it ended.
    fn wait_ended(&self, generation: u64, end: Instant) -> bool {
        let mut slot = self.lock();
        while slot.alive.contains(&generation) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            slot = crate::blocks::lock::wait_timeout(&self.ended, slot, left).0;
        }
        drop(slot);
        true
    }
}

/// One warm-up job's claim on the tracker. Dropping it ends the job: if the job is still the
/// newest and still `Running` (it unwound), its state becomes `Stopped`, so the state never
/// stays `Running`; an older job's end changes nothing the readers see.
struct Job {
    tracker: Arc<Tracker>,
    generation: u64,
}

impl Job {
    /// Changes the state, unless a newer job has replaced this one.
    fn update(&self, change: impl FnOnce(&mut ShaderCacheStatus)) {
        let mut slot = self.tracker.lock();
        if slot.generation == self.generation {
            change(&mut slot.status);
        }
    }

    /// This job's state; empty once a newer job has replaced it.
    fn get(&self) -> ShaderCacheStatus {
        let slot = self.tracker.lock();
        if slot.generation == self.generation {
            slot.status
        } else {
            ShaderCacheStatus::default()
        }
    }

    /// Blocks until every older job's thread has ended, so two jobs never build at once.
    fn wait_turn(&self) {
        let mut slot = self.tracker.lock();
        while slot.alive.range(..self.generation).next().is_some() {
            slot = crate::blocks::lock::wait(&self.tracker.ended, slot);
        }
        drop(slot);
    }

    /// The step count is known; `fresh` is set at once for a device that keeps no cache.
    fn begin(&self, total: u32, fresh: bool) {
        self.update(|status| {
            status.total = total;
            status.fresh |= fresh;
        });
    }

    /// One more step is done. Steps finish on several threads and in any order, so the count
    /// is raised under the lock instead of being set.
    fn bump(&self) {
        self.update(|status| status.done = status.done.saturating_add(1));
    }

    fn mark_fresh(&self) {
        self.update(|status| status.fresh = true);
    }

    fn finish(&self, ending: Ending) {
        self.update(|status| {
            status.state = match ending {
                Ending::Ready => ShaderCacheState::Ready,
                Ending::Stopped | Ending::Incomplete => ShaderCacheState::Stopped,
                Ending::Unavailable => ShaderCacheState::Unavailable,
            };
            if ending == Ending::Ready {
                status.done = status.total;
            }
        });
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        let mut slot = self.tracker.lock();
        if slot.generation == self.generation && slot.status.state == ShaderCacheState::Running {
            slot.status.state = ShaderCacheState::Stopped;
        }
        slot.alive.remove(&self.generation);
        drop(slot);
        self.tracker.ended.notify_all();
    }
}

/// The joined computers' `PREPARING` counts (`done`, `total`) by registry id, while they have
/// traced nothing. One per coordinator: its worker registry notes them and its [`Tracker`]
/// adds them to its own warm-up, so two coordinators in one process never see each other's.
#[derive(Debug, Default)]
pub struct RemotePreparing {
    counts: Mutex<BTreeMap<u32, (u32, u32)>>,
}

impl RemotePreparing {
    /// Records that joined computer `worker_id` reported `PREPARING` for its chunk.
    pub fn note(&self, worker_id: u32, done: u32, total: u32) {
        crate::blocks::lock::lock(&self.counts).insert(worker_id, (done, total));
    }

    /// Forgets joined computer `worker_id`'s `PREPARING` (its samples arrived, or its chunk
    /// ended).
    pub fn clear(&self, worker_id: u32) {
        crate::blocks::lock::lock(&self.counts).remove(&worker_id);
    }

    fn values(&self) -> Vec<(u32, u32)> {
        crate::blocks::lock::lock(&self.counts)
            .values()
            .copied()
            .collect()
    }
}

impl Tracker {
    /// This computer's warm-up state, for `CoordinatorStatus::shader_cache`. Never waits for a
    /// render.
    #[must_use]
    pub fn state(&self) -> ShaderCacheStatus {
        self.get()
    }

    /// `Some((done, total))` while a request that has traced nothing should be told the graphics
    /// card is being prepared: this computer's warm-up runs, or a joined computer reported
    /// `PREPARING`. Several are added up (`total == 0`: unknown). Never waits for a render.
    #[must_use]
    pub fn preparing(&self) -> Option<(u32, u32)> {
        combine(self.get(), self.remote.values().into_iter())
    }

    /// The joined computers' counts this tracker adds to its own.
    #[must_use]
    pub const fn remote(&self) -> &Arc<RemotePreparing> {
        &self.remote
    }
}

/// The sum of this computer's running warm-up and the joined computers' counts.
fn combine(own: ShaderCacheStatus, remote: impl Iterator<Item = (u32, u32)>) -> Option<(u32, u32)> {
    let mut found = false;
    let (mut done, mut total) = (0_u32, 0_u32);
    if own.state == ShaderCacheState::Running {
        found = true;
        (done, total) = (own.done, own.total);
    }
    for (d, t) in remote {
        found = true;
        done = done.saturating_add(d);
        total = total.saturating_add(t);
    }
    found.then_some((done, total))
}

/// A running warm-up, stopped through it.
#[derive(Clone, Debug)]
pub struct Handle {
    tracker: Arc<Tracker>,
    cancel: Arc<Cancel>,
    generation: u64,
}

impl Handle {
    /// Stops the job after its current step; a compile already in the driver runs to its end.
    /// A warm-up started after this one does not wait for that end to be allowed.
    pub fn cancel(&self) {
        self.cancel.raise();
        self.tracker.cancel_generation(self.generation);
    }

    /// Waits until the job's thread has ended, or `end` has passed. `true` when it ended: a
    /// shutdown reports the job as unfinished otherwise.
    #[must_use]
    pub fn wait_ended(&self, end: Instant) -> bool {
        self.tracker.wait_ended(self.generation, end)
    }
}

/// The progress of one run: steps are reported from several threads, in any order.
struct Progress<'a> {
    job: &'a Job,
    /// Steps that compiled a kernel from source.
    fresh_steps: AtomicU32,
    /// Steps the device could not build; they are never counted done.
    failed_steps: AtomicU32,
    /// The first reason the run cannot go on, if any.
    halt: Mutex<Option<Ending>>,
}

impl<'a> Progress<'a> {
    const fn new(job: &'a Job) -> Self {
        Self {
            job,
            fresh_steps: AtomicU32::new(0),
            failed_steps: AtomicU32::new(0),
            halt: Mutex::new(None),
        }
    }

    /// Records one finished step in the tracker.
    fn record(&self, report: StepReport) {
        if report.fresh {
            self.job.mark_fresh();
            self.fresh_steps.fetch_add(1, Ordering::Relaxed);
        }
        match report.outcome {
            Outcome::Built => self.job.bump(),
            Outcome::Failed => {
                self.failed_steps.fetch_add(1, Ordering::Relaxed);
            }
            Outcome::Cancelled => self.stop(Ending::Stopped),
            Outcome::Lost => self.stop(Ending::Unavailable),
        }
    }

    fn stop(&self, ending: Ending) {
        crate::blocks::lock::lock(&self.halt).get_or_insert(ending);
    }

    /// Whether a step ended the run.
    fn halted(&self) -> bool {
        crate::blocks::lock::lock(&self.halt).is_some()
    }

    fn fresh_steps(&self) -> u32 {
        self.fresh_steps.load(Ordering::Relaxed)
    }

    /// Ends the run: the first halting step wins, then a lane device lost during the load
    /// phase (`load.lane_lost`: no step reported it, the loads after them did), then a cancel
    /// that left steps undone, then failed steps and steps the lane declined to load
    /// (`load.declined`): not ready for the lane. Failed steps were never counted done, so only
    /// the declined ones are taken off. Else `Ready` (a cancel after the last step changes
    /// nothing).
    fn conclude(&self, cancel: &AtomicBool, load: LoadPhase) -> Ending {
        let halted = *crate::blocks::lock::lock(&self.halt);
        let status = self.job.get();
        let failed = self.failed_steps.load(Ordering::Relaxed);
        // A failed step was tried: it is not one a cancel left undone.
        let all_done = status.total > 0 && status.done.saturating_add(failed) >= status.total;
        let ending = halted.unwrap_or_else(|| {
            if load.lane_lost {
                Ending::Unavailable
            } else if cancel.load(Ordering::Acquire) && !all_done {
                Ending::Stopped
            } else if load.declined > 0 || failed > 0 {
                Ending::Incomplete
            } else {
                Ending::Ready
            }
        });
        if ending == Ending::Incomplete {
            let declined = count(load.declined);
            self.job
                .update(|status| status.done = status.done.saturating_sub(declined));
        }
        self.job.finish(ending);
        ending
    }
}

/// How a finished step counts: a cancel stops the run, a lost lane device ends it, and a step
/// that left a kernel missing is not counted.
const fn classify(outcome: GpuWarmUp, lane_lost: bool) -> Outcome {
    if matches!(outcome, GpuWarmUp::Cancelled) {
        Outcome::Cancelled
    } else if lane_lost {
        Outcome::Lost
    } else if outcome.is_settled() {
        Outcome::Built
    } else {
        Outcome::Failed
    }
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Starts the warm-up of `gpu` in the background. `who` names the caller in the log (`serve` or
/// `join`). `None` when this build has no graphics card kernels, `gpu` has no usable device, a
/// warm-up already runs, or the thread could not start. The state of the warm-up is kept in
/// `tracker`.
#[must_use]
pub fn start_in(tracker: &Arc<Tracker>, gpu: Arc<GpuBackend>, who: &'static str) -> Option<Handle> {
    if !cfg!(feature = "gpu") || gpu.adapter_label().is_none() {
        return None;
    }
    let job = tracker.claim()?;
    let generation = job.generation;
    let cancel = Arc::new(Cancel::default());
    let for_thread = Arc::clone(&cancel);
    let spawned = crate::blocks::thread_start::spawn_named("pleochroma-shader-warmup", move || {
        // A job that replaced a cancelled one waits for it to end first, and a job that
        // was cancelled while it waited builds nothing.
        job.wait_turn();
        if !for_thread.is_set() {
            run(&gpu, &for_thread, who, &job);
        }
    });
    if let Err(error) = spawned {
        tracing::warn!(
            %error,
            "pleochroma-worker {who}: could not start the shader warm-up; the kernels build on first use"
        );
        tracker.reset_idle(generation);
        return None;
    }
    Some(Handle {
        tracker: Arc::clone(tracker),
        cancel,
        generation,
    })
}

/// The thread body: the Ray-Traced kernel, then every Path-Traced material type, plain and on
/// the tray, on as many compile threads as the machine allows.
fn run(gpu: &GpuBackend, canceller: &Cancel, who: &str, job: &Job) {
    #[cfg(all(test, feature = "gpu"))]
    {
        let hold = crate::blocks::lock::lock(&job.tracker.hold).take();
        if let Some(hold) = hold {
            hold(canceller);
        }
    }
    let cancel = &canceller.flag;
    let started = Instant::now();
    let steps = catalogue_steps(None);
    let total = count(1 + steps.len());
    let persistent = gpu.persists_pipelines();
    // A device that keeps no cache cannot share work with helpers: one thread.
    let threads = if persistent { compile_threads() } else { 1 };
    // A device that keeps no cache compiles every kernel at every start: always fresh.
    job.begin(total, !persistent);
    tracing::info!(
        "pleochroma-worker {who}: shader warm-up started ({total} steps, disk cache {}, {threads} \
         compile thread{})",
        if persistent { "kept" } else { "not kept" },
        if threads == 1 { "" } else { "s" }
    );
    let progress = Progress::new(job);
    // Ray-Traced first: its one kernel is quick.
    let compiled = GpuBackend::fresh_pipeline_compiles();
    let outcome = ray_step(cancel);
    progress.record(StepReport {
        outcome,
        fresh: !persistent || GpuBackend::fresh_pipeline_compiles() > compiled,
    });
    let declined = if progress.halted() {
        Vec::new()
    } else {
        warm_in_parallel(
            gpu,
            &steps,
            ALL_FAMILIES,
            threads,
            cancel,
            |done: StepDone| {
                let outcome = classify(done.outcome, done.on_lane && gpu.is_lost());
                tracing::debug!(
                    index = done.index,
                    fresh = done.fresh,
                    on_lane = done.on_lane,
                    ?outcome,
                    elapsed_ms = started.elapsed().as_millis(),
                    "shader warm-up step"
                );
                progress.record(StepReport {
                    outcome,
                    fresh: done.fresh,
                });
            },
        )
    };
    let ending = conclude_run(&progress, cancel, &declined, || gpu.is_lost());
    let status = job.get();
    let fresh_steps = progress.fresh_steps();
    // Per step, so one fresh kernel among many cached ones is told apart from a cold start.
    tracing::info!(
        "pleochroma-worker {who}: shader warm-up ended {ending:?} ({} of {} steps: {fresh_steps} \
         compiled, {} loaded from the cache) in {:.1} s",
        status.done,
        status.total,
        status.done.saturating_sub(fresh_steps),
        started.elapsed().as_secs_f32()
    );
}

/// Ends the run after the parallel warm-up returned `declined` (the steps the lane declined to
/// load, see `warm_in_parallel`). The device is looked at once more here, after the load phase
/// (`lane_lost`), because a loss during the loads reports on no step.
fn conclude_run(
    progress: &Progress<'_>,
    cancel: &AtomicBool,
    declined: &[usize],
    lane_lost: impl FnOnce() -> bool,
) -> Ending {
    if !declined.is_empty() {
        tracing::warn!(
            ?declined,
            "shader warm-up: the render device declined to load steps a helper built; the warm-up \
             is not ready for it"
        );
    }
    progress.conclude(
        cancel,
        LoadPhase {
            declined: declined.len(),
            lane_lost: lane_lost(),
        },
    )
}

/// The Ray-Traced backend's kernel: the lane's static backend acquires (and compiles) on first
/// use.
fn ray_step(cancel: &AtomicBool) -> Outcome {
    if cancel.load(Ordering::Acquire) {
        return Outcome::Cancelled;
    }
    // Whether the device exists does not matter here: without one the lane traces on the CPU.
    let _ = crate::render_core::whitted::warm_up();
    Outcome::Built
}

#[cfg(test)]
mod tests;
