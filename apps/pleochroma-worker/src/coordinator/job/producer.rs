//! A coordinator job's producer thread.
//!
//! Wait for the viewer's turn (or whole-image slot), take lanes, run the `LanePool` over the
//! request's sample range, and hand every finished chunk to the emitter (see
//! `crate::stream_emit::run_stream_with`), which keeps heartbeating the viewer the whole time.

#[cfg(not(test))]
use super::finish::union_range;
#[cfg(test)]
pub(super) use super::finish::{add_contribution, union_range};
use super::{
    Coordinator, LaneKey, RateBook,
    acquire::{LaneSet, TakenLane, acquire_lanes, job_lanes},
    errors::{failure_of, image_refused, lost, merge_failed},
    finish::finish_complete,
    late::{LaneTable, LateFrames, LateLanes},
    limits::{
        Admission, JobParkedBudget, LaneFrames, Reservation, contribution_bytes, hdr_bytes,
        job_bytes, lane_bytes, parked_bytes,
    },
    over_budget, over_budget_for_lane,
    plan::{JobPlan, WorkerPick},
    served::LanesRun,
    supersede::{Newest, StopReason, stop_reason},
};
use crate::{
    assets::HeldAsset,
    coordinator::JobLanes,
    stream_emit::{ContributionSlot, ProducerOutcome, ProducerSink},
};
use glam::Vec3;
use pleochroma_dispatch::{
    CancelToken, ChunkResult, LaneFeed, LanePool, Merger, ParkedBudget, PoolEvent, PoolStatus,
    RateModel, RunRefused, SampleRange, WorkerLane,
};
use pleochroma_net::{
    SceneState,
    messages::{ErrorMsg, LostLight, RequestIntent},
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

/// Everything one job's producer thread owns.
pub struct Job {
    /// The process's coordinator state.
    pub coordinator: Arc<Coordinator>,
    /// The viewer's FIFO key (its certificate).
    pub viewer: Arc<str>,
    /// The coordinator's lane rates (`Coordinator::rates`, shared by every connection and
    /// the planner), carried across requests.
    pub rates: Arc<Mutex<RateBook>>,
    /// The scene every lane renders, byte for byte.
    pub scene: SceneState,
    /// The request's sample range.
    pub range: SampleRange,
    /// The viewer request's intent (a `FinalImageRequest` counts as `Batch`): it picks the
    /// quality of the Stone Shadow every lane of the job builds, the own lane and the joined
    /// workers alike, so their samples sum consistently.
    pub intent: RequestIntent,
    /// Lanes and scheduling.
    pub plan: JobPlan,
    /// The HDR map held for the job: forwarded to joined workers that ask,
    /// and keeping the own lane's decoded map pinned until the job ends.
    pub asset: Option<Arc<HeldAsset>>,
    /// The viewer's reserved tail of a `FinalImageRequest`, if it asked to contribute
    /// one. `range` above is the SERVER's own share only; once the pool completes it,
    /// [`run`] waits on this slot and folds it in (or reclaims it) before finishing.
    pub contribution: Option<Arc<ContributionSlot>>,
    /// Every lane the job runs on, by machine, late lanes included, for the request's log
    /// line.
    pub lanes_run: Arc<LanesRun>,
}

/// What the runs of one job share: its lane state and the token that stops the pool (the
/// emitter's cancel and a newer live view raise it, see [`run`]). A reclaim runs on the same
/// ones.
pub(super) struct RunState<'a> {
    pub(super) shared: &'a Arc<JobLanes>,
    pub(super) stop: &'a CancelToken,
}

/// Where the chunks the pool merged go: the emitter's [`ProducerSink`] in a job, a
/// recorder in a test.
pub(super) trait ChunkTarget: Send + Sync {
    /// One chunk of `done` samples, summed in `sum` (`width * height` long), which lost
    /// `lost` to failed field solves.
    fn add_chunk(&self, done: u32, sum: &[Vec3], lost: LostLight);
}

