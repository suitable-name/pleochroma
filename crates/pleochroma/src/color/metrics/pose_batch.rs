//! Many poses of one stone, evaluated across threads.
//!
//! A tilt sweep is 721 independent pure evaluations of the same prepared stone
//! ([`PreparedEval`]): the pole, which is the rating's own pose and stands at tilt 0 of every
//! axis, and the 180 other poses of each of the four axes. The functions here
//! spread them over `std::thread::scope` workers (a fixed split, or, for a stepped sweep,
//! workers pulling approved poses in order) and write every result to the slot its pose
//! owns, so the output arrays are bit-identical to the serial loop's whatever the thread
//! count. Nothing is reduced across threads: the callers' f64 means still run serially, in
//! the original order, over the finished arrays.
//!
//! Every pose is traced once into the sinks of the standard (the `pose_sinks` module); the
//! sweeps read brilliance, extinction and windowing only, so no rock is traced. The sweep of
//! all axes reads the extras from the same trace (the `rated` module).

use std::{
    any::Any,
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, sync_channel},
    },
};

use self::pose_sinks::rate_pose;
#[cfg(test)]
pub(super) use self::pose_sinks::table_facet;
#[cfg(test)]
pub(super) use self::rated::{ExtrasRater, table_surface};
pub(super) use self::{
    pose_sinks::PoseExtras,
    rated::{RatedPose, sweep_axes_gated_with_extras, sweep_axes_with_extras},
};
use super::{
    evaluate::placeholder_metrics,
    finished::FinishedStone,
    prepared::PreparedEval,
    profile::{EVALUATIONS_PER_AXIS, HALF_AXIS_PITCH_DEG},
};
use crate::{
    observation::{Observation, ObservationReason},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
    share_out::start_helper,
};

mod pose_sinks;
mod rated;

/// What a sweep reads of each pose, shared by its workers.
pub(super) trait PoseRater: Copy + Sync {
    /// What one pose yields.
    type Rated: Copy + Send;

    /// Traces and reads the pose at `yaw` and `pitch` (radians).
    fn rate(&self, yaw: f32, pitch: f32) -> Self::Rated;

    /// What a slot holds before a worker has filled it.
    fn unsampled(&self) -> Self::Rated;
}

/// The three stored curves alone, on the prepared stone.
impl PoseRater for Option<&PreparedEval<'_>> {
    type Rated = PoseReading;

    fn rate(&self, yaw: f32, pitch: f32) -> PoseReading {
        rate_pose(*self, yaw, pitch)
    }

    fn unsampled(&self) -> PoseReading {
        UNSAMPLED
    }
}

/// Most worker threads one sweep uses. Past ~16 the 181-pose axes run out of work to split
/// and the fixed cost of a scoped thread stops paying back.
pub(super) const MAX_SWEEP_THREADS: usize = 16;

/// Gate checks made ahead of one batch of evaluations, per worker thread, when a stepped
/// sweep runs in parallel: a cancel is honoured within about this many evaluations per
/// thread (a few milliseconds), and the progress callback runs on the calling thread only.
const GATE_CHUNK_PER_THREAD: usize = 4;

/// One axis's curves, `[brilliance, extinction, windowing]`, each indexed like
/// `TILT_ANGLES_DEG` (181 points, -90 to +90 degrees).
pub(super) type AxisCurves = [[f32; EVALUATIONS_PER_AXIS]; 3];

pub(super) type PoseReading = Observation<[f32; 3]>;
pub(super) type AxisReadings = [PoseReading; EVALUATIONS_PER_AXIS];

pub(super) const UNSAMPLED: PoseReading =
    Observation::unavailable(ObservationReason::NotRequested, 0);

/// One set of indexed pose observations per requested azimuth.
#[derive(Default)]
pub(super) struct AxesSweep {
    pub(super) axes: Vec<AxisReadings>,
}

/// The rating's own pose (yaw and pitch in radians): yaw 0, seen straight from above, where
/// the frame is exact. It is the pole, tilt 0, of every axis, so index 90 has the same bits on
/// each of them.
pub(super) const RATING_POSE: (f32, f32) = (0.0, FACE_UP_PITCH);

/// The poses of one axis besides the pole.
const OFF_POLE_PER_AXIS: usize = EVALUATIONS_PER_AXIS - 1;

