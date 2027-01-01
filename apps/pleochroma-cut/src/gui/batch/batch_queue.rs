//! A shared work queue that lets LOCAL lanes and several REMOTE dispatchers process the
//! same catalogue-wide batch (`gui::batch::preview`, `gui::batch::tilt`) CONCURRENTLY,
//! each claiming the next unclaimed item as soon as it is free -- the mechanism behind
//! `settings::model::LiveComputeTarget::Both`.
//!
//! A lane claims one item, or the items that belong together: both views of a design
//! ([`WorkQueue::next_local_design`]) or one remote request
//! ([`WorkQueue::claim_shared_batch`]). An item is never split: a preview is one render,
//! and a tilt-curve set needs all four sweeps. [`WorkQueue::claim_shared`] needs no
//! throughput measurement to balance the lanes -- whichever finishes its current claim first
//! simply claims the next, so a faster host naturally does more work and a slower one
//! never blocks the other. Several remote dispatchers claim from it at once (see
//! [`remote_lane_count`]) so a remote that renders a picture faster than one request's
//! round trip is never left waiting on a single claim.
//!
//! A remote failure is requeued for LOCAL only, via [`WorkQueue::return_to_local`],
//! never back to the shared pool: an item failing for a persistent reason (e.g. a
//! missing worker capability) would otherwise have the remote lane spin forever
//! re-failing it. This guarantees such an item is retried at most once, by the lane
//! that hasn't already shown it can't do it. A design the coordinator was merely too busy for
//! goes back to the front of the shared pool instead, because nothing was wrong with it.
//!
//! A local lane must not exit just because both piles are momentarily empty: a remote
//! dispatcher may still be mid-item and hand a design back, and a view that is on the graphics
//! card or on its way to the disk may still come back to the retry pile. Each of them holds a
//! [`MayReturn`] of the queue for as long as it can hand something back.
//! [`WorkQueue::next_local`] and [`WorkQueue::next_local_design`] wait while such a guard
//! lives, and are woken by a returned item and by the drop of the last guard.
//!
//! Both piles and the count of guards stand behind one lock, so an item handed back before a
//! guard drops is always seen. Cancel wakes parked lanes even when a dispatcher still holds a
//! guard.

use crate::settings::{LiveComputeTarget, model::clamp_remote_batch_lanes};
use std::{
    collections::VecDeque,
    sync::{
        Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// How many LOCAL lanes to run concurrently: one less than available parallelism,
/// floored at `1`, reserving a core for the UI thread and the `Mutex<Database>`
/// queries every lane makes (the live viewport's own tracing is separately paused for
/// the batch's duration via `RenderContext::export_active`).
#[must_use]
pub fn local_lane_count() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .saturating_sub(1)
        .max(1)
}

/// How many lanes of at most `cap` a batch of `work_items` pieces of work starts: never more than
/// there is work, never fewer than one. A lane with nothing to claim only holds a thread, and
/// its share of the cores away from the lanes that have work.
fn lanes_for_work(cap: usize, work_items: usize) -> usize {
    cap.min(work_items).max(1)
}

/// The lanes one side of a batch may run (`cap`) and the pieces of work its lanes claim (`work`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pool {
    /// The most lanes this side runs.
    pub cap: usize,
    /// The pieces of work its lanes claim.
    pub work: usize,
}

/// The local lanes and the remote dispatchers of a batch: each side is capped by its own limit and
/// by the work it can claim, and a side the plan does not run has none.
#[must_use]
pub fn lane_totals(plan: LanePlan, local: Pool, remote: Pool) -> (u32, u32) {
    let side = |runs: bool, pool: Pool| {
        if runs {
            u32::try_from(lanes_for_work(pool.cap, pool.work)).unwrap_or(u32::MAX)
        } else {
            0
        }
    };
    (side(plan.run_local, local), side(plan.run_remote, remote))
}

