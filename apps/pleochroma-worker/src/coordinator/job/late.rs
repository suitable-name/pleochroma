//! Workers that become available while a job is running.
//!
//! [`LateLanes`], the [`LaneFeed`] that turns each of them into a lane of the running pool, and
//! [`LaneTable`], the per-lane bookkeeping both the producer and the feed keep by pool index.
//!
//! The feed wakes on the registry's change notifications (a worker registering or being
//! dropped) and, at the latest, every [`LaneFeed`] wait -- a connection that merely became
//! idle again after another job produces no notification. Each wake it applies the same
//! rules as the job's start (`producer::acquire_lanes`): the worker must pass the job's
//! [`LaneNeed`](crate::coordinator::LaneNeed) and not be one that refused its HDR map, a
//! `Fastest(n)` job keeps at most `n` live joined lanes, and every added lane is charged
//! the same frame buffers against the memory budget as a lane that started with the job
//! (a lane that does not fit is not added; its worker stays idle for the next job).

use super::{
    LaneKey,
    acquire::{checkout_ranked, yield_check},
    limits::{JobParkedBudget, Reservation, lane_bytes, parked_bytes},
    plan::WorkerPick,
    producer::{ChunkTarget, Job, SinkLane, unmeasured_rate},
    waiting::WaitQueue,
};
use crate::coordinator::{
    JobLanes, JoinedWorkerLane, Registry, WorkerHandle, WorkerInfo, lanes::YieldCheck,
};
use pleochroma_dispatch::{LaneFeed, RateModel, RunOver, WorkerLane};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard, Once},
    time::Duration,
};

/// Every lane of one pool run by pool index: its rate-book key, and for a joined worker's
/// lane the lane itself. Filled by the producer for the lanes the run starts with and by
/// [`LateLanes`] for the ones that join it.
#[derive(Default)]
pub(super) struct LaneTable {
    lanes: Mutex<BTreeMap<usize, LaneKey>>,
    /// The joined-worker lanes, to give their connection back when the pool ends them.
    joined: Mutex<BTreeMap<usize, Arc<JoinedWorkerLane>>>,
}

impl LaneTable {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<usize, LaneKey>> {
        crate::blocks::lock::lock(&self.lanes)
    }

    /// Records the lane the pool knows as `index`.
    pub(super) fn register(&self, index: usize, key: LaneKey) {
        self.lock().insert(index, key);
    }

    /// The rate-book key of pool lane `index`, if it is registered.
    pub(super) fn key_of(&self, index: usize) -> Option<LaneKey> {
        self.lock().get(&index).cloned()
    }

    /// Every lane's pool index and rate-book key, in index order.
    pub(super) fn keys(&self) -> Vec<(usize, LaneKey)> {
        self.lock()
            .iter()
            .map(|(index, key)| (*index, key.clone()))
            .collect()
    }

    /// Remembers that pool lane `index` is the joined-worker lane `lane`.
    pub(super) fn keep_joined(&self, index: usize, lane: Arc<JoinedWorkerLane>) {
        crate::blocks::lock::lock(&self.joined).insert(index, lane);
    }

    /// The pool ended lane `index`: a joined lane gives its connection back to the registry
    /// now, not when the run returns. Returns whether a connection went back.
    pub(super) fn release_connection(&self, index: usize) -> bool {
        let lane = crate::blocks::lock::lock(&self.joined).remove(&index);
        lane.is_some_and(|lane| lane.release())
    }

    /// The run is over: the table lets go of every joined lane it still holds, so that a
    /// lane (and the buffers it owns) goes with the pool.
    pub(super) fn forget_joined(&self) {
        let lanes = std::mem::take(&mut *crate::blocks::lock::lock(&self.joined));
        drop(lanes);
    }