impl ChunkTarget for ProducerSink {
    fn add_chunk(&self, done: u32, sum: &[Vec3], lost: LostLight) {
        Self::add_chunk(self, done, sum, lost);
    }
}

/// Forwards every chunk of the wrapped lane to its [`ChunkTarget`] at merge time: the pool
/// calls [`WorkerLane::chunk_merged`] when the [`Merger`] has accepted the chunk and lends
/// the folded buffer, so nothing is copied and nothing is forwarded that the merger
/// refused. A chunk the merger refuses (an overlap after a requeue, or the parked-bytes
/// budget) would otherwise show the viewer a `FRAME` delta for samples the authoritative
/// total never counted.
pub(super) struct SinkLane {
    pub(super) inner: Arc<dyn WorkerLane>,
    pub(super) target: Arc<dyn ChunkTarget>,
}

impl WorkerLane for SinkLane {
    fn name(&self) -> &str {
        self.inner.name()
    }

    fn lost(&self) -> bool {
        self.inner.lost()
    }

    /// The wrapped lane's own answer: the reason that ends the run is the lane's,
    /// not this wrapper's.
    fn fatal(&self) -> Option<String> {
        self.inner.fatal()
    }

    /// The wrapped lane's request to give its connection up between chunks.
    fn should_yield(&self) -> bool {
        self.inner.should_yield()
    }

    fn render_chunk(
        &self,
        scene: &SceneState,
        range: SampleRange,
        cancel: &CancelToken,
    ) -> ChunkResult {
        self.inner.render_chunk(scene, range, cancel)
    }

    fn chunk_merged(&self, range: SampleRange, done: u32, sum: &[Vec3], lost: LostLight) {
        self.inner.chunk_merged(range, done, sum, lost);
        self.target.add_chunk(done, sum, lost);
    }
}

/// Runs `job` to its end and finishes `sink` accordingly.
///
/// # The viewer's FIFO turn is held through the contribution wait
///
/// [`finish_complete`] (not this function) drops `admission`: for a job with a reserved
/// viewer share ([`Job::contribution`]), the picture isn't final the moment the
/// server's own lanes finish -- it still needs the viewer's contribution (or a
/// reclaim). Releasing the viewer's FIFO slot before that would let this same viewer's
/// next queued job start racing a contribution upload still in flight for this one.
pub fn run(job: &Job, sink: ProducerSink) {
    // An image whose pixel count cannot be addressed is the request's own fault: refused
    // before it claims a place, reserves memory or checks a lane out.
    if let Err(refused) = pixel_counts(&job.scene) {
        return sink.finish(ProducerOutcome::Failed(image_refused(&refused)));
    }
    let stop = CancelToken::new();
    // Workers that left since the last job take their book entries with them.
    job.coordinator.forget_departed_workers();
    let newest = wire_stop(job, &sink, &stop);
    let newest = newest.as_ref();
    let Some(admission) = admit(job, &sink, newest) else {
        let outcome = stopped(&sink, newest);
        return sink.finish(outcome);
    };
    // Reserved only now, after the wait for the viewer's turn or slot: a job queued
    // behind another one of the same viewer must not hold coordinator-wide memory budget
    // while it hasn't even started. The lane-independent frame buffers come first, with
    // whatever the job pins beside them (see `extra_bytes`); the lanes' own frame buffers
    // are charged once the lanes are known (`reserve_lane_frames`).
    let bytes = job_bytes(job.scene.width, job.scene.height).saturating_add(extra_bytes(job));
    let Ok(reservation) = job.coordinator.budget().try_reserve(bytes) else {
        let error = over_budget(&job.coordinator, bytes);
        drop(admission);
        return sink.finish(ProducerOutcome::Failed(error));
    };
    // The emitter still holds these buffers while it writes the last events, after this
    // producer returned: the reservation goes with them.
    sink.hold_until_emitted(reservation.into_owned());
    // The merger spans the server's share and the viewer's reserved tail, so the viewer's
    // contribution is one more add into it. Shares that do not join end the request now.
    let reserved = job.contribution.as_ref().map(|slot| slot.reserved());
    let merger_range = match union_range(job.range, reserved) {
        Ok(range) => range,
        Err(why) => {
            drop(admission);
            return sink.finish(ProducerOutcome::Failed(merge_failed(&why)));
        }
    };
    let shared = job_lanes(job);
    let lanes = acquire_lanes(job, &|| stop_requested(&sink, newest), &shared);
    if lanes.is_empty() {
        drop(admission);
        let outcome = failed_or_stopped(
            &sink,
            newest,
            lost("no joined worker is connected that can take the request"),
        );
        return sink.finish(outcome);
    }
    let (lanes, lane_frames) = match reserve_lane_frames(job, lanes) {
        Ok(reserved) => reserved,
        Err(error) => {
            drop(admission);
            return sink.finish(ProducerOutcome::Failed(error));
        }
    };
    let sink = Arc::new(sink);
    let state = RunState {
        shared: &shared,
        stop: &stop,
    };
    let end = run_pool(
        job,
        (lanes, lane_frames),
        (&state, &sink),
        (job.range, merger_range),
    );
    let Ok(sink) = Arc::try_unwrap(sink) else {
        // Unreachable: the pool (and every lane holding a clone) is gone by now. Dropping
        // the last clone still ends the stream (as an internal error).
        drop(admission);
        return;
    };
    finish_run(job, admission, &state, newest, end, sink);
}

