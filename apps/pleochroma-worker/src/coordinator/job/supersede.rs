//! The newest live-view request of a viewer wins.
//!
//! A live view sends a new `Interactive` request every time the user moves the stone, and the
//! Pleochroma viewer cancels the one before. That is a property of that viewer, not of the
//! wire: a client that opens several connections under one certificate, or never cancels,
//! would run all of its `Interactive` jobs at once, each taking every idle worker. So the
//! coordinator itself ends the older request when a newer one of the same viewer starts
//! ([`Supersession::claim`], [`Newest::is_superseded`]); the producer stops it like a
//! cancelled one and finishes with `ProducerOutcome::Replaced`, which the emitter answers
//! exactly as a viewer `CANCEL`: `DONE { cancelled: true }`.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, MutexGuard},
};

/// Which `Interactive` job of each viewer is the newest.
#[derive(Default)]
pub struct Supersession {
    state: Mutex<State>,
}

/// The claim counter and each viewer's newest claim and live claims.
#[derive(Default)]
struct State {
    next: u64,
    viewers: BTreeMap<Arc<str>, Claims>,
}

#[derive(Default)]
struct Claims {
    newest: u64,
    live: u32,
    /// What to run when the claim of the given id is replaced: the job's pool is
    /// stopped by it, not by a thread that looks again and again.
    hooks: Vec<(u64, Hook)>,
}

/// A hook a job registers on its claim ([`Newest::on_replaced`]).
type Hook = Arc<dyn Fn() + Send + Sync>;

/// A job's claim on being its viewer's newest `Interactive` job, given up when dropped.
pub struct Newest<'a> {
    owner: &'a Supersession,
    viewer: Arc<str>,
    id: u64,
}

impl Supersession {
    fn lock(&self) -> MutexGuard<'_, State> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Makes the calling job `viewer`'s newest: every older claim of that viewer is
    /// superseded from now on.
    #[must_use]
    pub fn claim(&self, viewer: &Arc<str>) -> Newest<'_> {
        let mut state = self.lock();
        let id = state.next;
        state.next += 1;
        let claims = state.viewers.entry(Arc::clone(viewer)).or_default();
        claims.newest = id;
        claims.live += 1;
        // Every hook still registered belongs to an older claim: they fire now, outside
        // the lock, once each.
        let replaced = std::mem::take(&mut claims.hooks);
        drop(state);
        for (_, hook) in replaced {
            hook();
        }
        Newest {
            owner: self,
            viewer: Arc::clone(viewer),
            id,
        }
    }

    /// How many viewers have a live claim (a viewer with none has no entry).
    #[cfg(test)]
    #[must_use]
    pub fn viewers(&self) -> usize {
        self.lock().viewers.len()
    }
}

impl Newest<'_> {
    /// Runs `hook` once when a newer job of the same viewer claims, on that job's thread; at
    /// once, on this thread, when one already has. Dropping the claim first drops the hook
    /// unrun.
    pub fn on_replaced(&self, hook: impl Fn() + Send + Sync + 'static) {
        let mut state = self.owner.lock();
        let Some(claims) = state.viewers.get_mut(&self.viewer) else {
            return;
        };
        if claims.newest == self.id {
            claims.hooks.push((self.id, Arc::new(hook)));
        } else {
            drop(state);
            hook();
        }
    }

    /// Whether a newer job of the same viewer has claimed since.
    #[must_use]
    pub fn is_superseded(&self) -> bool {
        self.owner
            .lock()
            .viewers
            .get(&self.viewer)
            .is_some_and(|claims| claims.newest != self.id)
    }
}

impl Drop for Newest<'_> {
    fn drop(&mut self) {
        let mut state = self.owner.lock();
        if let Some(claims) = state.viewers.get_mut(&self.viewer) {
            claims.hooks.retain(|(id, _)| *id != self.id);
            claims.live = claims.live.saturating_sub(1);
            if claims.live == 0 {
                state.viewers.remove(&self.viewer);
            }
        }
    }
}

