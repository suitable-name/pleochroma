//! The claims of pairing links that are on the network, which quitting waits for.
//!
//! A claim redeems a one-time code at the coordinator. Once the code is used up, what came back
//! has to be written, so the quit sequence ([`crate::gui::app::session_end::shut_down`]) waits
//! for every claim in flight before it closes the write queue the save goes to, for at most
//! [`CLAIM_CLOSE_WAIT`]. A claim that has not redeemed when the quit begins is not made
//! ([`Claims::is_closing`]).

use crate::blocks::lock::{lock, wait_timeout_while};
use pleochroma_net::enroll::{CLAIM_ANY_CONNECT_TIMEOUT, CLAIM_TOTAL_TIMEOUT};
use std::{
    sync::{Arc, Condvar, Mutex},
    time::Duration,
};

/// The longest `enroll::claim_any` takes: the connect timeout of an address, then the limit of
/// the handshake and the exchange. It returns by then whatever the addresses do.
pub const CLAIM_CLOSE_WAIT: Duration =
    CLAIM_ANY_CONNECT_TIMEOUT.saturating_add(CLAIM_TOTAL_TIMEOUT);

/// What the handles of the claims share.
struct State {
    /// The claims between [`Claims::begin`] and the drop of their [`PendingClaim`].
    running: u32,
    /// The quit has begun.
    closing: bool,
    /// How long [`Claims::close`] waits.
    wait: Duration,
}

/// The claims of one window; its clones share them.
#[derive(Clone)]
pub struct Claims(Arc<(Mutex<State>, Condvar)>);

/// One claim in flight. Drop it once what the claim brought is queued to be written.
pub struct PendingClaim(Claims);

impl Claims {
    /// No claim in flight.
    #[must_use]
    pub fn new() -> Self {
        let state = State {
            running: 0,
            closing: false,
            wait: CLAIM_CLOSE_WAIT,
        };
        Self(Arc::new((Mutex::new(state), Condvar::new())))
    }

    /// Notes a claim that begins; `None` once the quit has begun.
    #[must_use]
    pub fn begin(&self) -> Option<PendingClaim> {
        let mut state = lock(&self.0.0);
        if state.closing {
            return None;
        }
        state.running += 1;
        drop(state);
        Some(PendingClaim(self.clone()))
    }

    /// Whether the quit has begun: no code is redeemed any more.
    #[must_use]
    pub fn is_closing(&self) -> bool {
        lock(&self.0.0).closing
    }

    /// Begins the quit and waits until no claim is in flight, for at most
    /// [`CLAIM_CLOSE_WAIT`]. Returns whether none is left.
    pub fn close(&self) -> bool {
        let (state, changed) = &*self.0;
        let wait = lock(state).wait;
        // The flag is raised under the lock the first look takes, so no claim begins or ends
        // unseen between the flag and the wait.
        let (state, _) = wait_timeout_while(changed, lock(state), wait, |state| {
            state.closing = true;
            state.running > 0
        });
        let done = state.running == 0;
        drop(state);
        if !done {
            tracing::warn!("closing while a pairing code is still being redeemed");
        }
        done
    }

    /// Makes [`Self::close`] wait at most `wait`, so a check of a claim that never answers
    /// does not take the whole bound.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_close_wait(&self, wait: Duration) {
        lock(&self.0.0).wait = wait;
    }
}

impl Default for Claims {
    fn default() -> Self {
        Self::new()
    }
}

impl PendingClaim {
    /// Whether the quit has begun since this claim did.
    #[must_use]
    pub fn is_closing(&self) -> bool {
        self.0.is_closing()
    }
}

impl Drop for PendingClaim {
    fn drop(&mut self) {
        let (state, changed) = &*self.0.0;
        let mut guard = lock(state);
        guard.running = guard.running.saturating_sub(1);
        drop(guard);
        changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::thread_start::spawn_named;
    use std::{sync::mpsc, thread};

    /// The bound is the one of the claim itself. Fails when the quit waits a number of its
    /// own.
    #[test]
    fn the_wait_is_the_bound_of_a_claim() {
        assert_eq!(
            CLAIM_CLOSE_WAIT,
            CLAIM_ANY_CONNECT_TIMEOUT + CLAIM_TOTAL_TIMEOUT
        );
    }

    /// Closing waits for a claim in flight and takes no new one. Fails when the close returns
    /// while the claim still runs.
    #[test]
    fn a_close_waits_for_the_claim_in_flight() {
        let claims = Claims::new();
        let pending = claims.begin().expect("open");
        let (done, ended) = mpsc::channel();
        let closing = claims.clone();
        let closer = spawn_named("closer", move || {
            let _ = done.send(closing.close());
        })
        .expect("the system starts the thread");
        while !claims.is_closing() {
            thread::yield_now();
        }
        assert!(claims.begin().is_none(), "a claim began during the quit");
        assert!(ended.try_recv().is_err(), "the close did not wait");
        drop(pending);
        assert_eq!(ended.recv_timeout(Duration::from_secs(10)), Ok(true));
        closer.join().expect("the closer ends");
    }

    /// A claim that never ends does not hold the close longer than its wait.
    #[test]
    fn a_close_gives_up_after_its_wait() {
        let claims = Claims::new();
        claims.set_close_wait(Duration::from_millis(50));
        let pending = claims.begin().expect("open");
        assert!(!claims.close(), "the claim in flight counted as done");
        drop(pending);
        assert!(claims.close());
    }
}