/// The threads one local lane may use inside a design on a machine of `cores`, with `lanes` local
/// lanes running: the cores shared out, at least one each, so a lone design uses every core and
/// lanes times threads never exceeds them.
#[must_use]
pub fn inner_threads_for(cores: usize, lanes: usize) -> usize {
    (cores / lanes.max(1)).max(1)
}

/// How many REMOTE dispatchers a batch runs at once: the `remote_batch_lanes` setting
/// (`AppSettings::remote_batch_lanes`), limited to `1..=32`. Each dispatcher keeps one
/// whole picture (or design) in flight on the remote, so this is how many are on the
/// remote at a time. Unlike [`local_lane_count`] it has nothing to do with this
/// machine's cores: the work happens elsewhere, and a dispatcher only waits.
#[must_use]
pub fn remote_lane_count(setting: u32) -> usize {
    clamp_remote_batch_lanes(setting) as usize
}

mod retirement;
pub use retirement::BatchHandle;
pub(super) use retirement::BatchStop;

/// See this module's doc comment. `T` is a small, `Send`-able description of one unit
/// of work -- never the rendered/computed result, which each lane produces and
/// persists on its own.
pub struct WorkQueue<T> {
    /// Both piles and the count of the guards.
    piles: Mutex<Piles<T>>,
    /// Wakes the waiting lanes: an item was handed back, or the last guard dropped.
    changed: Condvar,
}

/// What the one lock of a [`WorkQueue`] guards.
struct Piles<T> {
    /// Fresh work either lane may claim.
    shared: VecDeque<T>,
    /// Work a remote attempt already failed, reserved for the local lane alone.
    local_retry: VecDeque<T>,
    /// Living [`MayReturn`] guards.
    may_return: usize,
    /// How often a lane has begun to wait.
    #[cfg(test)]
    waits: u32,
}

impl<T> Piles<T> {
    /// The retried item first, else the front of the shared pool.
    fn claim_one(&mut self) -> Option<T> {
        self.local_retry
            .pop_front()
            .or_else(|| self.shared.pop_front())
    }

    /// The front item of the retry pile (else of the shared pool) and the items of the same
    /// group that follow it.
    fn claim_design(&mut self, same_group: &impl Fn(&T, &T) -> bool) -> Option<Vec<T>> {
        let pile = if self.local_retry.is_empty() {
            &mut self.shared
        } else {
            &mut self.local_retry
        };
        let mut taken = vec![pile.pop_front()?];
        while pile.front().is_some_and(|next| same_group(&taken[0], next)) {
            taken.extend(pile.pop_front());
        }
        Some(taken)
    }
}

/// Counts its holder in as somebody who may still hand work back to the queue, until it drops.
pub struct MayReturn<'q, T> {
    queue: &'q WorkQueue<T>,
}

impl<T> Drop for MayReturn<'_, T> {
    fn drop(&mut self) {
        let mut piles = self.queue.lock();
        piles.may_return = piles.may_return.saturating_sub(1);
        let last = piles.may_return == 0;
        drop(piles);
        if last {
            self.queue.changed.notify_all();
        }
    }
}