/// Why a job has to stop, if it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The emitter raised the cancel flag (a viewer `CANCEL`, a pipelined request, a closed
    /// connection): the job ends with `DONE` cancelled.
    Cancelled,
    /// A newer live-view request of the same viewer replaced it: the job ends as a cancelled
    /// one (`ProducerOutcome::Replaced`). A cancel that came too counts as a cancel.
    Superseded,
}

/// The reason a job stops, from the two things that can stop it.
#[must_use]
pub const fn stop_reason(cancelled: bool, superseded: bool) -> Option<StopReason> {
    if cancelled {
        Some(StopReason::Cancelled)
    } else if superseded {
        Some(StopReason::Superseded)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The newest claim of a viewer is the only one that is not superseded, and
    /// another viewer's claims are its own.
    #[test]
    fn the_newest_live_view_request_of_a_viewer_is_the_only_one_that_runs_on() {
        let supersession = Supersession::default();
        let viewer: Arc<str> = Arc::from("laptop");
        let other: Arc<str> = Arc::from("desktop");
        let first = supersession.claim(&viewer);
        let beside = supersession.claim(&other);
        assert!(!first.is_superseded());
        let second = supersession.claim(&viewer);
        assert!(first.is_superseded(), "the older request is ended");
        assert!(!second.is_superseded());
        assert!(!beside.is_superseded(), "another viewer is not touched");
        let third = supersession.claim(&viewer);
        assert!(first.is_superseded() && second.is_superseded());
        assert!(!third.is_superseded());
    }

    /// A viewer's entry goes with its last claim, and a job that ended does not make an
    /// older one the newest again.
    #[test]
    fn a_finished_job_leaves_no_entry_and_does_not_revive_an_older_one() {
        let supersession = Supersession::default();
        let viewer: Arc<str> = Arc::from("laptop");
        let first = supersession.claim(&viewer);
        let second = supersession.claim(&viewer);
        drop(second);
        assert!(
            first.is_superseded(),
            "still replaced by the one that ended"
        );
        assert_eq!(supersession.viewers(), 1);
        drop(first);
        assert_eq!(supersession.viewers(), 0);
    }

    /// The hook of a claim runs exactly once, when a newer claim of the viewer
    /// arrives; at once when it is registered on a claim that is already replaced; never
    /// for a claim that was dropped first or for another viewer's claim.
    #[test]
    fn a_replaced_claims_hook_runs_once_and_only_for_a_replaced_claim() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let supersession = Supersession::default();
        let viewer: Arc<str> = Arc::from("laptop");
        let other: Arc<str> = Arc::from("desktop");
        let runs = Arc::new(AtomicU32::new(0));
        let counting = || {
            let runs = Arc::clone(&runs);
            move || {
                runs.fetch_add(1, Ordering::Relaxed);
            }
        };
        let first = supersession.claim(&viewer);
        first.on_replaced(counting());
        let _beside = supersession.claim(&other);
        assert_eq!(
            runs.load(Ordering::Relaxed),
            0,
            "another viewer replaces nobody"
        );
        let second = supersession.claim(&viewer);
        assert_eq!(runs.load(Ordering::Relaxed), 1, "the newer claim fires it");
        let _third = supersession.claim(&viewer);
        assert_eq!(runs.load(Ordering::Relaxed), 1, "once only");
        first.on_replaced(counting());
        assert_eq!(runs.load(Ordering::Relaxed), 2, "already replaced: at once");
        let dropped = supersession.claim(&viewer);
        dropped.on_replaced(counting());
        drop(dropped);
        let _fifth = supersession.claim(&viewer);
        assert_eq!(
            runs.load(Ordering::Relaxed),
            2,
            "a dropped claim never fires"
        );
        drop(second);
    }

    /// The coordinator ends a replaced request itself, without the client cancelling;
    /// a cancel that comes too wins, and a job nothing asked to stop runs on.
    #[test]
    fn a_job_stops_when_cancelled_or_replaced_and_a_cancel_wins() {
        assert_eq!(stop_reason(false, false), None);
        assert_eq!(stop_reason(true, false), Some(StopReason::Cancelled));
        assert_eq!(stop_reason(false, true), Some(StopReason::Superseded));
        assert_eq!(stop_reason(true, true), Some(StopReason::Cancelled));
    }
}
