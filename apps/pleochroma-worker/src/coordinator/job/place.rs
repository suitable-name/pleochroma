//! Where a whole-image job's one picture runs.
//!
//! `place_whole_image` asks `load::decide` which machine should finish the picture first,
//! books it there and returns its lane.

use super::{
    Coordinator, LaneKey, RateBook,
    acquire::{checkout_ranked, eligible, own_lane},
    load::{BookedLane, Decision, LoadBook, MachineView, Ticket, decide},
    producer::Job,
};
use crate::coordinator::{JobLanes, JoinedWorkerLane, Registry, WorkerInfo};
use pleochroma_dispatch::WorkerLane;
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// The plain rule for a whole-image job's lane, used while a speed [`decide`] would weigh is
/// unknown: the fastest idle joined worker the job accepts (`JobLanes::accepts`: its need,
/// less the workers it excluded) and `mine` lets it take (see [`checkout_ranked`]), else --
/// with no such worker idle -- the own lane. `None` when the coordinator has neither right
/// now.
pub(super) fn whole_image_lane(
    coordinator: &Coordinator,
    rates: &Mutex<RateBook>,
    shared: &Arc<JobLanes>,
    mine: &dyn Fn(&WorkerInfo) -> bool,
) -> Option<(LaneKey, Arc<dyn WorkerLane>)> {
    let pixels = shared.need().pixels;
    if let Some(registry) = coordinator.registry.as_ref()
        && let Some(handle) = checkout_ranked(
            registry,
            rates,
            pixels,
            |w| shared.accepts(w) && mine(w),
            1,
            None,
        )
        .into_iter()
        .next()
    {
        let key = LaneKey::for_worker(handle.info());
        let lane = JoinedWorkerLane::new(handle, Arc::clone(registry), Arc::clone(shared));
        return Some((key, Arc::new(lane)));
    }
    let own = own_lane(coordinator, shared.intent())?;
    tracing::debug!(
        "coordinator job: no joined worker is idle; a whole-image job runs on the own lane"
    );
    Some(own)
}

/// The one lane of a whole-image job, booked in the coordinator's load book for the lane's
/// life: where [`decide`] expects the picture to be done first.
///
/// While that is a busy joined computer, the picture is booked there as waiting (for the
/// speed estimate of the pictures behind it) and the choice is made again whenever the
/// registry changes (a connection coming back idle, or a cancel, is such a change). The
/// picture waits in the coordinator's one first-come-first-served queue, the same one the
/// fan-out requests wait in ([`super::waiting`]): it takes only a joined connection that no
/// earlier waiter could take, judged as the connection is checked out
/// ([`super::waiting::Place::may_take`]). It waits as long as it takes. `None` when
/// `cancelled` says so, or when no joined computer can take it any more and there is no own
/// lane.
#[cfg(test)]
pub(super) fn place_whole_image(
    job: &Job,
    cancelled: &dyn Fn() -> bool,
    shared: &Arc<JobLanes>,
) -> Option<(LaneKey, Arc<dyn WorkerLane>)> {
    place_whole_image_of(job, job.range.samples(), cancelled, shared)
}