/// How many poses a sweep of `axes` axes traces: the pole once, then the others of each axis.
pub(super) const fn sweep_jobs(axes: usize) -> usize {
    1 + axes * OFF_POLE_PER_AXIS
}

/// The axis a job of a sweep belongs to: job 0, the pole, to axis 0, job `j >= 1` to axis
/// `(j - 1) / 180`.
const fn axis_of_job(job: usize) -> usize {
    job.saturating_sub(1) / OFF_POLE_PER_AXIS
}

/// How many threads a sweep uses: `max_threads` (or the machine's parallelism when `None`),
/// at least 1 and at most [`MAX_SWEEP_THREADS`]; always 1 on `wasm32`, which cannot spawn.
pub(super) fn resolve_threads(max_threads: Option<usize>) -> usize {
    if cfg!(target_arch = "wasm32") {
        return 1;
    }
    let available = std::thread::available_parallelism().map_or(1, NonZeroUsize::get);
    max_threads.unwrap_or(available).clamp(1, MAX_SWEEP_THREADS)
}

/// Adapter for the legacy numeric-only profile APIs.
pub(super) fn display_values(reading: PoseReading) -> [f32; 3] {
    reading.value.unwrap_or_else(|| {
        let defaults = placeholder_metrics();
        [
            defaults.brilliance_pct,
            defaults.extinction_pct,
            defaults.windowing_pct,
        ]
    })
}

pub(super) fn display_curves(readings: &AxisReadings) -> AxisCurves {
    let values = readings.map(display_values);
    std::array::from_fn(|metric| std::array::from_fn(|slot| values[slot][metric]))
}

/// Runs the jobs `0..jobs` on `threads` workers and hands every result to `merge` on the
/// calling thread, in job order.
///
/// With `threads > 1` worker `t` takes jobs `t, t + threads, t + 2 * threads, ...`: a static
/// interleaved split (the cost of a job varies with how much of the stone it sees, so
/// interleaving balances better than contiguous ranges) with no shared state. A worker holds
/// at most `ahead` finished results that wait for the calling thread, and one it is handing
/// over. A panic in a job or in `merge` stops the workers and reaches the caller. A worker the
/// system refuses leaves its jobs to the calling thread, which evaluates each when its turn to
/// be merged comes.
pub(super) fn run_interleaved<T: Send>(
    jobs: usize,
    threads: usize,
    ahead: usize,
    evaluate: &(impl Fn(usize) -> T + Sync),
    merge: &mut dyn FnMut(usize, T),
) {
    let threads = threads.clamp(1, jobs.max(1));
    if threads == 1 {
        for job in 0..jobs {
            merge(job, evaluate(job));
        }
        return;
    }
    std::thread::scope(|scope| {
        // Owned by this closure: an unwinding `merge` drops them, which ends every send.
        let mut receivers: Vec<Option<Receiver<T>>> = Vec::with_capacity(threads);
        let mut handles = Vec::with_capacity(threads);
        for first in 0..threads {
            let (sender, receiver) = sync_channel(ahead);
            let Ok(handle) = start_helper(scope, move || {
                for job in (first..jobs).step_by(threads) {
                    // Fails only when the calling thread has stopped receiving.
                    if sender.send(evaluate(job)).is_err() {
                        return;
                    }
                }
            }) else {
                break;
            };
            receivers.push(Some(receiver));
            handles.push(handle);
        }
        // The workers behind the first refusal: their jobs are this thread's.
        receivers.resize_with(threads, || None);
        let mut merged = 0;
        while merged < jobs {
            let result = match &receivers[merged % threads] {
                // Fails only when the worker of this job has panicked.
                Some(receiver) => {
                    let Ok(result) = receiver.recv() else {
                        break;
                    };
                    result
                }
                None => evaluate(merged),
            };
            merge(merged, result);
            merged += 1;
        }
        drop(receivers);
        for handle in handles {
            handle.join().unwrap_or_else(|panic| resume_unwind(panic));
        }
        assert_eq!(merged, jobs, "every job reaches the calling thread");
    });
}

