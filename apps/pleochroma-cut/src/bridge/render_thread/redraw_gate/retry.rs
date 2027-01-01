//! Getting a pending closure queued after the queue refused it: later attempts with a growing,
//! bounded wait, on a thread of their own.

use std::{sync::Arc, time::Duration};

use super::{EnqueueError, RedrawGate};
use crate::gui::thread_start::start_thread;

/// The wait before the first later attempt; it doubles with every refusal.
const FIRST_DELAY: Duration = Duration::from_millis(10);
/// The longest wait between two attempts.
const LONGEST_DELAY: Duration = Duration::from_secs(1);
/// After this many refused later attempts the gate gives the pending state up.
const MOST_ATTEMPTS: u32 = 32;

/// The duty to get the pending closure of one post queued.
#[derive(Debug, Clone, Copy)]
pub struct Retry {
    ticket: u64,
    refusals: u32,
}

impl Retry {
    pub(super) const fn first(ticket: u64) -> Self {
        Self {
            ticket,
            refusals: 0,
        }
    }

    /// How long to wait before the next attempt.
    #[must_use]
    pub fn delay(&self) -> Duration {
        FIRST_DELAY
            .saturating_mul(1 << self.refusals.min(7))
            .min(LONGEST_DELAY)
    }
}

impl<T> RedrawGate<T> {
    /// Makes one later attempt; the retry to make next, `None` when nothing is left to do.
    ///
    /// A retry whose post no longer owns the pending closure asks nothing and changes nothing.
    pub fn retry(
        &self,
        retry: Retry,
        enqueue: impl FnOnce() -> Result<(), EnqueueError>,
    ) -> Option<Retry> {
        if self.lock().owner != Some(retry.ticket) {
            return None;
        }
        match enqueue() {
            Ok(()) => None,
            Err(EnqueueError::Closed) => {
                self.close();
                None
            }
            Err(EnqueueError::Refused) if retry.refusals + 1 < MOST_ATTEMPTS => Some(Retry {
                refusals: retry.refusals + 1,
                ..retry
            }),
            Err(EnqueueError::Refused) => {
                tracing::warn!("the window refuses redraws; the next one asks again");
                self.release(retry.ticket);
                None
            }
        }
    }

    /// Gives the pending state up if `ticket` still holds it; the payload stays.
    fn release(&self, ticket: u64) {
        let mut state = self.lock();
        if state.owner == Some(ticket) {
            state.owner = None;
        }
    }
}

/// Makes the attempts of `first`, calling `wait` before each, until none is left.
fn drive<T>(
    gate: &RedrawGate<T>,
    first: Retry,
    mut enqueue: impl FnMut() -> Result<(), EnqueueError>,
    mut wait: impl FnMut(Duration),
) {
    let mut next = Some(first);
    while let Some(retry) = next {
        wait(retry.delay());
        next = gate.retry(retry, &mut enqueue);
    }
}

