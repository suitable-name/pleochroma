//! [`RedrawGate`]: coalesces "please redraw" requests into at most one pending closure.
//!
//! That closure always acts on the latest posted payload.
//!
//! `Weak::upgrade_in_event_loop` queues rather than runs. Without a gate, each redraw event
//! would queue its own closure, each carrying a full-buffer clone and tone-map cost, so a
//! burst could grow Slint's queue without bound.
//!
//! Used by the local path (`frame_helpers::push_frame_to_ui`), the remote path
//! (`orchestrator::tick::update::handle_remote_update`), the preview-cache version bump and
//! the solid preview's two worker threads, whose queue is a channel wake-up. The payload type
//! `T` differs: a ready-to-display pixel buffer for local, the newest update with its chunk
//! for remote, `()` for a pure signal.
//!
//! The queue is a closure the caller hands to [`RedrawGate::post`], so the module is
//! directly unit-testable.
//!
//! One protocol owns the four facts, under one lock:
//!
//! - the newest payload (`slot`);
//! - the count of posts (`posts`), coalesced ones included, from which each post takes its
//!   ticket;
//! - the pending closure (`owner`, the ticket of the post that has to get it queued).
//!   [`RedrawGate::take`], called from inside the queued closure right before it does real
//!   work, clears it together with the slot, so a post can never slip between the two;
//! - the outcome of the enqueue. A post that finds a closure pending only leaves its payload
//!   behind, so the owning post answers for it: after a refusal ([`EnqueueError::Refused`])
//!   it tries again, and once more for every newer payload that arrived during a refused
//!   attempt. Then it keeps the pending state and hands the caller a [`Retry`], which asks
//!   again later ([`retry_in_background`]). After [`EnqueueError::Closed`] everything waiting
//!   is dropped and the gate never enqueues again. A post or retry whose ticket is no longer
//!   the pending one changes nothing.
mod retry;

use std::sync::{Mutex, PoisonError};

pub use retry::retry_in_background;
use retry::Retry;

/// Why the queue did not take the closure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueError {
    /// Refused this time; a later attempt may succeed.
    Refused,
    /// The consumer is gone for good: nothing can ever be delivered.
    Closed,
}

impl From<slint::EventLoopError> for EnqueueError {
    fn from(error: slint::EventLoopError) -> Self {
        if matches!(error, slint::EventLoopError::EventLoopTerminated) {
            Self::Closed
        } else {
            Self::Refused
        }
    }
}

/// What a post does after a failed enqueue.
enum Next {
    /// Ask the queue again right away.
    Again,
    /// Keep the pending state and ask again later.
    Later,
    /// Nothing is left to do for this post.
    Done,
}

/// The payload, the pending closure and the queue's end, decided together under one lock.
struct State<T> {
    slot: Option<T>,
    /// The ticket of the post whose closure is pending.
    owner: Option<u64>,
    /// The queue reported [`EnqueueError::Closed`].
    closed: bool,
    /// How many posts were made, coalesced ones included.
    posts: u64,
}

/// Coalesces redraw requests so at most one is pending.
pub struct RedrawGate<T> {
    state: Mutex<State<T>>,
}

