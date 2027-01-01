//! [`SampleCursor`]: the shared claim point from which every backend contributing to one
//! image draws disjoint absolute sample sub-ranges, including each lane of a
//! [`crate::LanePool`].
//!
//! The contract (why a shared point, disjointness, the two retry piles) is written on
//! [`SampleCursor`], which is what the crate documents.

use crate::SampleRange;
use std::{
    collections::VecDeque,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
};

#[cfg(test)]
mod end_reads;
#[cfg(test)]
mod target_tests;
#[cfg(test)]
mod tests;

/// The shared claim point from which every backend contributing to one image draws
/// disjoint absolute sample sub-ranges, including each lane of a [`crate::LanePool`].
///
/// Every method takes `&self`, so one instance can be shared (by reference inside a
/// `thread::scope`, or behind an `Arc`) across every lane's own thread.
///
/// # Why a shared claim point, not a one-shot split
///
/// A fixed up-front split can leave a fast engine idle once its slice is finished while
/// the render keeps going. Every engine instead pulls fresh work from the shared point
/// whenever it is free, for as long as any remains.
///
/// # Disjointness
///
/// [`claim`](Self::claim) and [`claim_local_bounded`](Self::claim_local_bounded) hand out
/// fresh ranges via an atomic compare-and-swap, so callers on any number of threads never receive
/// overlapping indices. Disjointness matters because the CPU tracer and GPU megakernel
/// derive each sample's jitter and RNG draws from its *absolute* index: overlapping ranges
/// would redraw identical samples and silently bias the average.
///
/// That guarantee is by construction for fresh claims only. A range given back through
/// [`requeue`](Self::requeue) or [`return_to_local`](Self::return_to_local) is pushed as
/// it is: the caller must hold it (a sub-range of a claim it owns and gives up) and give
/// it up at most once. Debug builds check that the range lies inside what was handed out
/// and is not empty.
///
/// # Two retry piles
///
/// A range a lane failed to finish must be traced again, exactly once, by someone.
///
/// - [`return_to_local`](Self::return_to_local) (the desktop's single-remote model)
///   pushes it onto a pile only [`claim_local_bounded`](Self::claim_local_bounded)
///   drains, never back onto the shared
///   pool [`claim`](Self::claim) draws from. Otherwise remote could re-claim its own
///   just-failed range on its very next iteration -- an infinite loop for a persistent
///   (not transient) failure. Routing it to a local-only pile guarantees it is retried at
///   most once more, locally.
/// - [`requeue`](Self::requeue) (the [`crate::LanePool`] model, where every lane is
///   equal) pushes it onto a pile [`claim_any`](Self::claim_any) drains before fresh
///   work, lowest range first, so the range at the merge frontier is always the next one
///   handed out. The pool itself prevents the infinite loop: a failing lane backs off and
///   is retired after a bounded number of consecutive failures.
///
/// The two models are never mixed on one cursor in practice; [`claim`](Self::claim) alone
/// never sees either pile.
///
/// Both counters use `Relaxed` ordering: neither publishes other memory (every claim is
/// its own compare-and-swap, and the piles are guarded by their own locks).
#[derive(Debug)]
pub struct SampleCursor {
    /// Absolute index of the next sample NO engine has claimed yet. Every claim is one
    /// atomic compare-and-swap against this -- see [`claim`](Self::claim).
    next: AtomicU32,
    /// One past the last sample in this budget (exclusive). A claim is never honoured
    /// past this, however large a range was requested.
    end: AtomicU32,
    /// Ranges a remote chunk failed to finish, reserved for the local lane alone -- see
    /// "Two retry piles" above. Never holds an empty range.
    local_retry: Mutex<VecDeque<SampleRange>>,
    /// Ranges a pool lane failed to finish, open to every lane via
    /// [`claim_any`](Self::claim_any), sorted by first sample. Never holds an empty range.
    requeued: Mutex<VecDeque<SampleRange>>,
    /// How often `end` was read: every public call reads it exactly once, so the budget it
    /// compares against cannot change in the middle of one call (test builds count).
    #[cfg(test)]
    end_loads: AtomicU32,
}

