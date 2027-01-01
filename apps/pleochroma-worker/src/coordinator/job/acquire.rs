//! Taking a job's lanes: the own lane, and joined workers checked out of the registry.
//!
//! [`acquire_lanes`] hands the producer the lanes it starts its pool with. A job that has no
//! lane of its own waits for a worker in the coordinator's first-come-first-served queue
//! ([`super::waiting`]); the workers it takes are ranked fastest first ([`checkout_ranked`]).

use super::{
    Coordinator, LaneKey, OwnLaneSetup, RateBook,
    place::place_whole_image_of,
    plan::{InteractivePin, WorkerPick, rank_fastest},
    producer::Job,
    waiting::{Eligible, Waited, wait_for_workers},
};
use crate::coordinator::{
    JobLanes, JoinedWorkerLane, LaneNeed, OwnLane, Registry, WorkerHandle, WorkerInfo,
    lanes::YieldCheck,
};
use pleochroma_dispatch::WorkerLane;
use pleochroma_net::messages::RequestIntent;
use std::sync::{Arc, Mutex};

/// One lane [`acquire_lanes`] checked out: its rate-book key, the lane the pool runs and,
/// for a joined worker's lane, the lane itself so the run can give its connection back when
/// the pool ends it.
pub(super) struct TakenLane {
    pub(super) key: LaneKey,
    pub(super) lane: Arc<dyn WorkerLane>,
    pub(super) joined: Option<Arc<JoinedWorkerLane>>,
}

impl TakenLane {
    /// A lane that holds no joined connection (the own lane, a whole-image placement).
    fn plain((key, lane): (LaneKey, Arc<dyn WorkerLane>)) -> Self {
        Self {
            key,
            lane,
            joined: None,
        }
    }

    /// A lane over the checked-out `handle`.
    fn joined(
        handle: WorkerHandle,
        registry: &Arc<Registry>,
        shared: &Arc<JobLanes>,
        coordinator: &Arc<Coordinator>,
    ) -> Self {
        let key = LaneKey::for_worker(handle.info());
        let joined = Arc::new(
            JoinedWorkerLane::new(handle, Arc::clone(registry), Arc::clone(shared))
                .with_yield_check(yield_check(coordinator)),
        );
        Self {
            key,
            lane: Arc::clone(&joined) as Arc<dyn WorkerLane>,
            joined: Some(joined),
        }
    }
}

/// What a joined lane asks between two chunks: whether a request that waits in the
/// coordinator's queue could use its worker. When it can, and the job keeps another lane, the
/// lane gives its connection up at the chunk end (`WorkerLane::should_yield`).
pub(super) fn yield_check(coordinator: &Arc<Coordinator>) -> YieldCheck {
    let coordinator = Arc::clone(coordinator);
    Arc::new(move |info: &WorkerInfo| coordinator.waiting.wants(info))
}

/// The lanes [`acquire_lanes`] checked out.
pub(super) type LaneSet = Vec<TakenLane>;

/// The coordinator's own lane (`serve --render`), if it has one now.
///
/// It traces with the job's `intent` (the viewer request's), so its Stone Shadow has the
/// quality the job's joined workers and the viewer's local half use. The lane is made from the
/// own lane's setting at this moment: a job that already holds its lanes keeps them, and a job
/// that takes its lanes after a switch sees the switch (the lane gone, or its new engines and
/// thread count).
pub(super) fn own_lane(
    coordinator: &Coordinator,
    intent: RequestIntent,
) -> Option<(LaneKey, Arc<dyn WorkerLane>)> {
    let lane = own_lane_of(&coordinator.own()?, intent);
    Some((LaneKey::Own, Arc::new(lane)))
}

/// The own lane over `own`, tracing for a request of `intent`.
pub(super) fn own_lane_of(own: &OwnLaneSetup, intent: RequestIntent) -> OwnLane {
    OwnLane::new(Arc::clone(&own.gpu), own.threads, own.compute_mode).with_intent(intent)
}

/// What a request over `shared` could take while it waits in the coordinator's queue: a
/// worker the job accepts now, its need less the workers the job excluded.
pub(super) fn eligible(shared: &Arc<JobLanes>) -> Eligible {
    let shared = Arc::clone(shared);
    Arc::new(move |worker: &WorkerInfo| shared.accepts(worker))
}

/// The state every joined lane of `job` shares: what a worker must accept, the held HDR
/// map and the workers that refused it.
pub(super) fn job_lanes(job: &Job) -> Arc<JobLanes> {
    let need = LaneNeed {
        pixels: super::producer::scene_pixels(&job.scene),
        hdr: job.scene.hdr().is_some(),
    };
    Arc::new(
        JobLanes::new(need, job.asset.clone(), job.coordinator.job_config().lane)
            .with_intent(job.intent),
    )
}