impl<T> WorkQueue<T> {
    /// Builds a queue whose shared pool holds `items` in iteration order.
    pub fn new(items: impl IntoIterator<Item = T>) -> Self {
        Self {
            piles: Mutex::new(Piles {
                shared: items.into_iter().collect(),
                local_retry: VecDeque::new(),
                may_return: 0,
                #[cfg(test)]
                waits: 0,
            }),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Piles<T>> {
        self.piles.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Claims the next item either lane may take. Used by both the local worker and
    /// the remote dispatcher to draw fresh (never-attempted) work.
    pub fn claim_shared(&self) -> Option<T> {
        self.lock().shared.pop_front()
    }

    /// Counts in somebody who may still hand work back, until the guard drops: a dispatcher
    /// (create its guard before the first local lane starts) or a view in the stream of the
    /// graphics card.
    #[must_use = "the holder is counted out when the guard drops"]
    pub fn may_return(&self) -> MayReturn<'_, T> {
        self.lock().may_return += 1;
        MayReturn { queue: self }
    }

    /// The next item for a local lane: waits while there is none and a [`MayReturn`] lives.
    /// `None`: the batch is cancelled, or nothing is left and nothing can come back.
    pub fn next_local(&self, cancel: &AtomicBool) -> Option<T> {
        self.wait_local(cancel, Piles::claim_one)
    }

    /// [`Self::next_local`] for a lane that takes a whole design: the front item and the items
    /// that follow it while `same_group(first, next)` holds.
    pub fn next_local_design(
        &self,
        cancel: &AtomicBool,
        same_group: impl Fn(&T, &T) -> bool,
    ) -> Option<Vec<T>> {
        self.wait_local(cancel, |piles| piles.claim_design(&same_group))
    }

    /// Claims under the lock until `claim` finds something, the batch is cancelled or nobody
    /// is left who could hand work back.
    fn wait_local<R>(
        &self,
        cancel: &AtomicBool,
        mut claim: impl FnMut(&mut Piles<T>) -> Option<R>,
    ) -> Option<R> {
        let mut piles = self.lock();
        loop {
            if cancel.load(Ordering::Acquire) {
                return None;
            }
            if let Some(found) = claim(&mut piles) {
                return Some(found);
            }
            if piles.may_return == 0 {
                return None;
            }
            #[cfg(test)]
            {
                piles.waits += 1;
            }
            piles = self
                .changed
                .wait(piles)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// How many [`MayReturn`] guards live.
    #[cfg(test)]
    pub fn returns_open(&self) -> usize {
        self.lock().may_return
    }

    /// How often a lane has begun to wait.
    #[cfg(test)]
    pub fn waits(&self) -> u32 {
        self.lock().waits
    }

    /// Claims up to `max` fresh items for one batched remote request, then keeps taking
    /// the items that follow while `same_group(last_taken, next)` holds -- so both views of
    /// a design travel in the same request (the batch can exceed `max` by the rest of its
    /// last group). Empty when the shared pool is.
    pub fn claim_shared_batch(&self, max: usize, same_group: impl Fn(&T, &T) -> bool) -> Vec<T> {
        let mut piles = self.lock();
        let shared = &mut piles.shared;
        let mut taken: Vec<T> = Vec::new();
        while let Some(front) = shared.front() {
            let belongs =
                taken.len() < max || taken.last().is_some_and(|last| same_group(last, front));
            if !belongs {
                break;
            }
            if let Some(item) = shared.pop_front() {
                taken.push(item);
            }
        }
        drop(piles);
        taken
    }

    /// Puts `items` back at the FRONT of the shared pool, in their order -- for a batch
    /// that claimed more than one request frame can carry.
    pub fn return_to_shared_front(&self, items: Vec<T>) {
        let mut piles = self.lock();
        for item in items.into_iter().rev() {
            piles.shared.push_front(item);
        }
        drop(piles);
        self.changed.notify_all();
    }

    /// Whether the shared pool has nothing left to claim. The remote lane asks this
    /// while it waits out a failure, so a sit-out never holds the batch open once the
    /// local lanes have taken every remaining item.
    pub fn shared_is_empty(&self) -> bool {
        self.lock().shared.is_empty()
    }

    /// How many items the shared pool holds right now.
    pub fn shared_len(&self) -> usize {
        self.lock().shared.len()
    }

    /// The claim of [`Self::next_local_design`] without the wait; empty when both piles are.
    #[cfg(test)]
    pub fn claim_local_design(&self, same_group: impl Fn(&T, &T) -> bool) -> Vec<T> {
        self.lock().claim_design(&same_group).unwrap_or_default()
    }

    /// The claim of [`Self::next_local`] without the wait: a previously remote-failed item
    /// first (so it doesn't sit behind an arbitrarily long run of fresh work), falling
    /// back to the shared pool once that retry pile is empty.
    #[cfg(test)]
    pub fn claim_local(&self) -> Option<T> {
        self.lock().claim_one()
    }

    /// Returns `item` to the queue for GUARANTEED local processing after a remote
    /// attempt failed -- never re-offered to the remote lane.
    pub fn return_to_local(&self, item: T) {
        self.lock().local_retry.push_back(item);
        self.changed.notify_all();
    }
}

/// Which lane(s) a batch should run for `target`, given whether a remote worker is
/// configured -- shared by `gui::batch::preview::wiring::spawn_preview_batch` and
/// `gui::batch::tilt::wiring::spawn_tilt_batch` so the two batches can't drift apart on it.
///
/// - `LocalOnly`: local only. `RemoteOnly`: remote only; without a coordinator there is no plan.
/// - `Both`: local always; remote only if a worker is configured (a no-op-beyond-local
///   otherwise, per `settings::model::worker::LiveComputeTarget`'s own doc comment).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanePlan {
    pub run_local: bool,
    /// Whether the remote lane should run at all. A plan that has it has a worker to reach.
    pub run_remote: bool,
    /// Only `true` for `LiveComputeTarget::Both` -- gates whether a remote failure is
    /// requeued for guaranteed local processing, vs. tallied `failed` immediately
    /// (`RemoteOnly`'s "never silently fall back" requirement).
    pub fallback_to_local: bool,
}

impl LanePlan {
    /// The lanes of a batch that computes on `target`.
    ///
    /// # Errors
    ///
    /// [`NoCoordinator`] for `RemoteOnly` without a worker: nobody could do the work.
    pub const fn for_target(
        target: LiveComputeTarget,
        worker_configured: bool,
    ) -> Result<Self, NoCoordinator> {
        if matches!(target, LiveComputeTarget::RemoteOnly) && !worker_configured {
            return Err(NoCoordinator);
        }
        let run_remote = matches!(target, LiveComputeTarget::RemoteOnly)
            || (matches!(target, LiveComputeTarget::Both) && worker_configured);
        Ok(Self {
            run_local: !matches!(target, LiveComputeTarget::RemoteOnly),
            run_remote,
            fallback_to_local: matches!(target, LiveComputeTarget::Both),
        })
    }
}

/// Live Compute is Remote Only and no coordinator is set up, so nobody can do the work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoCoordinator;

impl NoCoordinator {
    /// The dialog line: `what` was not done ("No previews were generated"), and why.
    #[must_use]
    pub fn sentence(self, what: &str) -> String {
        let Self = self;
        format!(
            "{what}: Live Compute is Remote Only, and no remote coordinator is set up. Set one up \
             with File > Remote Rendering..., or choose Local Only."
        )
    }
}

#[cfg(test)]
mod wait_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_shared_drains_fifo() {
        let queue = WorkQueue::new([1, 2, 3]);
        assert_eq!(queue.claim_shared(), Some(1));
        assert_eq!(queue.claim_shared(), Some(2));
        assert_eq!(queue.claim_shared(), Some(3));
        assert_eq!(queue.claim_shared(), None);
    }

    #[test]
    fn claim_shared_batch_keeps_both_views_of_a_design_together() {
        // (design, view): two views per design, like `build_items`.
        let queue = WorkQueue::new([(1, 'f'), (1, 't'), (2, 'f'), (2, 't'), (3, 'f'), (3, 't')]);
        let same = |a: &(i32, char), b: &(i32, char)| a.0 == b.0;
        // Max 3 would end between design 2's views: the rest of the group comes along.
        assert_eq!(
            queue.claim_shared_batch(3, same),
            vec![(1, 'f'), (1, 't'), (2, 'f'), (2, 't')]
        );
        assert_eq!(queue.claim_shared_batch(2, same), vec![(3, 'f'), (3, 't')]);
        assert_eq!(queue.claim_shared_batch(2, same).len(), 0);
    }

    #[test]
    fn claim_shared_batch_takes_what_is_left_and_trimmed_items_return_to_the_front() {
        let queue = WorkQueue::new([1, 2, 3]);
        let never_same = |_: &i32, _: &i32| false;
        assert_eq!(queue.claim_shared_batch(10, never_same), vec![1, 2, 3]);
        queue.return_to_shared_front(vec![2, 3]);
        queue.return_to_shared_front(vec![1]);
        assert_eq!(queue.claim_shared(), Some(1));
        assert_eq!(queue.claim_shared(), Some(2));
        assert_eq!(queue.claim_shared(), Some(3));
    }

    #[test]
    fn shared_is_empty_ignores_the_retry_pile() {
        let queue = WorkQueue::new([1]);
        assert!(!queue.shared_is_empty());
        assert_eq!(queue.claim_shared(), Some(1));
        assert!(queue.shared_is_empty());
        queue.return_to_local(2);
        assert!(queue.shared_is_empty(), "retries are local-only");
    }

    #[test]
    fn shared_len_counts_the_shared_pool_only() {
        let queue = WorkQueue::new([1, 2, 3]);
        assert_eq!(queue.shared_len(), 3);
        queue.return_to_local(9);
        assert_eq!(queue.shared_len(), 3);
        assert_eq!(queue.claim_shared(), Some(1));
        assert_eq!(queue.shared_len(), 2);
    }

    #[test]
    fn claim_local_design_takes_the_front_item_and_its_sibling_view() {
        let queue = WorkQueue::new([(1, 'f'), (1, 't'), (2, 'f'), (2, 't'), (3, 'f')]);
        let same = |a: &(i32, char), b: &(i32, char)| a.0 == b.0;
        assert_eq!(queue.claim_local_design(same), vec![(1, 'f'), (1, 't')]);
        // A retried single view comes first, alone.
        queue.return_to_local((9, 't'));
        assert_eq!(queue.claim_local_design(same), vec![(9, 't')]);
        assert_eq!(queue.claim_local_design(same), vec![(2, 'f'), (2, 't')]);
        assert_eq!(queue.claim_local_design(same), vec![(3, 'f')]);
        assert_eq!(queue.claim_local_design(same).len(), 0);
    }

    #[test]
    fn claim_local_design_keeps_both_retried_views_together() {
        let queue = WorkQueue::new([(5, 'f')]);
        queue.return_to_local((1, 'f'));
        queue.return_to_local((1, 't'));
        let same = |a: &(i32, char), b: &(i32, char)| a.0 == b.0;
        assert_eq!(queue.claim_local_design(same), vec![(1, 'f'), (1, 't')]);
        assert_eq!(queue.claim_local_design(same), vec![(5, 'f')]);
    }

    #[test]
    fn claim_local_prefers_the_retry_pile_over_fresh_work() {
        let queue = WorkQueue::new(["fresh-1", "fresh-2"]);
        queue.return_to_local("retried");
        assert_eq!(queue.claim_local(), Some("retried"));
        assert_eq!(queue.claim_local(), Some("fresh-1"));
        assert_eq!(queue.claim_local(), Some("fresh-2"));
        assert_eq!(queue.claim_local(), None);
    }

    #[test]
    fn returned_items_are_invisible_to_claim_shared() {
        let queue: WorkQueue<i32> = WorkQueue::new(std::iter::empty());
        queue.return_to_local(42);
        assert_eq!(queue.claim_shared(), None);
        assert_eq!(queue.claim_local(), Some(42));
    }

    // ---- `LanePlan` -----------------------------------------------------

    /// A plan always has a side that works, and the refusal says what to do.
    #[test]
    fn remote_only_without_a_coordinator_is_no_plan() {
        for target in [
            LiveComputeTarget::LocalOnly,
            LiveComputeTarget::RemoteOnly,
            LiveComputeTarget::Both,
        ] {
            for configured in [false, true] {
                let plan = LanePlan::for_target(target, configured);
                if target == LiveComputeTarget::RemoteOnly && !configured {
                    assert_eq!(plan, Err(NoCoordinator));
                } else {
                    let plan = plan.expect("the plan has a side");
                    assert!(plan.run_local || plan.run_remote, "{target:?} {configured}");
                }
            }
        }
        assert_eq!(
            NoCoordinator.sentence("No previews were generated"),
            "No previews were generated: Live Compute is Remote Only, and no remote coordinator \
             is set up. Set one up with File > Remote Rendering..., or choose Local Only."
        );
    }

    /// Each side is capped by its limit and by its own work; a side the plan does not run has no
    /// lane.
    #[test]
    fn lanes_follow_the_work_of_each_side() {
        let plan = |target| LanePlan::for_target(target, true).expect("the plan has a side");
        let both = plan(LiveComputeTarget::Both);
        let local = plan(LiveComputeTarget::LocalOnly);
        let remote = plan(LiveComputeTarget::RemoteOnly);
        let without_worker = LanePlan::for_target(LiveComputeTarget::Both, false)
            .expect("the plan has a side");
        for (plan, local_pool, remote_pool, expected) in [
            (both, (15, 2), (4, 1), (2, 1)),
            (both, (15, 5000), (4, 5000), (15, 4)),
            (both, (15, 15), (4, 4), (15, 4)),
            (both, (15, 14), (4, 3), (14, 3)),
            (both, (7, 0), (4, 0), (1, 1)),
            (both, (7, 3000), (4, 3000), (7, 4)),
            (both, (7, 2), (4, 2), (2, 2)),
            (local, (7, 3000), (4, 3000), (7, 0)),
            (remote, (7, 3000), (4, 3000), (0, 4)),
            (without_worker, (7, 3000), (4, 3000), (7, 0)),
        ] {
            let pool = |(cap, work)| Pool { cap, work };
            assert_eq!(
                lane_totals(plan, pool(local_pool), pool(remote_pool)),
                expected,
                "{plan:?} {local_pool:?} {remote_pool:?}"
            );
        }
    }

    #[test]
    fn local_only_never_runs_remote() {
        for worker_configured in [false, true] {
            let plan = LanePlan::for_target(LiveComputeTarget::LocalOnly, worker_configured)
                .expect("the plan has a side");
            assert!(plan.run_local);
            assert!(!plan.run_remote);
            assert!(!plan.fallback_to_local);
        }
    }

    #[test]
    fn remote_only_runs_remote_and_never_falls_back() {
        let plan = LanePlan::for_target(LiveComputeTarget::RemoteOnly, true)
            .expect("the plan has a side");
        assert!(!plan.run_local);
        assert!(plan.run_remote);
        assert!(!plan.fallback_to_local);
    }

    #[test]
    fn both_runs_remote_only_when_a_worker_is_configured() {
        let with_worker = LanePlan::for_target(LiveComputeTarget::Both, true)
            .expect("the plan has a side");
        assert!(with_worker.run_local);
        assert!(with_worker.run_remote);
        assert!(with_worker.fallback_to_local);

        // No worker configured: `Both` degrades to local-only.
        let without_worker = LanePlan::for_target(LiveComputeTarget::Both, false)
            .expect("the plan has a side");
        assert!(without_worker.run_local);
        assert!(!without_worker.run_remote);
        // Depends only on target, not whether remote actually runs; never consulted
        // since `run_remote` is false here.
        assert!(without_worker.fallback_to_local);
    }

    #[test]
    fn empty_queue_claims_are_none_on_both_paths() {
        let queue: WorkQueue<i32> = WorkQueue::new(std::iter::empty());
        assert_eq!(queue.claim_shared(), None);
        assert_eq!(queue.claim_local(), None);
    }

    // ---- N concurrent claimants -------------------------------------------
    //
    // Proves under real contention that many lanes hammering `claim_shared`/
    // `claim_local` at once never lose or duplicate an item.

    #[test]
    fn n_concurrent_claim_shared_callers_each_get_a_disjoint_subset() {
        const ITEM_COUNT: i32 = 2_000;
        const LANE_COUNT: usize = 16;

        let queue = WorkQueue::new(0..ITEM_COUNT);
        let claimed: Mutex<Vec<i32>> = Mutex::new(Vec::with_capacity(ITEM_COUNT as usize));

        std::thread::scope(|scope| {
            for _ in 0..LANE_COUNT {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    while let Some(item) = queue.claim_shared() {
                        mine.push(item);
                    }
                    claimed.lock().unwrap().extend(mine);
                });
            }
        });

        let mut claimed = claimed.into_inner().unwrap();
        assert_eq!(
            claimed.len(),
            ITEM_COUNT as usize,
            "no item lost or duplicated"
        );
        claimed.sort_unstable();
        claimed.dedup();
        assert_eq!(
            claimed.len(),
            ITEM_COUNT as usize,
            "every item claimed exactly once, by exactly one lane"
        );
    }