impl SampleCursor {
    /// Builds a cursor over `[start, end)`. `start` is the first sample still to trace,
    /// which is not 0 when earlier samples were already traced.
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self {
            next: AtomicU32::new(start),
            end: AtomicU32::new(end),
            local_retry: Mutex::new(VecDeque::new()),
            requeued: Mutex::new(VecDeque::new()),
            #[cfg(test)]
            end_loads: AtomicU32::new(0),
        }
    }

    /// One past the last sample of this budget.
    #[must_use]
    pub fn end(&self) -> u32 {
        #[cfg(test)]
        self.end_loads.fetch_add(1, Ordering::Relaxed);
        self.end.load(Ordering::Relaxed)
    }

    /// How many times `end` was read so far.
    #[cfg(test)]
    fn end_loads(&self) -> u32 {
        self.end_loads.load(Ordering::Relaxed)
    }

    /// Changes the stopping target without reissuing any previously claimed samples.
    ///
    /// Claims already in flight remain valid after a reduction. Retry ranges above
    /// the new target are retained for a later increase, but are not handed out now.
    pub fn set_end(&self, end: u32) {
        self.end.store(end, Ordering::Relaxed);
    }

    /// Claims up to `want` fresh samples for ANY engine, returning a range with
    /// `1 <= samples <= want`, or `None` if the budget is already exhausted. Never
    /// returns a range past `end`, however large `want` is.
    ///
    /// `want == 0` always returns `None` rather than a zero-length range.
    ///
    /// A claimed range is removed from the budget for good: dropping a `Some` loses
    /// those samples unless they are given back.
    ///
    /// # A CAS that never advances past `end`
    ///
    /// `next` is updated with [`AtomicU32::try_update`], whose closure refuses (`None`)
    /// once `next >= end`, leaving `next` untouched. A plain `fetch_add` would advance
    /// `next` on every call, so an idle lane polling [`claim_any`](Self::claim_any) while
    /// another lane's chunk is in flight could wrap `next` and hand out a range already
    /// traced. With the CAS, a call that finds nothing left costs nothing.
    ///
    /// # A concurrent [`set_end`](Self::set_end)
    ///
    /// `end` is read once, before the CAS, so a claim racing a reduction may still hand
    /// out a range up to the old end. This follows the in-flight rule of
    /// [`set_end`](Self::set_end): a claim counts as assigned from the moment it reads
    /// `end`, and assigned work stays valid and is merged. A hard stop would need `next`
    /// and `end` packed in one atomic. After an increase, `None` from a racing claim is
    /// not final: it may have read the old end.
    #[must_use]
    pub fn claim(&self, want: u32) -> Option<SampleRange> {
        if want == 0 {
            return None;
        }
        self.claim_fresh(want, self.end())
    }

    /// [`claim`](Self::claim) against an `end` the caller read once for its whole call.
    fn claim_fresh(&self, want: u32, end: u32) -> Option<SampleRange> {
        let start = self
            .next
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
                (current < end).then(|| current.saturating_add(want).min(end))
            })
            .ok()?;
        Some(SampleRange::clamped(start, want.min(end - start)))
    }

    /// Claims for the LOCAL lane only: at most `want` samples of a range a remote lane gave
    /// back, else fresh work like [`claim`](Self::claim). A longer retried range is split,
    /// its head returned now and its tail kept in place in the pile for the next call. The
    /// live viewport traces one short frame per claim, so a whole failed remote chunk
    /// (possibly hundreds of samples) must not land in a single frame. See "Two retry piles"
    /// on [`SampleCursor`] for why a retried range never goes back to remote.
    /// `want == 0` returns `None` without touching anything.
    #[must_use]
    pub fn claim_local_bounded(&self, want: u32) -> Option<SampleRange> {
        if want == 0 {
            return None;
        }
        let end = self.end();
        pop_bounded(&self.local_retry, want, end).or_else(|| self.claim_fresh(want, end))
    }

    /// Claims for a [`crate::LanePool`] lane: up to `want` samples of a requeued range
    /// first (the lowest one, split like
    /// [`claim_local_bounded`](Self::claim_local_bounded)), falling back to fresh work
    /// from [`claim`](Self::claim). Never touches the local-only retry pile.
    /// `want == 0` returns `None` without touching anything.
    #[must_use]
    pub fn claim_any(&self, want: u32) -> Option<SampleRange> {
        if want == 0 {
            return None;
        }
        let end = self.end();
        pop_bounded(&self.requeued, want, end).or_else(|| self.claim_fresh(want, end))
    }

    /// Whether the SHARED pool has nothing left to claim -- `true` once every sample up
    /// to `end` has been handed out to some engine. Says nothing about the retry
    /// piles. A cheap, lock-free read for callers deciding whether waiting around could
    /// still yield work.
    #[must_use]
    pub fn shared_pool_exhausted(&self) -> bool {
        self.next.load(Ordering::Relaxed) >= self.end()
    }

    /// Whether nothing at all is claimable right now: the shared pool is exhausted and
    /// neither retry pile holds work below the current target. A range being traced may
    /// still come back through [`requeue`](Self::requeue) or
    /// [`return_to_local`](Self::return_to_local) if its lane fails.
    #[must_use]
    pub fn fully_claimed(&self) -> bool {
        let end = self.end();
        self.next.load(Ordering::Relaxed) >= end
            && self
                .requeued
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .all(|range| range.first_sample() >= end)
            && self
                .local_retry
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .all(|range| range.first_sample() >= end)
    }

    /// How many samples [`claim_any`](Self::claim_any) could still hand out right now:
    /// the fresh remainder of the budget plus the requeued pile, both below the current
    /// target. The local-only pile ([`return_to_local`](Self::return_to_local)) is not
    /// counted: no pool lane can claim it. Samples claimed and still being traced are not
    /// counted either, which is what makes this the right basis for sizing the last
    /// chunks of a run ([`crate::ChunkPolicy::tail_aware_samples`]).
    #[must_use]
    pub fn unclaimed(&self) -> u32 {
        let end = self.end();
        let fresh = end.saturating_sub(self.next.load(Ordering::Relaxed));
        let requeued = self
            .requeued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|range| {
                end.saturating_sub(range.first_sample())
                    .min(range.samples())
            })
            .fold(0u32, u32::saturating_add);
        fresh.saturating_add(requeued)
    }

    /// Returns the unfinished part of an earlier claim to the local-only retry queue.
    ///
    /// `range` is never re-offered to remote. Samples above a reduced target wait for a
    /// later target increase.
    ///
    /// The range must be a sub-range of a claim the caller holds and gives up, at most
    /// once. Debug builds assert that it is not empty and that it lies inside what was
    /// handed out; an empty range is ignored in release builds.
    ///
    /// # Stopping the local lane
    ///
    /// An empty [`claim_local_bounded`](Self::claim_local_bounded) is final only when no lane
    /// can return a range any more. A caller that signals this with a "done" flag must set the
    /// flag after its last call of this method, and the local lane must read the flag before it
    /// claims:
    /// an empty claim that follows a `true` read has seen every returned range. Reading the
    /// flag after the empty claim can miss a range returned between the two.
    pub fn return_to_local(&self, range: SampleRange) {
        if !self.check_given_back(range) {
            return;
        }
        self.local_retry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_back(range);
    }

    /// Returns `range` to the pile every [`claim_any`](Self::claim_any) caller drains
    /// first, after a pool lane failed to finish it; the pile stays sorted by first
    /// sample.
    ///
    /// The range must be a sub-range of a claim the caller holds and gives up, at most
    /// once. Debug builds assert that it is not empty and that it lies inside what was
    /// handed out; an empty range is ignored in release builds.
    pub fn requeue(&self, range: SampleRange) {
        if !self.check_given_back(range) {
            return;
        }
        let mut pile = self.requeued.lock().unwrap_or_else(PoisonError::into_inner);
        let at = pile.partition_point(|held| held.first_sample() < range.first_sample());
        pile.insert(at, range);
    }

    /// The precondition of the two give-back methods. `false` for an empty range, which
    /// is then not pushed.
    fn check_given_back(&self, range: SampleRange) -> bool {
        debug_assert!(!range.is_empty(), "an empty range was given back");
        debug_assert!(
            range.end() <= self.next.load(Ordering::Relaxed),
            "range [{}, {}) was given back but never handed out",
            range.first_sample(),
            range.end()
        );
        !range.is_empty()
    }
}

/// Takes at most `want` samples off the first entry of `pile` that starts below `end`,
/// leaving a longer entry's tail in place for the next caller. `want` must be non-zero.
fn pop_bounded(pile: &Mutex<VecDeque<SampleRange>>, want: u32, end: u32) -> Option<SampleRange> {
    let mut pile = pile.lock().unwrap_or_else(PoisonError::into_inner);
    let position = pile.iter().position(|range| range.first_sample() < end)?;
    let entry = *pile.get(position)?;
    let taken = entry.samples().min(want).min(end - entry.first_sample());
    let rest = entry.after_prefix(taken);
    if rest.is_empty() {
        pile.remove(position);
    } else if let Some(slot) = pile.get_mut(position) {
        *slot = rest;
    }
    drop(pile);
    Some(SampleRange::clamped(entry.first_sample(), taken))
}
