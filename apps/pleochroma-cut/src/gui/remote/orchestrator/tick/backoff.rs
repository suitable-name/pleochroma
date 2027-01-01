//! The retry policy for a dispatch that is blocked by a condition that may clear on its own
//! (a view with no size yet, a material that does not resolve).
//!
//! Retrying every poll tick forever would spin on a permanent cause. The policy retries with a
//! growing delay a bounded number of times, then stops until the cause changes (the scene
//! generation or the endpoint revision), at which point it starts afresh. Pure: `now` is a
//! parameter.

use std::time::{Duration, Instant};

/// The delay after the first blocked attempt; it doubles with every further one.
pub(super) const BASE_DELAY: Duration = Duration::from_millis(500);

/// Blocked attempts after which the dispatch stops for this cause.
pub(super) const MAX_ATTEMPTS: u32 = 5;

/// What a recorded failure leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BackoffStep {
    /// Try again once the delay has passed ([`DispatchBackoff::ready`]).
    Retry,
    /// Stop until the cause changes; the caller shows the reason once.
    Stop,
}

/// The identity of what a blocked dispatch waits on: scene generation and endpoint revision.
pub(super) type Cause = (u64, u64);

/// Bounded retries with a growing delay, per [`Cause`].
#[derive(Debug, Default)]
pub(super) struct DispatchBackoff {
    cause: Option<Cause>,
    failures: u32,
    retry_at: Option<Instant>,
}

impl DispatchBackoff {
    /// Whether a dispatch for `cause` may be attempted at `now`.
    #[must_use]
    pub(super) fn ready(&self, cause: Cause, now: Instant) -> bool {
        if self.cause != Some(cause) {
            return true;
        }
        self.failures < MAX_ATTEMPTS && self.retry_at.is_none_or(|at| now >= at)
    }

    /// Records a blocked attempt for `cause` at `now`. A different cause starts the count over.
    pub(super) fn record_failure(&mut self, cause: Cause, now: Instant) -> BackoffStep {
        if self.cause != Some(cause) {
            *self = Self {
                cause: Some(cause),
                ..Self::default()
            };
        }
        self.failures += 1;
        if self.failures >= MAX_ATTEMPTS {
            self.retry_at = None;
            return BackoffStep::Stop;
        }
        let delay = BASE_DELAY * 2u32.pow(self.failures - 1);
        self.retry_at = Some(now + delay);
        BackoffStep::Retry
    }

    /// Forgets everything: the dispatch started.
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests;