/// How a pool run ended. Only a complete run has a picture: the merger of any other run is
/// freed inside [`run_pool`], so no caller can hold its parked frames without the memory
/// reservation that pays for them.
pub(super) enum PoolEnd {
    /// Every sample of the run is folded into the merger, which holds no parked frame.
    Complete(Merger),
    /// The run stopped short, with this status.
    Incomplete(PoolStatus),
}

/// The merger of a run over `merger_range`, and the allowance it parks in: `reservation`
/// lives with the allowance, which the merger holds for as long as it lives.
pub(super) fn run_merger(
    pixels: usize,
    merger_range: SampleRange,
    reservation: Reservation<'_>,
) -> (Arc<JobParkedBudget>, Merger) {
    let parked = Arc::new(JobParkedBudget::backed(reservation));
    let merger = Merger::new(pixels, merger_range)
        .with_parked_budget(Arc::clone(&parked) as Arc<dyn ParkedBudget>);
    (parked, merger)
}

/// Only a complete pool keeps the viewer's turn for a pending contribution.
pub(super) fn finish_run(
    job: &Job,
    admission: Admission<'_>,
    state: &RunState<'_>,
    newest: Option<&Newest<'_>>,
    end: PoolEnd,
    sink: ProducerSink,
) {
    match end {
        PoolEnd::Complete(merger) => finish_complete(job, sink, merger, (admission, state)),
        PoolEnd::Incomplete(PoolStatus::Cancelled { .. }) => {
            drop(admission);
            let outcome = stopped(&sink, newest);
            sink.finish(outcome);
        }
        PoolEnd::Incomplete(failed) => {
            drop(admission);
            let error = failure_of(&failed, |missing| {
                format!("every render lane failed with {missing} sample(s) of the request left")
            });
            sink.finish(ProducerOutcome::Failed(error));
        }
    }
}

/// The pixels of the scene's image for a lane's need or the load book (`u32`), saturating:
/// an image whose product overflows asks for more than any worker accepts, never for a
/// wrapped small count. The run itself refuses such an image ([`pixel_counts`]).
pub(super) const fn scene_pixels(scene: &SceneState) -> u32 {
    scene.width.saturating_mul(scene.height)
}