/// [`place_whole_image`] for a run of `samples` samples: the job's own share, or the
/// viewer's reclaimed tail, whose work is what the load book must expect.
pub(super) fn place_whole_image_of(
    job: &Job,
    samples: u32,
    cancelled: &dyn Fn() -> bool,
    shared: &Arc<JobLanes>,
) -> Option<(LaneKey, Arc<dyn WorkerLane>)> {
    let coordinator = &job.coordinator;
    let load = coordinator.load();
    let need = shared.need();
    let pixels = f64::from(need.pixels);
    let work = pixels * f64::from(samples);
    let mut ticket: Option<Ticket> = None;
    // The picture's place among everything that waits for a connection, kept until it runs.
    let place = coordinator
        .registry
        .as_ref()
        .map(|registry| coordinator.waiting.join(registry, eligible(shared)));
    // Joined connections go in arrival order: one an earlier waiter could take is left to it.
    let mine = |worker: &WorkerInfo| place.as_ref().is_none_or(|place| place.may_take(worker));
    loop {
        // Read before looking: a change after this point ends the wait below at once.
        let seen = coordinator.registry.as_ref().map(|r| r.generation());
        let machines = machine_views(coordinator, shared);
        let decision = {
            let rates = crate::blocks::lock::lock(&job.rates);
            decide(
                &machines,
                coordinator.own().is_some(),
                &rates,
                load,
                work,
                ticket.as_ref().map(Ticket::id),
            )
        };
        let placed = match &decision {
            Decision::Take(key) => take_machine(coordinator, shared, key, &mine),
            Decision::Own => own_lane(coordinator, shared.intent()),
            Decision::FirstIdle => whole_image_lane(coordinator, &job.rates, shared, &mine),
            Decision::Wait(key) => {
                if ticket.as_ref().is_none_or(|booked| booked.key() != key) {
                    tracing::debug!(
                        "coordinator job: a whole-image picture waits for a connection of {key}, \
                         where it is expected to be done first"
                    );
                }
                ticket = Some(book_on(ticket.take(), load, key, work, true));
                None
            }
        };
        if let Some((key, lane)) = placed {
            let ticket = book_on(ticket.take(), load, &key, work, false);
            return Some((key, Arc::new(BookedLane::new(lane, ticket, pixels))));
        }
        if cancelled() {
            return None;
        }
        // Without a registry nothing can change; with one and no computer that can take the
        // picture (and no own lane) nothing will: the request fails instead of waiting.
        let registry = coordinator.registry.as_ref()?;
        if machines.is_empty() && coordinator.own().is_none() {
            return None;
        }
        registry.wait_until_changed(seen.unwrap_or_default());
    }
}

/// The picture's booking on `key`, running or `waiting` for it: `ticket` moved there, or a
/// new booking of `work` pixel-samples.
fn book_on(
    ticket: Option<Ticket>,
    load: &Arc<LoadBook>,
    key: &LaneKey,
    work: f64,
    waiting: bool,
) -> Ticket {
    ticket.map_or_else(
        || LoadBook::book(load, key.clone(), work, waiting),
        |mut ticket| {
            ticket.rebook(key.clone(), waiting);
            ticket
        },
    )
}

/// The joined computers that can take the picture `shared` describes, each with its eligible
/// connections and how many of them are idle.
fn machine_views(coordinator: &Coordinator, shared: &JobLanes) -> Vec<MachineView> {
    let Some(registry) = coordinator.registry.as_ref() else {
        return Vec::new();
    };
    let mut counts: BTreeMap<LaneKey, (usize, usize)> = BTreeMap::new();
    for (info, idle) in registry.workers() {
        if shared.accepts(&info) {
            let (connections, idle_now) = counts.entry(LaneKey::for_worker(&info)).or_default();
            *connections += 1;
            *idle_now += usize::from(idle);
        }
    }
    counts
        .into_iter()
        .map(|(key, (connections, idle))| MachineView {
            key,
            connections,
            idle,
        })
        .collect()
}

/// An idle connection of the joined computer `key` that the job `shared` describes accepts
/// and `mine` lets it take, checked out as a lane of that job.
fn take_machine(
    coordinator: &Coordinator,
    shared: &Arc<JobLanes>,
    key: &LaneKey,
    mine: &dyn Fn(&WorkerInfo) -> bool,
) -> Option<(LaneKey, Arc<dyn WorkerLane>)> {
    let registry = coordinator.registry.as_ref()?;
    let handle = Registry::checkout(registry, |w| {
        shared.accepts(w) && key.is_worker(w) && mine(w)
    })?;
    let lane = JoinedWorkerLane::new(handle, Arc::clone(registry), Arc::clone(shared));
    Some((key.clone(), Arc::new(lane)))
}
