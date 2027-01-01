//! A hand-driven clock: a test moves time with [`ManualClock::advance`] and never waits.

use crate::blocks::clock::Clock;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// A [`Clock`] that stands still until the test advances it. It can be shared between threads
/// (a registry holds it as `Arc<dyn Clock + Send + Sync>`).
pub struct ManualClock {
    now: Mutex<Instant>,
}

impl ManualClock {
    /// A clock standing at the real current time (an `Instant` has no other origin).
    #[must_use]
    pub fn new() -> Self {
        Self {
            now: Mutex::new(Instant::now()),
        }
    }

    /// Moves the clock `by` forward.
    pub fn advance(&self, by: Duration) {
        *crate::blocks::lock::lock(&self.now) += by;
    }
}

impl Default for ManualClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *crate::blocks::lock::lock(&self.now)
    }
}
