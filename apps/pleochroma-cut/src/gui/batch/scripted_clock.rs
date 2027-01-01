//! A clock for the tests of the dispatchers: a wait moves it on at once and is noted.

use std::{
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// The clock and the waits it was asked for.
pub struct ScriptedClock {
    now: Mutex<Instant>,
    waits: Mutex<Vec<Duration>>,
}

impl ScriptedClock {
    /// A clock that starts now.
    #[must_use]
    pub fn new() -> Self {
        Self {
            now: Mutex::new(Instant::now()),
            waits: Mutex::new(Vec::new()),
        }
    }

    /// The scripted time.
    pub fn now(&self) -> Instant {
        *self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every wait so far.
    pub fn waits(&self) -> Vec<Duration> {
        self.waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Notes `total` and moves the clock on by it, unless `stop` says so.
    pub fn wait(&self, total: Duration, stop: &dyn Fn() -> bool) {
        if stop() {
            return;
        }
        self.waits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(total);
        *self.now.lock().unwrap_or_else(PoisonError::into_inner) += total;
    }
}