    /// Frees the frame buffers lane `index` owns itself, if it is a joined lane: for an
    /// ended lane, before its reservation goes back.
    pub(super) fn free_buffers(&self, index: usize) {
        let lane = crate::blocks::lock::lock(&self.joined).get(&index).cloned();
        if let Some(lane) = lane {
            lane.free_buffers();
        }
    }

    /// The pool did not start lane `index` the feed offered: its key is forgotten (it never
    /// ran, so it has no rate to store and counts in no mean) and its connection goes back
    /// now. Returns whether a connection went back.
    pub(super) fn decline(&self, index: usize) -> bool {
        self.lock().remove(&index);
        self.release_connection(index)
    }
}

/// What a late lane holds while it runs: its frame buffers and one frame of the job's
/// parked-chunk allowance, both given up when the lane ends. The budget bytes behind the
/// allowance frame stay with the [`JobParkedBudget`] while parked chunks need them.
pub(super) struct LateFrames<'a> {
    _reservation: Reservation<'a>,
    parked: Arc<JobParkedBudget>,
    allowance: u64,
}

impl<'a> LateFrames<'a> {
    /// The frames of a lane the job started with: its own reservation, no allowance of the
    /// parked budget (the job's own is held for the run), given back when the pool ends
    /// the lane.
    pub(super) const fn started(
        reservation: Reservation<'a>,
        parked: Arc<JobParkedBudget>,
    ) -> Self {
        Self {
            _reservation: reservation,
            parked,
            allowance: 0,
        }
    }
}

impl Drop for LateFrames<'_> {
    fn drop(&mut self) {
        self.parked.leave(self.allowance);
    }
}

/// The joined lanes of a run that count against its `Fastest(n)` slots, by pool index,
/// each with what it holds (`guard`: the frame buffers a late lane was charged, none for
/// a lane that started with the job, whose reservation the producer holds).
///
/// A lane stays here until the pool says it has ended ([`Self::release`], on its
/// `LaneRemoved`, `LaneRetired`, `LaneYielded` or `LaneFinished` event), never because [`WorkerLane::lost`] reads true:
/// the pool keeps a lane that is the last one running, and a joined lane that checks out
/// a replacement worker by itself recovers, so a lost lane may still render. Releasing
/// its memory and slot early would let it render with its frames uncharged, and the job
/// run more than `n` joined lanes.
pub(super) struct HeldLanes<G> {
    entries: Vec<(usize, G)>,
}

impl<G> HeldLanes<G> {
    /// The lanes the pool started with.
    pub(super) fn started(lanes: impl IntoIterator<Item = (usize, G)>) -> Self {
        Self {
            entries: lanes.into_iter().collect(),
        }
    }

    /// How many lanes are held.
    pub(super) const fn count(&self) -> usize {
        self.entries.len()
    }

    /// How many more lanes a job with `workers` may add: what is left of its `Fastest(n)`
    /// slots, or no limit for any other pick.
    pub(super) const fn room(&self, workers: WorkerPick) -> usize {
        if let WorkerPick::Fastest(n) = workers {
            (n as usize).saturating_sub(self.count())
        } else {
            usize::MAX
        }
    }

    /// Holds lane `index` with `guard`.
    pub(super) fn add(&mut self, index: usize, guard: G) {
        self.entries.push((index, guard));
    }

    /// The lane `index` has ended: its slot is free again and its guard is handed back
    /// for the caller to drop (outside any lock). `None` for a lane not held, or already
    /// released: a lane's end releases it exactly once.
    pub(super) fn release(&mut self, index: usize) -> Option<G> {
        let at = self.entries.iter().position(|(held, _)| *held == index)?;
        Some(self.entries.swap_remove(at).1)
    }
}

/// Checks a worker out with `pick`, and only when there is one reserves what its lane
/// needs with `reserve`: the budget is never charged for a lane nobody could run
/// (the feed looks every wake). When the reservation fails the worker goes back
/// (`pick`'s handle is dropped) and `None` is returned.
fn reserve_after_pick<H, R>(
    pick: impl FnOnce() -> Option<H>,
    reserve: impl FnOnce() -> Option<R>,
) -> Option<(H, R)> {
    let handle = pick()?;
    let reservation = reserve()?;
    Some((handle, reservation))
}