/// The job's lanes: the own lane (if planned) and the planned joined workers, checked
/// out now. A whole-image job takes exactly one ([`place_whole_image_of`]). Every joined
/// worker taken passes the job's own test (`JobLanes::accepts`): its need, less the
/// workers it excluded.
///
/// A job with an own lane starts on it and takes the idle workers there are, except ones a
/// waiting request is owed. A job without one waits for its turn in the coordinator's
/// first-come-first-served queue ([`wait_for_workers`]) for as long as it takes: it ends
/// empty-handed only when `cancelled` says so or no joined worker can take it any more.
pub(super) fn acquire_lanes(
    job: &Job,
    cancelled: &dyn Fn() -> bool,
    shared: &Arc<JobLanes>,
) -> LaneSet {
    acquire_lanes_of(job, job.range.samples(), cancelled, shared)
}

/// [`acquire_lanes`] for a run of `samples` samples (the job's share, or the reclaimed
/// viewer tail).
pub(super) fn acquire_lanes_of(
    job: &Job,
    samples: u32,
    cancelled: &dyn Fn() -> bool,
    shared: &Arc<JobLanes>,
) -> LaneSet {
    if job.plan.whole_image {
        return place_whole_image_of(job, samples, cancelled, shared)
            .map(TakenLane::plain)
            .into_iter()
            .collect();
    }
    let need = shared.need();
    let mut lanes: LaneSet = Vec::new();
    if job.plan.own {
        lanes.extend(own_lane(&job.coordinator, shared.intent()).map(TakenLane::plain));
    }
    let Some(registry) = job.coordinator.registry.as_ref() else {
        return lanes;
    };
    if job.plan.workers == WorkerPick::None {
        return lanes;
    }
    let queue = &job.coordinator.waiting;
    let joined = |taken: Vec<WorkerHandle>| {
        taken
            .into_iter()
            .map(|handle| TakenLane::joined(handle, registry, shared, &job.coordinator))
            .collect::<Vec<_>>()
    };
    // Only workers the job accepts now: a reclaim shares the run's state, so a worker that
    // refused the job's HDR map is not asked again.
    if !lanes.is_empty() {
        let taken = take_workers(job, registry, need, |w| {
            shared.accepts(w) && !queue.wants(w)
        });
        lanes.extend(joined(taken));
        return lanes;
    }
    let waited = wait_for_workers(queue, registry, &eligible(shared), cancelled, |mine| {
        let taken = take_workers(job, registry, need, mine);
        (!taken.is_empty()).then_some(taken)
    });
    if let Waited::Got(taken) = waited {
        lanes.extend(joined(taken));
    }
    lanes
}

/// Checks out the idle workers `accepts` passes that the job's pick takes right now:
/// every one (`All`), up to `n` fastest first (`Fastest`), none otherwise.
fn take_workers(
    job: &Job,
    registry: &Arc<Registry>,
    need: LaneNeed,
    accepts: impl Fn(&WorkerInfo) -> bool,
) -> Vec<WorkerHandle> {
    match job.plan.workers {
        WorkerPick::None => Vec::new(),
        WorkerPick::All => std::iter::from_fn(|| Registry::checkout(registry, &accepts)).collect(),
        WorkerPick::Fastest(n) => checkout_ranked(
            registry,
            &job.rates,
            need.pixels,
            &accepts,
            n,
            job.coordinator.interactive_pin.as_ref(),
        ),
    }
}

/// Checks out up to `n` idle workers `accepts` passes, fastest first for an image of
/// `pixels` pixels (see [`rank_fastest`]) -- with `pin`, the pinned worker first when one of
/// its connections is idle and passes, else the plain fastest-first pick (see
/// [`InteractivePin::apply`]). Does nothing (and does not touch the pin) while no worker is
/// idle.
pub(super) fn checkout_ranked(
    registry: &Arc<Registry>,
    rates: &Mutex<RateBook>,
    pixels: u32,
    accepts: impl Fn(&WorkerInfo) -> bool,
    n: u32,
    pin: Option<&InteractivePin>,
) -> Vec<WorkerHandle> {
    let mut idle: Vec<WorkerInfo> = registry
        .workers()
        .into_iter()
        .filter(|(w, idle)| *idle && accepts(w))
        .map(|(w, _)| w)
        .collect();
    if idle.is_empty() {
        return Vec::new();
    }
    rank_fastest(&mut idle, &crate::blocks::lock::lock(rates), pixels);
    if let Some(pin) = pin {
        pin.apply(&mut idle);
    }
    idle.iter()
        .filter_map(|w| Registry::checkout(registry, |c| c.worker_id == w.worker_id))
        .take(n as usize)
        .collect()
}