/// Rates every `(yaw, pitch)` pose (radians) with `rater` and returns the results in pose
/// order, on the split of [`run_interleaved`].
pub(super) fn run_poses<R: PoseRater>(
    rater: R,
    poses: &[(f32, f32)],
    threads: usize,
) -> Vec<R::Rated> {
    let threads = threads.clamp(1, poses.len().max(1));
    let mut out = Vec::with_capacity(poses.len());
    run_interleaved(
        poses.len(),
        threads,
        // No worker waits: every reading of its share fits.
        poses.len().div_ceil(threads),
        &|job| {
            let (yaw, pitch) = poses[job];
            rater.rate(yaw, pitch)
        },
        &mut |_, reading| out.push(reading),
    );
    out
}

/// The 181 `(yaw, pitch)` poses of one axis in evaluation order: the pole, which is
/// [`RATING_POSE`] for every azimuth, then pitches `0..=89` at the positive azimuth, then at
/// `positive + 180` degrees (see `evaluate_full_axis_profile_at_azimuth` for the geometry).
fn axis_poses(positive_azimuth_deg: f32) -> [(f32, f32); EVALUATIONS_PER_AXIS] {
    let positive = positive_azimuth_deg.to_radians();
    let negative = (positive_azimuth_deg + 180.0).to_radians();
    let mut poses = [RATING_POSE; EVALUATIONS_PER_AXIS];
    for (index, &deg) in HALF_AXIS_PITCH_DEG.iter().enumerate() {
        let pitch = deg.to_radians();
        poses[1 + index] = (positive, pitch);
        poses[1 + HALF_AXIS_PITCH_DEG.len() + index] = (negative, pitch);
    }
    poses
}

/// Where pose `job` of [`axis_poses`] lands in the 181-point tilt-indexed curve: the pole
/// at tilt 0 (index 90), the positive half reversed into tilt `1..=90` (pitch `p` at index
/// `180 - p`), the negative half laid down directly at tilt `-90..=-1` (pitch `p` at `p`).
const fn tilt_slot(job: usize) -> usize {
    let half = HALF_AXIS_PITCH_DEG.len();
    if job == 0 {
        half
    } else if job <= half {
        2 * half - (job - 1)
    } else {
        job - 1 - half
    }
}

/// The jobs of a sweep over `azimuths_deg`: the pole, then the other poses of each axis in
/// turn.
fn sweep_poses(azimuths_deg: &[f32]) -> Vec<(f32, f32)> {
    std::iter::once(RATING_POSE)
        .chain(
            azimuths_deg
                .iter()
                .flat_map(|&azimuth_deg| axis_poses(azimuth_deg).into_iter().skip(1)),
        )
        .collect()
}

/// One axis indexed by tilt degrees: the pole and the readings of its other 180 poses, in
/// the order of [`axis_poses`], so that every slot is written.
fn assemble_axis<T: Copy>(pole: T, others: &[T]) -> [T; EVALUATIONS_PER_AXIS] {
    let mut axis = [pole; EVALUATIONS_PER_AXIS];
    for (job, reading) in std::iter::once(&pole).chain(others).enumerate() {
        axis[tilt_slot(job)] = *reading;
    }
    axis
}

/// The axes of the readings of [`sweep_poses`], the pole written to tilt 0 of each.
fn assemble_axes<T: Copy>(readings: &[T]) -> Vec<[T; EVALUATIONS_PER_AXIS]> {
    readings
        .split_first()
        .map_or_else(Vec::new, |(&pole, others)| {
            others
                .as_chunks::<OFF_POLE_PER_AXIS>()
                .0
                .iter()
                .map(|chunk| assemble_axis(pole, chunk))
                .collect()
        })
}

type PanicPayload = Box<dyn Any + Send>;
type PoseResults<T> = Vec<(usize, T)>;

/// The approval, claim and shutdown predicates share one lock with the waiters.
#[derive(Default)]
struct GateState {
    approved: usize,
    next: usize,
    stop: bool,
    active: usize,
    failure: Option<PanicPayload>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    observation: gated_tests::Observation,
}

#[derive(Default)]
struct GateShared {
    state: Mutex<GateState>,
    wake: Condvar,
    /// How many workers have started: the sweep's thread-spawn count.
    started: AtomicUsize,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    test_wake: Condvar,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    fail_spawn_at: Option<usize>,
}