/// The [`LaneFeed`] of one job's pool; see the module doc.
pub(super) struct LateLanes<'a> {
    registry: &'a Arc<Registry>,
    shared: &'a Arc<JobLanes>,
    table: &'a LaneTable,
    budget: &'a super::limits::MemoryBudget,
    rates: &'a Mutex<super::RateBook>,
    pin: Option<&'a super::InteractivePin>,
    workers: WorkerPick,
    size: (u32, u32),
    /// The requests waiting for a worker: their turn comes before a late lane's.
    queue: &'a WaitQueue,
    /// What every late lane asks between chunks: does a waiting request want my worker.
    yield_check: YieldCheck,
    /// The job's parked-chunk allowance; each late lane adds one frame to it.
    parked: Arc<JobParkedBudget>,
    /// The registry's change counter as the feed last saw it.
    seen: Mutex<u64>,
    /// Counts this feed as open in the registry until the feed is dropped.
    _open: crate::coordinator::registry::LateFeedGuard,
    /// Registers the wake with the run's `RunOver` on the first `next`.
    armed: Once,
    /// Where each merged chunk of a late lane goes.
    target: Arc<dyn ChunkTarget>,
    held: Mutex<HeldLanes<Option<LateFrames<'a>>>>,
}

impl<'a> LateLanes<'a> {
    /// The feed for `job`'s pool, or `None` when the job cannot take late workers: a
    /// whole-image job (one lane by design), one that takes no joined workers, or a
    /// coordinator without a registry. `joined` are the pool indices of the joined-worker
    /// lanes the pool started with: a feed takes them over, without a feed they stay with
    /// the caller, which holds them until the pool is gone. Late lanes forward their merged
    /// chunks to `target`, and each adds a frame to the `parked` allowance of the job.
    ///
    /// The feed holds no registry subscription: it reads the registry's change counter, so
    /// a job leaves nothing behind in the registry when it ends.
    pub(super) fn for_job(
        job: &'a Job,
        shared: &'a Arc<JobLanes>,
        table: &'a LaneTable,
        joined: &mut Vec<(usize, LateFrames<'a>)>,
        (target, parked): (Arc<dyn ChunkTarget>, Arc<JobParkedBudget>),
    ) -> Option<Self> {
        if job.plan.whole_image || job.plan.workers == WorkerPick::None {
            return None;
        }
        let registry = job.coordinator.registry.as_ref()?;
        Some(Self {
            registry,
            shared,
            table,
            budget: job.coordinator.budget(),
            rates: &job.rates,
            pin: job.coordinator.interactive_pin(),
            workers: job.plan.workers,
            size: (job.scene.width, job.scene.height),
            queue: &job.coordinator.waiting,
            yield_check: yield_check(&job.coordinator),
            parked,
            seen: Mutex::new(registry.generation()),
            _open: registry.open_late_feed(),
            armed: Once::new(),
            target,
            held: Mutex::new(HeldLanes::started(
                std::mem::take(joined)
                    .into_iter()
                    .map(|(index, frames)| (index, Some(frames))),
            )),
        })
    }

    /// The pool reported lane `index` as ended (`LaneRemoved`, `LaneRetired`, `LaneYielded`
    /// or `LaneFinished`): its slot and, for a late lane, its frame reservation are free
    /// again, exactly once.
    pub(super) fn lane_ended(&self, index: usize) {
        let released = crate::blocks::lock::lock(&self.held).release(index);
        // The reservation goes back to the budget outside the lock.
        drop(released);
    }

    /// Blocks up to `wait` for a registry change (a worker registering or leaving, a
    /// connection coming back idle, the run ending). A change since the last look returns
    /// at once, so none is missed between two looks.
    fn wait_for_change(&self, wait: Duration) {
        let mut seen = crate::blocks::lock::lock(&self.seen);
        *seen = self.registry.wait_changed(*seen, wait);
    }

    /// Checks one idle eligible worker out, with the frame buffers of the lane it will
    /// become and its frame of the parked allowance; `None` when there is no such worker or
    /// the memory budget has no room. A worker a waiting request could use is left to it.
    pub(super) fn take_one(&self) -> Option<(WorkerHandle, LateFrames<'a>)> {
        let (width, height) = self.size;
        let allowance = parked_bytes(width, height, 0);
        let accepts = |w: &WorkerInfo| self.shared.accepts(w) && !self.queue.wants(w);
        let (handle, (reservation, credit)) = reserve_after_pick(
            || {
                if matches!(self.workers, WorkerPick::Fastest(_)) {
                    checkout_ranked(
                        self.registry,
                        self.rates,
                        width * height,
                        accepts,
                        1,
                        self.pin,
                    )
                    .into_iter()
                    .next()
                } else {
                    Registry::checkout(self.registry, accepts)
                }
            },
            || {
                let mut frames = self
                    .budget
                    .try_reserve(lane_bytes(width, height, 1).saturating_add(allowance))
                    .ok()?;
                let credit = frames.detach(allowance)?;
                Some((frames, credit))
            },
        )?;
        self.parked.join(credit);
        Some((
            handle,
            LateFrames {
                _reservation: reservation,
                parked: Arc::clone(&self.parked),
                allowance,
            },
        ))
    }

    /// The rate a late lane starts from: half a chunk out of phase when the book knows
    /// its worker (the pool's tail-aware sizing does the rest), else uncalibrated at the
    /// mean of the job's lanes that the book knows.
    fn start_rate(&self, key: &LaneKey) -> RateModel {
        let (width, height) = self.size;
        let book = crate::blocks::lock::lock(self.rates);
        book.get(key, width * height).map_or_else(
            || {
                let others = self.table.keys();
                RateModel::new(unmeasured_rate(
                    &book,
                    others.iter().map(|(_, key)| key),
                    width * height,
                ))
            },
            RateModel::staggered,
        )
    }
}

impl LaneFeed for LateLanes<'_> {
    fn next(
        &self,
        first_index: usize,
        wait: Duration,
        over: &RunOver,
    ) -> Vec<(Arc<dyn WorkerLane>, RateModel)> {
        // The end of the run wakes the wait below, so the pool does not sit out a whole
        // `wait` after its last lane finished.
        self.armed.call_once(|| {
            let registry = Arc::clone(self.registry);
            over.notify_on_over(move || registry.wake());
        });
        self.wait_for_change(wait);
        if over.is_over() {
            return Vec::new();
        }
        let mut held = crate::blocks::lock::lock(&self.held);
        // The slots and memory of lanes the pool has ended were released by
        // `lane_ended`; a lane that merely reports `lost` may recover and still counts.
        let room = held.room(self.workers);
        let mut late: Vec<(Arc<dyn WorkerLane>, RateModel)> = Vec::new();
        while late.len() < room {
            let Some((handle, frames)) = self.take_one() else {
                break;
            };
            let key = LaneKey::for_worker(handle.info());
            tracing::info!(
                "coordinator job: worker #{} became available; it joins the running job",
                handle.info().worker_id
            );
            let joined = Arc::new(
                JoinedWorkerLane::new(handle, Arc::clone(self.registry), Arc::clone(self.shared))
                    .with_yield_check(self.yield_check.clone()),
            );
            let inner: Arc<dyn WorkerLane> = Arc::clone(&joined) as Arc<dyn WorkerLane>;
            let rate = self.start_rate(&key);
            let index = first_index + late.len();
            self.table.register(index, key);
            self.table.keep_joined(index, joined);
            let sink = SinkLane {
                inner,
                target: Arc::clone(&self.target),
            };
            held.add(index, Some(frames));
            late.push((Arc::new(sink), rate));
        }
        drop(held);
        late
    }