    #[test]
    fn n_concurrent_claim_local_callers_never_duplicate_across_retry_and_shared_piles() {
        const FRESH_COUNT: i32 = 1_000;
        const RETRIED_COUNT: i32 = 500;
        const LANE_COUNT: usize = 16;

        let queue = WorkQueue::new(0..FRESH_COUNT);
        for retried in FRESH_COUNT..(FRESH_COUNT + RETRIED_COUNT) {
            queue.return_to_local(retried);
        }
        let claimed: Mutex<Vec<i32>> =
            Mutex::new(Vec::with_capacity((FRESH_COUNT + RETRIED_COUNT) as usize));

        std::thread::scope(|scope| {
            for _ in 0..LANE_COUNT {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    while let Some(item) = queue.claim_local() {
                        mine.push(item);
                    }
                    claimed.lock().unwrap().extend(mine);
                });
            }
        });

        let mut claimed = claimed.into_inner().unwrap();
        let expected = (FRESH_COUNT + RETRIED_COUNT) as usize;
        assert_eq!(claimed.len(), expected, "no item lost or duplicated");
        claimed.sort_unstable();
        claimed.dedup();
        assert_eq!(
            claimed.len(),
            expected,
            "every fresh and retried item claimed exactly once"
        );
    }

    #[test]
    fn local_lane_count_is_at_least_one_and_leaves_headroom() {
        let n = local_lane_count();
        assert!(n >= 1);
        let available = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        assert!(n <= available.saturating_sub(1).max(1));
    }

    /// A batch starts no more lanes than it has designs, and a
    /// lone design is given every core instead of the share of a full lane pool.
    #[test]
    fn lanes_follow_the_work_and_a_lone_design_gets_every_core() {
        assert_eq!(lanes_for_work(15, 1), 1, "one design, one lane");
        assert_eq!(lanes_for_work(32, 5), 5);
        assert_eq!(lanes_for_work(4, 100), 4, "the cap still holds");
        assert_eq!(lanes_for_work(4, 0), 1, "never zero lanes");
        assert_eq!(inner_threads_for(16, lanes_for_work(15, 1)), 16);
        assert_eq!(inner_threads_for(16, 4), 4);
        assert_eq!(inner_threads_for(16, 15), 1, "at least one thread");
        assert_eq!(inner_threads_for(2, 0), 2, "a zero lane count is one");
    }

    #[test]
    fn remote_lane_count_follows_the_setting_within_one_to_thirty_two() {
        assert_eq!(remote_lane_count(4), 4, "the default");
        assert_eq!(remote_lane_count(1), 1);
        assert_eq!(remote_lane_count(32), 32);
        assert_eq!(remote_lane_count(0), 1, "never zero dispatchers");
        assert_eq!(remote_lane_count(33), 32);
        assert_eq!(remote_lane_count(u32::MAX), 32);
    }
}