impl GateShared {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, GateState>) -> MutexGuard<'a, GateState> {
        self.wake
            .wait(state)
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self) {
        self.lock().stop = true;
        self.wake.notify_all();
    }

    fn fail(&self, panic: PanicPayload) {
        let mut state = self.lock();
        if state.failure.is_none() {
            state.failure = Some(panic);
        }
        state.stop = true;
        drop(state);
        self.wake.notify_all();
    }

    fn claim(&self, total: usize) -> Option<usize> {
        let mut state = self.lock();
        while !state.stop && state.next < total {
            if state.next < state.approved {
                let job = state.next;
                state.next += 1;
                drop(state);
                self.wake.notify_all();
                return Some(job);
            }
            #[cfg(all(test, not(target_arch = "wasm32")))]
            {
                state.observation.parked += 1;
                self.test_wake.notify_all();
            }
            state = self.wait(state);
            #[cfg(all(test, not(target_arch = "wasm32")))]
            {
                state.observation.parked -= 1;
            }
        }
        drop(state);
        None
    }

    fn approve(&self, total: usize, chunk: usize, gate: &mut dyn FnMut(usize) -> bool) {
        for start in (0..total).step_by(chunk) {
            let end = start.saturating_add(chunk).min(total);
            if self.lock().stop {
                return;
            }
            if !(start..end).all(|job| gate(axis_of_job(job))) {
                self.stop();
                return;
            }
            let mut state = self.lock();
            if state.stop {
                return;
            }
            state.approved = end;
            self.wake.notify_all();
            // The producer can run one batch ahead of the claims. A worker exit also
            // wakes this wait so no polling is needed when the pool becomes empty.
            while state.next < start && !state.stop && state.active > 0 {
                #[cfg(all(test, not(target_arch = "wasm32")))]
                {
                    state.observation.waiting_for_claims = true;
                    self.test_wake.notify_all();
                }
                state = self.wait(state);
                #[cfg(all(test, not(target_arch = "wasm32")))]
                {
                    state.observation.waiting_for_claims = false;
                }
            }
            drop(state);
        }
    }
}

/// Lives inside the scope so cancellation precedes its implicit joins on unwind.
struct CoordinatorGuard<'a> {
    shared: &'a GateShared,
    armed: bool,
}

impl Drop for CoordinatorGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.shared.stop();
        }
    }
}

/// Reserve a worker before spawning it. Dropping the closure on a failed spawn releases
/// the reservation, and dropping it on worker exit wakes the coordinator.
struct GateWorker<'a> {
    shared: &'a GateShared,
}

impl<'a> GateWorker<'a> {
    fn new(shared: &'a GateShared) -> Self {
        shared.lock().active += 1;
        Self { shared }
    }

    fn run<T>(self, total: usize, evaluate: impl Fn(usize) -> T) -> PoseResults<T> {
        self.shared.started.fetch_add(1, Ordering::Relaxed);
        // Test probe: the allocations of this worker's share of the sweep.
        #[cfg(all(test, not(target_arch = "wasm32")))]
        let probe = crate::optics::chromophore::solver::cost_tests::AllocationScope::enter();
        let results = match catch_unwind(AssertUnwindSafe(|| {
            let mut results = Vec::new();
            while let Some(job) = self.shared.claim(total) {
                results.push((job, evaluate(job)));
            }
            results
        })) {
            Ok(results) => results,
            Err(panic) => {
                self.shared.fail(panic);
                Vec::new()
            }
        };
        #[cfg(all(test, not(target_arch = "wasm32")))]
        {
            let allocated = probe.finish();
            let mut state = self.shared.lock();
            state.observation.exited += 1;
            state.observation.worker_allocations += allocated;
        }
        results
    }
}

impl Drop for GateWorker<'_> {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.active -= 1;
        drop(state);
        self.shared.wake.notify_all();
    }
}

type WorkerHandle<'scope, T> = std::thread::ScopedJoinHandle<'scope, PoseResults<T>>;