/// Makes a stop raise `stop` and wake the registry's waits and the viewer queues' waits, and claims the job's place as
/// its viewer's newest live view. A stop is the emitter's cancel (a viewer `CANCEL`, a
/// pipelined request, a closed connection) or a newer live view of the viewer replacing the
/// job; either raises the pool's token itself, so no thread polls for it.
fn wire_stop<'a>(job: &'a Job, sink: &ProducerSink, stop: &CancelToken) -> Option<Newest<'a>> {
    let raise: Arc<dyn Fn() + Send + Sync> = {
        let coordinator = Arc::clone(&job.coordinator);
        let stop = stop.clone();
        Arc::new(move || {
            stop.cancel();
            if let Some(registry) = &coordinator.registry {
                registry.wake();
            }
            // A job that waits for its viewer's FIFO turn or whole-image slot sleeps there.
            coordinator.queues.wake();
        })
    };
    sink.on_cancel({
        let raise = Arc::clone(&raise);
        move || raise()
    });
    let newest = claim_newest(job);
    if let Some(newest) = &newest {
        newest.on_replaced(move || raise());
    }
    // A stop that came before the hooks were registered.
    if stop_requested(sink, newest.as_ref()) {
        stop.cancel();
    }
    newest
}

/// The job's claim on being its viewer's newest live-view job, for a job that takes
/// joined workers and is `Interactive`: a newer one of the same viewer supersedes it
/// ([`Newest::is_superseded`]), so a client that never cancels cannot run several live-view
/// jobs at once, each over every idle worker.
fn claim_newest(job: &Job) -> Option<Newest<'_>> {
    let claim = (job.intent == RequestIntent::Interactive
        && !job.plan.whole_image
        && job.plan.workers != WorkerPick::None)
        .then(|| job.coordinator.supersession.claim(&job.viewer));
    if claim.is_some()
        && let Some(registry) = &job.coordinator.registry
    {
        // An older job of this viewer that waits for a connection looks again and ends.
        registry.wake();
    }
    claim
}

/// Whether the job must stop: the emitter raised the cancel flag, or a newer live-view
/// request of the same viewer replaced it.
fn stop_requested(sink: &ProducerSink, newest: Option<&Newest<'_>>) -> bool {
    stop_of(sink, newest).is_some()
}

/// Why the job has to stop, if it does (see [`stop_reason`]).
fn stop_of(sink: &ProducerSink, newest: Option<&Newest<'_>>) -> Option<StopReason> {
    stop_reason(
        sink.is_cancelled(),
        newest.is_some_and(Newest::is_superseded),
    )
}

/// How a job that [`stop_requested`] ends: cancelled (the emitter then answers `DONE`
/// cancelled), or, when only a newer request replaced it, [`ProducerOutcome::Replaced`]: the
/// coordinator cancels it itself and the emitter answers it exactly as a viewer `CANCEL`.
fn stopped(sink: &ProducerSink, newest: Option<&Newest<'_>>) -> ProducerOutcome {
    match stop_of(sink, newest) {
        Some(StopReason::Superseded) => ProducerOutcome::Replaced,
        _ => ProducerOutcome::Cancelled,
    }
}

/// [`stopped`] when the job was asked to stop, else the failure `error`.
pub(super) fn failed_or_stopped(
    sink: &ProducerSink,
    newest: Option<&Newest<'_>>,
    error: ErrorMsg,
) -> ProducerOutcome {
    if stop_requested(sink, newest) {
        stopped(sink, newest)
    } else {
        ProducerOutcome::Failed(error)
    }
}

/// Waits for the job's place in its viewer's limits: one of the viewer's whole-image slots
/// ([`JobConfig::jobs_per_viewer`](super::JobConfig::jobs_per_viewer)) for a whole-image
/// job, its FIFO turn for a job that takes joined workers and is not a live view, nothing
/// for a live-view job (the newest of a viewer wins instead, see [`claim_newest`]). `None`
/// when the request was cancelled or replaced while it waited.
fn admit<'a>(
    job: &'a Job,
    sink: &ProducerSink,
    newest: Option<&Newest<'_>>,
) -> Option<Admission<'a>> {
    let queues = &job.coordinator.queues;
    let stop = || stop_requested(sink, newest);
    if job.plan.whole_image {
        let cap = job.coordinator.job_config().jobs_per_viewer;
        return queues
            .wait_slot(&job.viewer, cap, stop)
            .map(Admission::slot);
    }
    if job.plan.fifo {
        return queues.wait_turn(&job.viewer, stop).map(Admission::turn);
    }
    Some(Admission::default())
}

