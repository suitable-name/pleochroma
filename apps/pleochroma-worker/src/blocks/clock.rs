//! The time source of the shared blocks.

use std::time::Instant;

/// A source of the current monotonic time.
///
/// Production code uses [`SystemClock`]; tests pass a hand-driven clock so a deadline or a log
/// interval is crossed without any real waiting.
pub trait Clock {
    /// The current time.
    fn now(&self) -> Instant;
}

/// The real monotonic clock.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
}

impl<C: Clock + ?Sized> Clock for &C {
    fn now(&self) -> Instant {
        (**self).now()
    }
}