    /// The pool dropped the lane it was offered as `index` (the run was over, or every
    /// sample was claimed while the feed looked): the slot, the frames and the connection
    /// the lane was given in [`Self::next`] go back at once, as if it had ended.
    fn declined(&self, index: usize) {
        self.lane_ended(index);
        self.table.decline(index);
    }
}

#[cfg(test)]
mod tests {
    use super::{super::producer::ended_lane, *};
    use pleochroma_dispatch::{PoolEvent, SampleRange};
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    /// Stands for a late lane's frame reservation: counts how often it is released.
    struct Frames<'a>(&'a AtomicU32);

    impl Drop for Frames<'_> {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// A lane stays held (its slot and its frames) however often the feed looks
    /// again, whatever [`WorkerLane::lost`] says in between; the pool's end event of the
    /// lane releases it exactly once. So a lane that recovers renders with its frames
    /// charged, and a `Fastest(1)` job never runs a second joined lane beside it. Dropping
    /// the lane on `lost()` would open a second slot.
    #[test]
    fn a_held_lane_keeps_its_slot_and_frames_until_the_pool_ends_it() {
        let released = AtomicU32::new(0);
        let mut held = HeldLanes::started([(0, None)]);
        held.add(1, Some(Frames(&released)));
        let one = WorkerPick::Fastest(1);
        let three = WorkerPick::Fastest(3);
        for _ in 0..3 {
            assert_eq!(held.room(one), 0, "no slot for a second lane");
            assert_eq!(held.room(three), 1);
        }
        assert_eq!(released.load(Ordering::Relaxed), 0, "frames stay charged");
        assert!(held.release(1).is_some(), "its end event releases it");
        assert_eq!(released.load(Ordering::Relaxed), 1);
        assert!(held.release(1).is_none(), "released exactly once");
        assert_eq!(released.load(Ordering::Relaxed), 1);
        assert_eq!(held.room(three), 2);
        assert_eq!(held.count(), 1, "the started lane still holds its slot");
    }

    /// One event of every `PoolEvent` variant for lane `lane`.
    fn every_event(lane: usize) -> Vec<PoolEvent> {
        let Some(range) = SampleRange::new(0, 4) else {
            panic!("a four-sample range is valid");
        };
        vec![
            PoolEvent::LaneStarted { lane },
            PoolEvent::ChunkMerged {
                lane,
                range,
                done: 4,
                total_done: 4,
                target: 8,
            },
            PoolEvent::ChunkDeferred {
                lane,
                range,
                frontier: 0,
                total_done: 0,
                deferrals: 1,
            },
            PoolEvent::ChunkError {
                lane,
                range,
                done: 4,
                error: String::from("broken"),
            },
            PoolEvent::LaneFailed {
                lane,
                error: String::from("broken"),
                returned: range,
                consecutive_failures: 1,
                pause: None,
            },
            PoolEvent::LaneRetired {
                lane,
                consecutive_failures: 3,
                chunks: 0,
                samples: 0,
            },
            PoolEvent::LaneRemoved {
                lane,
                chunks: 0,
                samples: 0,
            },
            PoolEvent::LaneYielded {
                lane,
                chunks: 0,
                samples: 0,
            },
            PoolEvent::LaneFinished {
                lane,
                chunks: 0,
                samples: 0,
            },
        ]
    }

    /// Wiring: of the pool's events only the four ending ones (`LaneRemoved`,
    /// `LaneRetired`, `LaneYielded`, `LaneFinished`) name a lane the producer releases; the
    /// old producer also released on the lane's own `lost()`, which no event maps to, and a
    /// mapping that released on a failure or chunk error would fail here.
    #[test]
    fn only_the_four_ending_events_end_a_lane() {
        for event in every_event(7) {
            let ends = matches!(
                event,
                PoolEvent::LaneRemoved { .. }
                    | PoolEvent::LaneRetired { .. }
                    | PoolEvent::LaneYielded { .. }
                    | PoolEvent::LaneFinished { .. }
            );
            assert_eq!(
                ended_lane(&event),
                ends.then_some(7),
                "wrong mapping for {event:?}"
            );
        }
    }

    /// The pool's events of one lane, fed through [`ended_lane`] into
    /// [`HeldLanes::release`] as the producer does, keep the lane's frames through its
    /// failures and release them once at its end, however many ending events follow.
    #[test]
    fn failures_keep_the_frames_and_the_end_releases_them_once() {
        let released = AtomicU32::new(0);
        let mut held = HeldLanes::started([(0, None)]);
        held.add(1, Some(Frames(&released)));
        let mut seen = Vec::new();
        let picks: [fn(&PoolEvent) -> bool; 5] = [
            |e| matches!(e, PoolEvent::LaneFailed { .. }),
            |e| matches!(e, PoolEvent::ChunkError { .. }),
            |e| matches!(e, PoolEvent::LaneRetired { .. }),
            |e| matches!(e, PoolEvent::LaneRemoved { .. }),
            |e| matches!(e, PoolEvent::LaneFinished { .. }),
        ];
        for pick in picks {
            for event in every_event(1).iter().filter(|event| pick(event)) {
                if let Some(lane) = ended_lane(event) {
                    drop(held.release(lane));
                }
            }
            seen.push(released.load(Ordering::Relaxed));
        }
        assert_eq!(seen, [0, 0, 1, 1, 1]);
        assert_eq!(held.count(), 1, "the started lane still holds its slot");
    }

    /// Whether the lane reports itself lost (flag `lost`, as `WorkerLane::lost`
    /// would) has no input into what is held: the slot and frames stay through any number
    /// of feed looks and are released only by the lane's ending event. A lost
    /// flag alone does not drop the lane.
    #[test]
    fn a_lost_lane_keeps_its_reservation_until_the_pool_ends_it() {
        let released = AtomicU32::new(0);
        let lost = AtomicBool::new(false);
        let mut held = HeldLanes::started([]);
        held.add(0, Some(Frames(&released)));
        lost.store(true, Ordering::Relaxed);
        for _ in 0..3 {
            assert!(lost.load(Ordering::Relaxed));
            assert_eq!(held.room(WorkerPick::Fastest(1)), 0, "slot still taken");
            assert_eq!(released.load(Ordering::Relaxed), 0, "frames still charged");
        }
        for event in every_event(0) {
            if let Some(lane) = ended_lane(&event) {
                drop(held.release(lane));
            }
        }
        assert_eq!(released.load(Ordering::Relaxed), 1, "released exactly once");
        assert_eq!(held.room(WorkerPick::Fastest(1)), 1);
    }

    /// With nobody to check out, nothing is reserved (reserving first would
    /// release again on every wake of every running job); with a worker but no room,
    /// the worker is handed back, not kept; with both, the worker comes with its frames.
    #[test]
    fn a_late_lane_reserves_only_for_a_worker_it_checked_out() {
        let reserved = AtomicU32::new(0);
        let reserve = || {
            reserved.fetch_add(1, Ordering::Relaxed);
            Some("frames")
        };
        assert!(reserve_after_pick(|| None::<u8>, reserve).is_none());
        assert_eq!(
            reserved.load(Ordering::Relaxed),
            0,
            "nobody idle: no charge"
        );
        let released = AtomicU32::new(0);
        let worker = || Some(Frames(&released));
        assert!(reserve_after_pick(worker, || None::<u8>).is_none());
        assert_eq!(released.load(Ordering::Relaxed), 1, "the worker went back");
        let (_, frames) = reserve_after_pick(|| Some(1_u8), reserve).expect("both are there");
        assert_eq!((frames, reserved.load(Ordering::Relaxed)), ("frames", 1));
    }

    /// The frames of the lanes a job started with are one reservation per lane. A
    /// lane that ends gives back exactly its own, so a replacement lane (a worker that
    /// reconnected) fits in a budget that was full with the lanes before; one reservation
    /// for all of them, held until the run ended, would refuse the replacement.
    #[test]
    fn an_ended_started_lane_frees_its_own_frames_for_a_replacement() {
        use super::super::limits::{LaneFrames, MemoryBudget};
        let size = (100, 100);
        let one = lane_bytes(size.0, size.1, 1);
        let total = lane_bytes(size.0, size.1, 3) + parked_bytes(size.0, size.1, 3);
        let budget = MemoryBudget::new(total);
        let LaneFrames { lanes, parked } =
            LaneFrames::charge(&budget, size, 3).expect("three lanes fit");
        assert_eq!(budget.in_use(), total);
        assert_eq!(lanes.len(), 3, "one reservation per lane");
        assert!(budget.try_reserve(one).is_err(), "the budget is full");
        let mut held = HeldLanes::started(
            lanes
                .into_iter()
                .enumerate()
                .map(|(index, frames)| (index, Some(frames))),
        );
        drop(held.release(1));
        assert_eq!(
            budget.in_use(),
            total - one,
            "exactly the ended lane's frames"
        );
        let replacement = budget.try_reserve(one).expect("the replacement fits");
        drop((replacement, held, parked));
        assert_eq!(budget.in_use(), 0);
    }

    /// The lane the feed adds follows the job's pick: of two idle computers a
    /// `Fastest(1)` job takes the faster one, not the first registered, and the interactive pin
    /// overrides that order. Fails when the feed checks out any idle worker.
    #[test]
    fn a_late_lane_follows_the_fastest_pick_and_the_interactive_pin() {
        use super::super::{
            tests::label_key,
            waiting_tests::{feed_over, job_over, plain},
        };
        use crate::coordinator::{
            Coordinator, LaneTimeouts, LivenessConfig, Registry, lanes::fixtures::insert_worker,
        };

        let registry = Registry::new(LivenessConfig::default());
        let _slow = insert_worker(&registry, Some("slow"));
        let _fast = insert_worker(&registry, Some("fast"));
        let shared = Arc::new(JobLanes::new(plain(), None, LaneTimeouts::default()));
        let table = LaneTable::default();
        let parked = Arc::new(JobParkedBudget::new(0));
        let mut job = job_over(&registry);
        job.plan.workers = WorkerPick::Fastest(1);
        let pixels = job.scene.width * job.scene.height;
        {
            let mut rates = crate::blocks::lock::lock(&job.rates);
            rates.set(label_key("slow"), pixels, 1.0);
            rates.set(label_key("fast"), pixels, 100.0);
        }
        let taken = |job: &Job| {
            let (handle, _frames) = feed_over(job, (&shared, &table), &parked)
                .take_one()
                .expect("a worker and room");
            handle.info().label.clone()
        };
        assert_eq!(taken(&job).as_deref(), Some("fast"));
        job.coordinator = Arc::new(
            Coordinator::new(Some(Arc::clone(&registry)), None, 0, 1 << 30)
                .with_interactive_pin(Some("slow".to_string())),
        );
        assert_eq!(taken(&job).as_deref(), Some("slow"), "the pinned one");
    }

    /// Only `Fastest(n)` limits the lanes of a job.
    #[test]
    fn only_a_fastest_pick_limits_the_held_lanes() {
        let held: HeldLanes<()> = HeldLanes::started([(0, ()), (1, ())]);
        assert_eq!(held.room(WorkerPick::All), usize::MAX);
        assert_eq!(held.room(WorkerPick::Fastest(2)), 0);
        assert_eq!(held.room(WorkerPick::Fastest(3)), 1);
        assert_eq!(held.room(WorkerPick::None), usize::MAX);
    }
}