/// What `job` pins besides the frame buffers every job and lane holds: one full-frame
/// buffer for the viewer's upload while it is in flight ([`Job::contribution`]) and the
/// HDR map ([`Job::asset`], see [`hdr_bytes`]: the encoded bytes once, shared by all
/// lanes, plus the decoded texels when the own lane renders it).
fn extra_bytes(job: &Job) -> u64 {
    let contribution = if job.contribution.is_some() {
        contribution_bytes(job.scene.width, job.scene.height)
    } else {
        0
    };
    let hdr = job.asset.as_ref().map_or(0, |asset| {
        let encoded = u64::try_from(asset.bytes().len()).unwrap_or(u64::MAX);
        let texels = asset
            .map()
            .map(|map| map.width() as u64 * map.height() as u64);
        hdr_bytes(encoded, texels)
    });
    contribution.saturating_add(hdr)
}

/// Charges `lanes`' frame buffers (`lane_bytes`) and the job's parked-chunk allowance
/// ([`parked_bytes`]) against the coordinator's memory budget, dropping trailing lanes
/// (joined workers go back to the registry) until what is left fits. The frames are one
/// reservation per lane ([`LaneFrames`]), each released when its lane ends.
///
/// # Errors
///
/// [`over_budget`]'s refusal when not even one lane fits next to what the budget
/// already holds.
pub(super) fn reserve_lane_frames(
    job: &Job,
    mut lanes: LaneSet,
) -> Result<(LaneSet, LaneFrames<'_>), ErrorMsg> {
    let (width, height) = (job.scene.width, job.scene.height);
    let wanted = lanes.len();
    for count in (1..=wanted).rev() {
        let n = u32::try_from(count).unwrap_or(u32::MAX);
        if let Ok(reservation) = LaneFrames::charge(job.coordinator.budget(), (width, height), n) {
            if count < wanted {
                tracing::info!(
                    "coordinator job: running on {count} of {wanted} lane(s) -- the frame buffers \
                     of more would exceed the memory budget (--max-job-memory-mib)"
                );
                lanes.truncate(count);
            }
            return Ok((lanes, reservation));
        }
    }
    // The base reservation of `run` is the job's own: what is missing is one lane.
    Err(over_budget_for_lane(
        &job.coordinator,
        lane_bytes(width, height, 1).saturating_add(parked_bytes(width, height, 1)),
    ))
}

/// The image's pixel count as the merger addresses it (`usize`) and as the rate book keys
/// it (`u32`), checked: a scene whose product overflows is [`RunRefused::ImageTooLarge`],
/// never a wrapped count (in a release build the unchecked product wraps silently).
pub(super) fn pixel_counts(scene: &SceneState) -> Result<(usize, u32), RunRefused> {
    let too_large = RunRefused::ImageTooLarge {
        width: scene.width,
        height: scene.height,
    };
    let book = scene.width.checked_mul(scene.height).ok_or(too_large)?;
    let merger = usize::try_from(book).map_err(|_| too_large)?;
    Ok((merger, book))
}

/// The pool index of the lane `event` ends for the job's held-lane bookkeeping, if it is
/// one of the pool's lane-ending events that release a joined lane's slot and frame
/// reservation (`LaneRemoved`, `LaneRetired`, `LaneYielded`, `LaneFinished`; see `HeldLanes`).
/// Failures, chunk errors and every other event return `None`: a lane that merely reports
/// itself lost may recover, so releasing on that would let it render uncharged.
pub(super) const fn ended_lane(event: &PoolEvent) -> Option<usize> {
    match event {
        PoolEvent::LaneRemoved { lane, .. }
        | PoolEvent::LaneRetired { lane, .. }
        | PoolEvent::LaneYielded { lane, .. }
        | PoolEvent::LaneFinished { lane, .. } => Some(*lane),
        _ => None,
    }
}