impl<T> RedrawGate<T> {
    /// Creates an empty instance.
    pub const fn new() -> Self {
        Self {
            state: Mutex::new(State {
                slot: None,
                owner: None,
                closed: false,
                posts: 0,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records `value` as the latest payload to redraw with ("latest wins") and, when no
    /// closure is pending, has `enqueue` queue one. A closure that is already pending picks
    /// `value` up once it runs.
    ///
    /// `enqueue` runs without the gate's lock, once per attempt, and must queue a closure
    /// that calls [`Self::take`]. A queue that keeps refusing leaves the closure pending and
    /// returns the [`Retry`] that has to get it queued.
    pub fn post(
        &self,
        value: T,
        enqueue: impl FnMut() -> Result<(), EnqueueError>,
    ) -> Option<Retry> {
        self.post_merging(value, |_, newer| newer, enqueue)
    }

    /// [`Self::post`] for a payload that must not simply replace what is queued: when a
    /// payload is already waiting, `merge(queued, value)` decides what stays in the slot
    /// (it runs while the slot is locked, so keep it short).
    ///
    /// The desktop's solid gate uses it so a queued `Planned` request (the only one that
    /// carries a `Design`, hence the facet label tables) survives a later camera or
    /// overlay request: the merge folds the newer request into it.
    pub fn post_merging(
        &self,
        value: T,
        merge: impl FnOnce(T, T) -> T,
        mut enqueue: impl FnMut() -> Result<(), EnqueueError>,
    ) -> Option<Retry> {
        let ticket = self.offer(value, merge)?;
        let mut refused_at = None;
        while let Err(error) = enqueue() {
            match self.after_failure(ticket, error, &mut refused_at) {
                Next::Again => {}
                Next::Later => return Some(Retry::first(ticket)),
                Next::Done => break,
            }
        }
        None
    }

    /// Stores the payload; the ticket when the caller has to queue the closure.
    fn offer(&self, value: T, merge: impl FnOnce(T, T) -> T) -> Option<u64> {
        let mut state = self.lock();
        state.posts += 1;
        let ticket = state.posts;
        if state.closed {
            return None;
        }
        let merged = match state.slot.take() {
            Some(queued) => merge(queued, value),
            None => value,
        };
        state.slot = Some(merged);
        if state.owner.is_some() {
            return None;
        }
        state.owner = Some(ticket);
        drop(state);
        Some(ticket)
    }

    /// Settles a failed enqueue of the post `ticket`.
    /// `refused_at` is the number of posts seen at the previous refusal: the first refusal is
    /// retried at once, a later one only when a newer payload arrived since; otherwise the
    /// retry waits.
    fn after_failure(
        &self,
        ticket: u64,
        error: EnqueueError,
        refused_at: &mut Option<u64>,
    ) -> Next {
        if error == EnqueueError::Closed {
            self.close();
            return Next::Done;
        }
        let state = self.lock();
        if state.owner != Some(ticket) {
            return Next::Done;
        }
        let newest = state.posts;
        drop(state);
        if refused_at.is_none_or(|seen| newest > seen) {
            *refused_at = Some(newest);
            Next::Again
        } else {
            Next::Later
        }
    }

    /// Retires everything waiting: the queue takes nothing any more.
    fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.owner = None;
        let retired = state.slot.take();
        drop(state);
        drop(retired);
    }

    /// Called from inside the queued closure before real work: ends the pending state (so a
    /// later post queues the next closure) and takes the latest payload, which may be newer
    /// than the one that caused this closure to be queued. `None` only if called without a
    /// matching prior post.
    pub fn take(&self) -> Option<T> {
        let mut state = self.lock();
        state.owner = None;
        state.slot.take()
    }

    /// Looks at the payload queued right now without taking it: `look` runs on it while the
    /// slot is locked, so keep it short. `None` when nothing is queued.
    ///
    /// A worker that has just finished a job uses this to tell whether a newer one is already
    /// waiting behind it (and so whether work only the older job needs is worth doing).
    pub fn peek<R>(&self, look: impl FnOnce(&T) -> R) -> Option<R> {
        self.lock().slot.as_ref().map(look)
    }

    /// The number of post calls made so far, including coalesced ones. Exposed for
    /// tests only.
    #[cfg(test)]
    pub fn posts(&self) -> u64 {
        self.lock().posts
    }

    /// Whether a redraw is currently pending.
    #[cfg(any(test, feature = "ui-harness"))]
    pub fn is_pending(&self) -> bool {
        self.lock().owner.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Posts `value` to a queue that takes every closure; whether one was queued.
    fn post_to_open_queue<T>(gate: &RedrawGate<T>, value: T) -> bool {
        let mut queued = false;
        let retry = gate.post(value, || {
            queued = true;
            Ok(())
        });
        assert!(retry.is_none(), "an open queue needs no retry");
        queued
    }

    /// [`post_to_open_queue`] through [`RedrawGate::post_merging`].
    fn merge_to_open_queue<T>(
        gate: &RedrawGate<T>,
        value: T,
        merge: impl FnOnce(T, T) -> T,
    ) -> bool {
        let mut queued = false;
        gate.post_merging(value, merge, || {
            queued = true;
            Ok(())
        });
        queued
    }

    /// The queue of a post that has to ride on the pending closure: it must not be asked.
    fn not_asked() -> Result<(), EnqueueError> {
        unreachable!("a closure is already pending, or the gate is closed")
    }

    /// Runs `closures` queued closures; what each one took.
    fn drain<T>(gate: &RedrawGate<T>, closures: usize) -> Vec<Option<T>> {
        (0..closures).map(|_| gate.take()).collect()
    }

    #[test]
    fn first_submit_must_enqueue() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 1));
        assert!(gate.is_pending());
    }

    #[test]
    fn a_second_submit_before_take_must_not_enqueue_again() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 1));
        assert!(
            !post_to_open_queue(&gate, 2),
            "a closure is already pending -- must not enqueue a second one"
        );
        assert!(
            !post_to_open_queue(&gate, 3),
            "still pending -- must not enqueue a third one either"
        );
    }

    #[test]
    fn every_post_is_counted_also_when_coalesced() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        post_to_open_queue(&gate, 1);
        post_to_open_queue(&gate, 2);
        post_to_open_queue(&gate, 3);
        assert_eq!(
            gate.posts(),
            3,
            "every post is counted, not just the ones that enqueue"
        );
    }

    #[test]
    fn take_returns_the_latest_value_not_the_first_one() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 1));
        assert!(!post_to_open_queue(&gate, 2), "coalesced");
        assert!(!post_to_open_queue(&gate, 3), "coalesced");

        assert_eq!(
            gate.take(),
            Some(3),
            "the one closure that does run must see the LATEST payload, not the one \
             that originally caused it to be enqueued"
        );
    }

    #[test]
    fn submit_merging_into_an_empty_gate_behaves_like_submit() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        let merged = |_: u32, _: u32| unreachable!("nothing was queued");
        assert!(merge_to_open_queue(&gate, 7, merged));
        assert_eq!(gate.take(), Some(7));
    }

    #[test]
    fn submit_merging_lets_the_merge_keep_the_queued_payload() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 100));
        // Keep the queued value and fold the newer one into it.
        assert!(!merge_to_open_queue(&gate, 5, |queued, newer| queued + newer));
        assert!(!merge_to_open_queue(&gate, 1, |queued, newer| queued + newer));
        assert_eq!(gate.posts(), 3);
        assert_eq!(gate.take(), Some(106), "one closure, one merged payload");
        assert!(!gate.is_pending());
    }

    #[test]
    fn take_clears_pending_so_a_later_submit_can_enqueue_again() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 1));
        assert!(gate.is_pending());
        gate.take();
        assert!(!gate.is_pending());
        assert!(
            post_to_open_queue(&gate, 2),
            "pending was cleared, a fresh closure may be queued"
        );
    }

    /// B is merged into A's pending slot, then A's enqueue is refused. With
    /// no further post, one closure is queued and it delivers B. Fails when the refusal only
    /// releases the pending flag (no closure is ever queued for B), when B is dropped with A,
    /// and when B is delivered twice.
    #[test]
    fn a_payload_merged_into_a_refused_post_is_delivered_once() {
        let gate: RedrawGate<&str> = RedrawGate::new();
        let (mut attempts, mut queued) = (0, 0);
        gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 2, "one retry, no spinning");
            if attempts == 1 {
                gate.post("B", not_asked);
                return Err(EnqueueError::Refused);
            }
            queued += 1;
            Ok(())
        });
        assert_eq!((attempts, queued), (2, 1));
        assert_eq!(drain(&gate, queued), [Some("B")]);
        assert_eq!(gate.take(), None, "nothing is left waiting");
        assert!(!gate.is_pending());

        // The control: the same overlap on a queue that takes A's closure.
        let mut queued = 0;
        gate.post("A", || {
            gate.post("B", not_asked);
            queued += 1;
            Ok(())
        });
        assert_eq!(queued, 1);
        assert_eq!(drain(&gate, queued), [Some("B")]);
    }

    /// A newer payload that arrives while the retry is being refused gets
    /// its own attempt. Fails when the post retries only once whatever arrived meanwhile.
    #[test]
    fn a_payload_arriving_during_a_refused_retry_is_still_delivered() {
        let gate: RedrawGate<&str> = RedrawGate::new();
        let (mut attempts, mut queued) = (0, 0);
        gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 3, "one attempt per newer payload, no spinning");
            match attempts {
                1 => {
                    gate.post("B", not_asked);
                }
                2 => {
                    gate.post("C", not_asked);
                }
                _ => {
                    queued += 1;
                    return Ok(());
                }
            }
            Err(EnqueueError::Refused)
        });
        assert_eq!((attempts, queued), (3, 1));
        assert_eq!(drain(&gate, queued), [Some("C")]);
        assert!(!gate.is_pending());
    }

    /// A queue that keeps refusing is asked twice, then left alone; the closure stays pending
    /// with the returned retry. Fails when the post spins, or releases the pending state (the
    /// waiting payload would be queued by nobody).
    #[test]
    fn a_queue_that_keeps_refusing_is_asked_twice_and_hands_the_retry_on() {
        let gate: RedrawGate<&str> = RedrawGate::new();
        let mut attempts = 0;
        let retry = gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 2, "no spinning");
            Err(EnqueueError::Refused)
        });
        assert_eq!(attempts, 2);
        assert!(retry.is_some());
        assert!(gate.is_pending());
        assert!(!post_to_open_queue(&gate, "B"), "B rides on the retry");
        assert_eq!(gate.peek(|waiting| *waiting), Some("B"));
    }

    /// A closed queue retires everything waiting, is asked once, and is
    /// never asked again. Fails when the closed queue is retried, when B stays stranded, or
    /// when a later post tries the dead queue.
    #[test]
    fn a_closed_queue_retires_everything_and_is_never_asked_again() {
        let gate: RedrawGate<&str> = RedrawGate::new();
        let mut attempts = 0;
        gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 1, "a closed queue is not retried");
            gate.post("B", not_asked);
            Err(EnqueueError::Closed)
        });
        assert_eq!(attempts, 1);
        assert!(!gate.is_pending(), "no stranded ownership");
        assert_eq!(gate.take(), None, "A and B are retired");
        gate.post("C", not_asked);
        assert_eq!(gate.take(), None);
    }

    /// The refusal of an old post arrives after a newer one owns the
    /// pending closure. The newer payload and its closure survive and the old post does not
    /// retry. Fails when the cleanup releases whatever is pending.
    #[test]
    fn an_old_refusal_leaves_a_newer_pending_closure_alone() {
        let gate: RedrawGate<&str> = RedrawGate::new();
        let mut attempts = 0;
        gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 1, "A no longer owns anything to retry");
            assert_eq!(gate.take(), Some("A"), "A's closure ran");
            assert!(post_to_open_queue(&gate, "B"), "B is the new owner");
            Err(EnqueueError::Refused)
        });
        assert_eq!(attempts, 1);
        assert!(gate.is_pending(), "B's closure is still the pending one");
        assert_eq!(drain(&gate, 1), [Some("B")]);
    }

    /// Only a terminated event loop is terminal.
    #[test]
    fn only_a_terminated_event_loop_closes_the_gate() {
        assert_eq!(
            EnqueueError::from(slint::EventLoopError::EventLoopTerminated),
            EnqueueError::Closed
        );
        assert_eq!(
            EnqueueError::from(slint::EventLoopError::NoEventLoopProvider),
            EnqueueError::Refused
        );
    }

    /// A post that arrives while the gate is locked (a take or
    /// peek in progress) waits for it and then sees the state the lock holder left: the
    /// pending closure is still pending, so it must not enqueue a second one, and the
    /// closure delivers the newest payload. The ordering is forced by the locked `peek`
    /// (the submitter has started before the lock is released); the assertions hold for
    /// every schedule of a correct gate.
    #[test]
    fn a_submit_during_a_locked_section_does_not_queue_a_second_closure() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, 1));
        let started = AtomicBool::new(false);
        let queued = std::thread::scope(|scope| {
            let submitter = scope.spawn(|| {
                started.store(true, Ordering::Release);
                post_to_open_queue(&gate, 2)
            });
            gate.peek(|_| {
                while !started.load(Ordering::Acquire) {
                    std::hint::spin_loop();
                }
                assert!(!submitter.is_finished(), "the post waits for the lock");
            });
            submitter.join().expect("the submitter finished")
        });
        assert!(!queued, "the first closure is still pending");
        assert_eq!(
            gate.take(),
            Some(2),
            "that closure delivers the newest payload"
        );
        assert_eq!(gate.take(), None, "and no second closure has a payload");
    }

    #[test]
    fn take_on_an_empty_gate_returns_none() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert_eq!(gate.take(), None);
    }

    /// A worker that has just finished a job can see whether a newer one is queued, without
    /// taking it from the queue.
    #[test]
    fn peek_shows_the_queued_payload_and_leaves_it_there() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        assert_eq!(gate.peek(|queued| *queued), None, "nothing queued yet");
        post_to_open_queue(&gate, 1);
        post_to_open_queue(&gate, 2);
        assert_eq!(gate.peek(|queued| *queued), Some(2), "the latest one");
        assert_eq!(
            gate.peek(|queued| *queued),
            Some(2),
            "peeking takes nothing"
        );
        assert_eq!(gate.take(), Some(2));
        assert_eq!(gate.peek(|queued| *queued), None, "taken");
    }

    #[test]
    fn a_burst_of_n_submits_coalesces_to_exactly_one_pending_closure() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        let mut enqueued = 0;
        for i in 0..50 {
            if post_to_open_queue(&gate, i) {
                enqueued += 1;
            }
        }
        assert_eq!(enqueued, 1, "only the first of a burst may enqueue");
        assert_eq!(
            gate.take(),
            Some(49),
            "and it must see the last value submitted"
        );
    }

    #[test]
    fn a_second_burst_after_take_enqueues_exactly_once_more() {
        let gate: RedrawGate<u32> = RedrawGate::new();
        for i in 0..10 {
            post_to_open_queue(&gate, i);
        }
        gate.take();
        let mut enqueued = 0;
        for i in 10..20 {
            if post_to_open_queue(&gate, i) {
                enqueued += 1;
            }
        }
        assert_eq!(enqueued, 1);
        assert_eq!(gate.take(), Some(19));
    }

    /// `T = ()` is the shape of a pure signal with no payload, as the preview-cache version
    /// bump uses it.
    #[test]
    fn works_as_a_pure_signal_with_a_unit_payload() {
        let gate: RedrawGate<()> = RedrawGate::new();
        assert!(post_to_open_queue(&gate, ()));
        assert!(!post_to_open_queue(&gate, ()), "coalesced");
        assert_eq!(gate.take(), Some(()));
        assert!(post_to_open_queue(&gate, ()), "pending was cleared");
    }
}