fn spawn_gate_workers<'scope, T: Send + 'scope>(
    scope: &'scope std::thread::Scope<'scope, '_>,
    shared: &'scope GateShared,
    total: usize,
    threads: usize,
    evaluate: &'scope (impl Fn(usize) -> T + Sync),
    handles: &mut Vec<WorkerHandle<'scope, T>>,
) -> std::io::Result<()> {
    for _ in 0..threads {
        let worker = GateWorker::new(shared);
        let work = move || worker.run(total, evaluate);
        #[cfg(all(test, not(target_arch = "wasm32")))]
        if shared.fail_spawn_at == Some(handles.len()) {
            shared.wait_for_parked(handles.len());
            return Err(std::io::Error::other(
                "injected partial pose worker startup failure",
            ));
        }
        let handle = std::thread::Builder::new().spawn_scoped(scope, work)?;
        handles.push(handle);
    }
    Ok(())
}

fn execute_gated<T: Send>(
    shared: &GateShared,
    total: usize,
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
    evaluate: &(impl Fn(usize) -> T + Sync),
) -> Result<Vec<PoseResults<T>>, WorkerSpawnError> {
    std::thread::scope(|scope| {
        let mut guard = CoordinatorGuard {
            shared,
            armed: true,
        };
        let mut handles = Vec::with_capacity(threads);
        // A worker that cannot be spawned stops the sweep before a single pose is approved: the
        // workers already started are stopped and joined, and the caller gets the error.
        let coordinated = catch_unwind(AssertUnwindSafe(|| {
            match spawn_gate_workers(scope, shared, total, threads, evaluate, &mut handles) {
                Ok(()) => {
                    shared.approve(total, chunk, gate);
                    None
                }
                Err(error) => {
                    shared.stop();
                    Some(WorkerSpawnError::from(error))
                }
            }
        }));
        let spawn_error = match coordinated {
            Ok(error) => error,
            Err(panic) => {
                shared.fail(panic);
                None
            }
        };

        let mut per_thread = Vec::with_capacity(handles.len());
        for handle in handles {
            let outcome = handle.join();
            #[cfg(all(test, not(target_arch = "wasm32")))]
            {
                shared.lock().observation.joined += 1;
            }
            match outcome {
                Ok(results) => per_thread.push(results),
                Err(panic) => shared.fail(panic),
            }
        }

        let failure = shared.lock().failure.take();
        if let Some(panic) = failure {
            resume_unwind(panic);
        }
        guard.armed = false;
        spawn_error.map_or(Ok(per_thread), Err)
    })
}

/// A pose worker thread could not be spawned (the system refused it); the sweep ran no pose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerSpawnError {
    /// The kind of the system's refusal.
    pub kind: std::io::ErrorKind,
    /// The system's message.
    pub message: String,
}

impl From<std::io::Error> for WorkerSpawnError {
    fn from(error: std::io::Error) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

impl std::fmt::Display for WorkerSpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "could not start a pose worker thread: {}", self.message)
    }
}

impl std::error::Error for WorkerSpawnError {}