/// Records in `run` the lane a [`PoolEvent::LaneStarted`] names (and nothing for any other
/// event): a lane counts as having run when the pool starts it, not when it was checked out,
/// so one the pool dropped or refused never shows in the request's log line.
pub(super) fn note_started(event: &PoolEvent, table: &LaneTable, run: &LanesRun) {
    if let PoolEvent::LaneStarted { lane } = event
        && let Some(key) = table.key_of(*lane)
    {
        run.add(key);
    }
}

/// Builds the pool from `lanes` (rates from the coordinator's book), runs it over `range`
/// with the emitter's cancel flag bridged into the pool's token, and stores the lanes'
/// rates back. `range` is `job.range` for the server's own share, or the viewer's
/// reserved tail when [`reclaim`] re-runs this for it. The [`Merger`] of a complete run is
/// anchored at `range.first_sample` and spans `merger_range` ([`union_range`]: the run's
/// range, or that followed by the viewer's reserved tail).
///
/// `lane_frames` pay for the lanes and their parked chunks. All of it goes back in the
/// order of what it pays for: the lanes are dropped before their reservations, and the
/// parked allowance travels with the merger.
pub(super) fn run_pool<'j>(
    job: &'j Job,
    (lanes, lane_frames): (LaneSet, LaneFrames<'j>),
    (state, sink): (&RunState<'_>, &Arc<ProducerSink>),
    (range, merger_range): (SampleRange, SampleRange),
) -> PoolEnd {
    let RunState { shared, stop } = *state;
    let (pixels, image_pixels) = match pixel_counts(&job.scene) {
        Ok(counts) => counts,
        // `run` refuses such an image before it gets here; a reclaim of the viewer's tail
        // reaches this only with the same scene, so this is the same answer, not a panic.
        Err(refused) => {
            return PoolEnd::Incomplete(status_of(Err(refused)));
        }
    };
    let table = LaneTable::default();
    // The job's own allowance of chunks parked ahead of the merge frontier: reserved with
    // the lane frames (`reserve_lane_frames`), one frame per lane plus one.
    let LaneFrames {
        lanes: frames,
        parked,
    } = lane_frames;
    let (parked, merger) = run_merger(pixels, merger_range, parked);
    // Every lane forwards its chunks to the emitter when the merger accepts them (see
    // `SinkLane`); the clones are gone with the pool and the feed.
    let target: Arc<dyn ChunkTarget> = Arc::clone(sink) as Arc<dyn ChunkTarget>;
    let (mut pool, mut joined, own_frames) =
        seed_pool(job, (lanes, frames), &table, &target, &parked, image_pixels);
    let feed = LateLanes::for_job(
        job,
        shared,
        &table,
        &mut joined,
        (target, Arc::clone(&parked)),
    );
    let events = |event: PoolEvent| on_pool_event(&event, feed.as_ref(), &table, &job.lanes_run);
    let late = feed.as_ref().map(|feed| feed as &dyn LaneFeed);
    let status = pool.run_into_fed(&job.scene, range, &merger, stop, &events, late);
    {
        let mut book = crate::blocks::lock::lock(&job.rates);
        for (index, key) in table.keys() {
            if let Some(rate) = pool.rate(index).and_then(|r| r.estimate()) {
                book.set(key, image_pixels, rate);
            }
        }
    }
    // The lanes and the buffers they own go first, then the reservations that pay for them
    // (the feed's, those a job without a feed kept in `joined`, and the own lane's).
    drop(pool);
    table.forget_joined();
    drop(feed);
    drop(joined);
    drop(own_frames);
    // A fresh merger built for this exact image and range cannot mismatch; if it ever does,
    // that is a bug in the merge, not lost lanes: the viewer gets the internal error
    // ([`PoolStatus::MergeFailed`]), never a message about workers.
    match status_of(status) {
        PoolStatus::Complete => {
            parked.settle();
            PoolEnd::Complete(merger)
        }
        stopped_short => {
            // Its parked frames are freed here; the allowance goes with its last holder.
            drop(merger);
            PoolEnd::Incomplete(stopped_short)
        }
    }
}

/// What the worker does with one event of the pool, on the pool's own thread.
///
/// A lane counts as having run when the pool starts it, not when it was checked out: one
/// the pool refused or dropped never traced anything. A joined lane's slot and
/// frame reservation are released when the pool reports the lane ended (`LaneRemoved`,
/// `LaneRetired`, `LaneYielded` or `LaneFinished`), not when it merely reports itself lost
/// or fails a chunk (see `HeldLanes`, `ended_lane`); its worker connection goes back to the
/// registry at the same moment. Every event is logged ([`event_line`]).
pub(super) fn on_pool_event(
    event: &PoolEvent,
    feed: Option<&LateLanes<'_>>,
    table: &LaneTable,
    run: &LanesRun,
) {
    note_started(event, table, run);
    if let Some(lane) = ended_lane(event) {
        // The lane's own buffers go before its reservation does.
        table.free_buffers(lane);
        if let Some(feed) = feed {
            feed.lane_ended(lane);
        }
        table.release_connection(lane);
    }
    log_event(event);
}

/// The status of a pool run: a refusal of the run is a merge failure (the viewer's internal
/// error), never "every lane failed". A merger built for this exact image and range
/// cannot mismatch, and an image the run could not address is refused by [`run`] before
/// any lane is taken; both are therefore the coordinator's own bugs.
pub(super) fn status_of(result: Result<PoolStatus, RunRefused>) -> PoolStatus {
    result.unwrap_or_else(|refused| PoolStatus::MergeFailed {
        error: refused.to_string(),
    })
}

/// A pool holding `lanes` (rates from the coordinator's book, each wrapped in a [`SinkLane`]
/// that forwards to `target`) with every lane's key registered in `table` under its pool
/// index, plus the pool indices of the joined-worker lanes among them (the late-lane feed
/// counts those).
///
/// Each lane's frames come with it (`frames`, in lane order): a joined lane's go to the
/// returned list beside its index, so the feed releases them when the pool ends that lane
/// the own lane's stay with the run.
fn seed_pool<'j>(
    job: &Job,
    (lanes, frames): (LaneSet, Vec<Reservation<'j>>),
    table: &LaneTable,
    target: &Arc<dyn ChunkTarget>,
    parked: &Arc<JobParkedBudget>,
    image_pixels: u32,
) -> (LanePool, Vec<(usize, LateFrames<'j>)>, Vec<Reservation<'j>>) {
    let mut pool = LanePool::new(job.plan.pool);
    let mut joined = Vec::new();
    let mut own_frames = Vec::new();
    let book = crate::blocks::lock::lock(&job.rates);
    let mut seeded = BTreeSet::new();
    let mut frames = frames.into_iter();
    // What a lane without a stored rate is counted at: the mean of the job's lanes that
    // have one, so it neither dwarfs nor vanishes next to them.
    let unmeasured = unmeasured_rate(&book, lanes.iter().map(|taken| &taken.key), image_pixels);
    for taken in lanes {
        let lane_frames = frames.next();
        let TakenLane {
            key,
            lane: inner,
            joined: connection,
        } = taken;
        let rate = lane_rate(&book, &key, (image_pixels, unmeasured), &mut seeded);
        let is_joined = matches!(key, LaneKey::Worker(_));
        let lane = SinkLane {
            inner,
            target: Arc::clone(target),
        };
        let index = pool.add_lane(Arc::new(lane), rate);
        if let Some(reservation) = lane_frames {
            if is_joined {
                joined.push((index, LateFrames::started(reservation, Arc::clone(parked))));
            } else {
                own_frames.push(reservation);
            }
        }
        if let Some(connection) = connection {
            table.keep_joined(index, connection);
        }
        table.register(index, key);
    }
    drop(book);
    (pool, joined, own_frames)
}

/// The rate a lane with no stored rate is counted at in the pool's shares: the mean of the
/// stored rates (for `pixels` pixels) of the lanes `keys` names, or [`NEUTRAL_RATE`] when
/// none of them has one. The pool weighs every lane's current rate against the others', so
/// a fixed guess would be right for one image size only; the mean is the same
/// kind of number as the rates beside it. The lane's own first chunk then calibrates it.
pub(super) fn unmeasured_rate<'k>(
    book: &RateBook,
    keys: impl IntoIterator<Item = &'k LaneKey>,
    pixels: u32,
) -> f64 {
    let (sum, count) = keys
        .into_iter()
        .filter_map(|key| book.get(key, pixels))
        .fold((0.0, 0_u32), |(sum, count), rate| (sum + rate, count + 1));
    if count == 0 {
        NEUTRAL_RATE
    } else {
        sum / f64::from(count)
    }
}

/// The rate every lane is counted at when no lane of the job has a stored one: equal
/// rates give equal shares, so only the ratio to the others, never the number, matters.
pub(super) const NEUTRAL_RATE: f64 = 1.0;

/// The rate model a pool lane keyed `key` starts from: calibrated from the book's rate for
/// `pixels` pixels, or uncalibrated at `unmeasured` ([`unmeasured_rate`]) without one.
/// `seeded` holds the keys this job already seeded: the second and later lane of one
/// worker (`join --slots K` connections share a key) is [`RateModel::staggered`], so it
/// starts half a chunk out of phase with the first and one renders while the other uploads.
pub(super) fn lane_rate(
    book: &RateBook,
    key: &LaneKey,
    (pixels, unmeasured): (u32, f64),
    seeded: &mut BTreeSet<LaneKey>,
) -> RateModel {
    let repeated = !seeded.insert(key.clone());
    book.get(key, pixels).map_or_else(
        || RateModel::new(unmeasured),
        |rate| {
            if repeated {
                RateModel::staggered(rate)
            } else {
                RateModel::calibrated(rate)
            }
        },
    )
}

/// How loudly the coordinator log says one pool event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Severity {
    Trace,
    Info,
    Warn,
}