/// Runs the later attempts of `first` on a thread of their own, so no caller waits.
pub fn retry_in_background<T: Send + 'static>(
    gate: &Arc<RedrawGate<T>>,
    first: Retry,
    enqueue: impl FnMut() -> Result<(), EnqueueError> + Send + 'static,
) {
    let owned = Arc::clone(gate);
    let started = start_thread("redraw-retry", move || {
        drive(&owned, first, enqueue, std::thread::sleep);
    });
    if let Err(error) = started {
        tracing::warn!(%error, "no thread to retry a redraw");
        gate.release(first.ticket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;

    fn not_asked() -> Result<(), EnqueueError> {
        unreachable!("this attempt must not reach the queue")
    }

    const fn refused() -> Result<(), EnqueueError> {
        Err(EnqueueError::Refused)
    }

    /// A is offered, B is merged into it while the queue refuses, and the queue refuses twice.
    fn refused_with_b_waiting() -> (RedrawGate<&'static str>, Retry) {
        let gate = RedrawGate::new();
        let mut attempts = 0;
        let retry = gate.post("A", || {
            attempts += 1;
            assert!(attempts <= 2, "no spinning");
            if attempts == 1 {
                gate.post("B", not_asked);
            }
            refused()
        });
        assert_eq!(attempts, 2);
        (gate, retry.expect("the delivery is still owed"))
    }

    /// Fails when the second refusal releases the pending state: no third post ever comes, so
    /// nobody would queue a closure for B.
    #[test]
    fn the_newest_payload_is_delivered_by_a_later_attempt_without_another_post() {
        let (gate, retry) = refused_with_b_waiting();
        assert!(gate.is_pending());
        let mut queued = 0;
        let next = gate.retry(retry, || {
            queued += 1;
            Ok(())
        });
        assert!(next.is_none());
        assert_eq!(queued, 1);
        assert_eq!(gate.take(), Some("B"));
        assert_eq!(gate.take(), None, "A is gone and B is delivered once");
        assert!(!gate.is_pending());
    }

    #[test]
    fn a_payload_posted_while_waiting_replaces_the_one_owed() {
        let (gate, retry) = refused_with_b_waiting();
        assert!(gate.post("C", not_asked).is_none(), "C rides on the retry");
        assert!(gate.retry(retry, || Ok(())).is_none());
        assert_eq!(gate.take(), Some("C"));
    }

    #[test]
    fn an_old_retry_leaves_a_newer_owner_alone() {
        let (gate, retry) = refused_with_b_waiting();
        assert_eq!(gate.take(), Some("B"));
        let mut queued = 0;
        gate.post("D", || {
            queued += 1;
            Ok(())
        });
        assert!(gate.retry(retry, not_asked).is_none());
        assert_eq!(queued, 1);
        assert!(gate.is_pending(), "the closure of D is still pending");
        assert_eq!(gate.take(), Some("D"));
    }

    #[test]
    fn a_queue_that_closes_during_a_retry_retires_the_payload() {
        let (gate, retry) = refused_with_b_waiting();
        assert!(gate.retry(retry, || Err(EnqueueError::Closed)).is_none());
        assert!(!gate.is_pending());
        assert_eq!(gate.take(), None);
        assert!(gate.post("C", not_asked).is_none());
    }

    #[test]
    fn the_wait_grows_to_a_bound_and_the_attempts_end() {
        let (gate, retry) = refused_with_b_waiting();
        let mut waits = Vec::new();
        let mut attempts = 0;
        drive(
            &gate,
            retry,
            || {
                attempts += 1;
                refused()
            },
            |delay| waits.push(delay),
        );
        assert_eq!(u32::try_from(attempts), Ok(MOST_ATTEMPTS));
        assert_eq!(waits.len(), attempts);
        assert_eq!(waits[0], FIRST_DELAY);
        assert_eq!(waits[1], 2 * FIRST_DELAY);
        assert_eq!(waits.last(), Some(&LONGEST_DELAY));
        assert!(waits.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(!gate.is_pending(), "the next post asks again");
        assert_eq!(gate.peek(|waiting| *waiting), Some("B"));
    }

    /// Fails when a refused retry thread leaves the gate pending: no later post would queue a
    /// closure any more.
    #[test]
    fn a_refused_retry_thread_releases_the_pending_state() {
        let (gate, retry) = refused_with_b_waiting();
        let gate = Arc::new(gate);
        let fault = refuse_next_thread("redraw-retry");
        retry_in_background(&gate, retry, not_asked);
        assert!(fault.reached());
        assert!(!gate.is_pending());
        assert_eq!(gate.peek(|waiting| *waiting), Some("B"));
        let mut queued = 0;
        let next = gate.post("C", || {
            queued += 1;
            Ok(())
        });
        assert!(next.is_none());
        assert_eq!(queued, 1);
        assert_eq!(gate.take(), Some("C"));
    }

    #[test]
    fn the_background_attempts_deliver_the_payload() {
        let (gate, retry) = refused_with_b_waiting();
        let gate = Arc::new(gate);
        let (queued, landed) = std::sync::mpsc::channel();
        retry_in_background(&gate, retry, move || {
            queued.send(()).map_err(|_| EnqueueError::Closed)
        });
        landed
            .recv_timeout(Duration::from_secs(30))
            .expect("the closure is queued");
        assert_eq!(gate.take(), Some("B"));
    }
}