/// [`run_poses`] for a stepped sweep on `threads` workers that live for the whole sweep.
/// Before each pose `gate(axis)` is asked on the calling thread, `chunk` poses at a time.
/// The first `false` stops further approvals and claims. Every result lands in the slot
/// its pose owns, so a completed sweep equals the serial loop's, bit for bit.
fn run_gated_parallel<R: PoseRater>(
    rater: R,
    poses: &[(f32, f32)],
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Result<Option<Vec<R::Rated>>, WorkerSpawnError> {
    gated_sweep(rater, poses, threads, chunk, gate).map(|(readings, _)| readings)
}

/// What [`gated_sweep`] reports besides the results: how many workers started over the whole
/// sweep, and how many poses each of them claimed.
type SweepWorkers = (usize, Vec<usize>);

/// What [`gated_sweep`] returns: one result per pose, `None` when the gate refused, and the
/// worker statistics.
type GatedSweep<T> = (Option<Vec<T>>, SweepWorkers);

/// [`run_gated_parallel`] with its worker statistics ([`SweepWorkers`]).
fn gated_sweep<R: PoseRater>(
    rater: R,
    poses: &[(f32, f32)],
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Result<GatedSweep<R::Rated>, WorkerSpawnError> {
    let shared = GateShared::default();
    let per_thread = execute_gated(&shared, poses.len(), threads, chunk, gate, &|job| {
        let (yaw, pitch) = poses[job];
        rater.rate(yaw, pitch)
    })?;
    let workers = (
        shared.started.load(Ordering::Relaxed),
        per_thread.iter().map(Vec::len).collect(),
    );
    if shared.lock().stop {
        return Ok((None, workers));
    }
    let mut out = vec![rater.unsampled(); poses.len()];
    for (job, value) in per_thread.into_iter().flatten() {
        out[job] = value;
    }
    Ok((Some(out), workers))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gated_tests;

/// Full-axis profiles for every azimuth of `azimuths_deg`, evaluated `chunk` poses at a
/// time. Before each pose `gate(axis)` is asked on the calling thread; the first `false`
/// stops the whole sweep (`None`, nothing further is asked), exactly the cancel semantics
/// of the serial stepped sweep. With several threads the poses after a batch of approvals are
/// evaluated by workers that live for the whole sweep (see [`run_gated_parallel`]), so
/// progress runs about `chunk` poses ahead of the work.
pub(super) fn evaluate_axes<R: PoseRater>(
    rater: R,
    azimuths_deg: &[f32],
    threads: usize,
    chunk: usize,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Result<Option<Vec<[R::Rated; EVALUATIONS_PER_AXIS]>>, WorkerSpawnError> {
    let poses = sweep_poses(azimuths_deg);
    let total = poses.len();
    let chunk = chunk.clamp(1, total.max(1));
    let triples = if threads > 1 && total > 0 {
        match run_gated_parallel(rater, &poses, threads, chunk, gate)? {
            Some(triples) => triples,
            None => return Ok(None),
        }
    } else {
        let mut triples = vec![rater.unsampled(); total];
        let mut start = 0;
        while start < total {
            let end = (start + chunk).min(total);
            for job in start..end {
                if !gate(axis_of_job(job)) {
                    return Ok(None);
                }
            }
            for (slot, &(yaw, pitch)) in triples[start..end].iter_mut().zip(&poses[start..end]) {
                *slot = rater.rate(yaw, pitch);
            }
            start = end;
        }
        triples
    };
    Ok(Some(assemble_axes(&triples)))
}

/// The full-axis profile of each azimuth in `azimuths_deg`, with no cancel hook: one
/// prepared stone, every pose in one parallel batch. `max_threads` caps the workers
/// (`None` = the machine's parallelism, at most [`MAX_SWEEP_THREADS`]).
///
/// There is no gate to refuse, so no stopped sweep exists to be mistaken for an empty one:
/// the result always has one curve set per azimuth.
pub(super) fn sweep_axes(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
) -> AxesSweep {
    let prepared = PreparedEval::new_finished(stone, material);
    sweep_prepared(
        prepared.as_ref(),
        azimuths_deg,
        resolve_threads(max_threads),
    )
}

/// [`sweep_axes`] with the preparation the caller holds.
pub(super) fn sweep_prepared(
    prepared: Option<&PreparedEval<'_>>,
    azimuths_deg: &[f32],
    threads: usize,
) -> AxesSweep {
    let readings = run_poses(prepared, &sweep_poses(azimuths_deg), threads);
    AxesSweep {
        axes: assemble_axes(&readings),
    }
}

/// [`sweep_axes`] with `gate(axis)` asked before every pose (see [`evaluate_axes`]); `None`
/// when the gate stopped the sweep.
pub(super) fn sweep_axes_gated(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    azimuths_deg: &[f32],
    max_threads: Option<usize>,
    gate: &mut dyn FnMut(usize) -> bool,
) -> Result<Option<AxesSweep>, WorkerSpawnError> {
    let prepared = PreparedEval::new_finished(stone, material);
    let threads = resolve_threads(max_threads);
    let chunk = gate_chunk(threads);
    Ok(
        evaluate_axes(prepared.as_ref(), azimuths_deg, threads, chunk, gate)?
            .map(|axes| AxesSweep { axes }),
    )
}

/// The poses asked for ahead of one batch of a gated sweep on `threads` workers.
///
/// Serial (wasm, or one thread): ask, evaluate, ask, ... one evaluation per ask. Parallel:
/// ask a few evaluations per thread ahead, then run that batch across the workers.
const fn gate_chunk(threads: usize) -> usize {
    if threads > 1 {
        threads * GATE_CHUNK_PER_THREAD
    } else {
        1
    }
}

#[cfg(test)]
mod tests;