/// The log line of one pool event and its severity (a worker's own error text never reaches
/// the viewer, only this log). A lane's last words (`ChunkError`) are a warning: they are
/// the only explanation of a removal that delivered nothing.
pub(super) fn event_line(event: &PoolEvent) -> (Severity, String) {
    match event {
        PoolEvent::LaneFailed {
            lane,
            error,
            returned,
            pause,
            ..
        } => (
            Severity::Info,
            format!(
                "coordinator job: lane {lane} failed ({error}); {} sample(s) returned to the pool, pause {pause:?}",
                returned.samples()
            ),
        ),
        PoolEvent::LaneRetired {
            lane,
            consecutive_failures,
            ..
        } => (
            Severity::Warn,
            format!(
                "coordinator job: lane {lane} retired after {consecutive_failures} failed chunk(s) in a row"
            ),
        ),
        PoolEvent::ChunkError {
            lane,
            range,
            done,
            error,
        } => (
            Severity::Warn,
            format!(
                "coordinator job: lane {lane} chunk [{}, +{}) ended with an error after {done} sample(s) ({error})",
                range.first_sample(),
                range.samples()
            ),
        ),
        PoolEvent::ChunkDeferred {
            lane,
            range,
            frontier,
            total_done,
            deferrals,
        } => (
            Severity::Warn,
            format!(
                "coordinator job: lane {lane} chunk [{}, +{}) deferred {deferrals} time(s) by the parked-bytes budget; frontier {frontier}, {total_done} sample(s) merged or parked",
                range.first_sample(),
                range.samples()
            ),
        ),
        other => (Severity::Trace, format!("coordinator job: {other:?}")),
    }
}

/// Logs the pool's events ([`event_line`]).
fn log_event(event: &PoolEvent) {
    let (severity, line) = event_line(event);
    match severity {
        Severity::Trace => tracing::trace!("{line}"),
        Severity::Info => tracing::info!("{line}"),
        Severity::Warn => tracing::warn!("{line}"),
    }
}
