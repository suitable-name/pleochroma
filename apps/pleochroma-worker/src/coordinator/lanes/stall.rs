//! The stall rule of a joined worker: how long it may heartbeat without getting anywhere.
//!
//! A worker's heartbeat (`Progress`) is traffic like any other byte, so a wedged tracer that
//! keeps emitting it would satisfy the liveness deadline forever. [`StallClock`] tells a
//! heartbeat that got somewhere from one that did not. What counts as getting somewhere:
//!
//! - `Progress.samples_done` grew,
//! - `Progress.rows_done` grew (the rows the worker's CPU tracer finished inside a sub-batch
//!   or a batch item that is still running, so a long one is not mistaken for a wedged one; it
//!   grows as well while the worker's tracer is queued for processors),
//! - payload bytes of a `FRAME` or a batch picture arrived (a large picture on a slow link),
//! - the caller says an item or a batch ended ([`StallClock::note_activity`]).
//!
//! The clock never reads the time itself: every call takes the instant, so a test drives it
//! with made-up instants and no sleeps. The window is a field for the same reason.

use std::time::{Duration, Instant};

/// Tracks the last time a worker made progress. See the module docs.
#[derive(Debug, Clone)]
pub(in crate::coordinator) struct StallClock {
    window: Duration,
    /// The highest `samples_done` seen; `None` until the first heartbeat, which arms the clock.
    samples: Option<u32>,
    /// The highest `rows_done` seen.
    rows: u64,
    /// The last time anything counted as progress (or the last restart).
    advanced: Instant,
}

impl StallClock {
    /// A clock that fails a worker after `window` without progress, started at `now`.
    pub(in crate::coordinator) const fn new(window: Duration, now: Instant) -> Self {
        Self {
            window,
            samples: None,
            rows: 0,
            advanced: now,
        }
    }

    /// The window this clock allows.
    pub(in crate::coordinator) const fn window(&self) -> Duration {
        self.window
    }

    /// Starts the window afresh at `now` (a request was just sent to an idle lane).
    pub(in crate::coordinator) const fn restart(&mut self, now: Instant) {
        self.advanced = now;
    }

    /// Records a heartbeat; `true` when it was a genuine advance (and so moved the clock).
    pub(in crate::coordinator) fn note_progress(
        &mut self,
        now: Instant,
        samples_done: u32,
        rows_done: u64,
    ) -> bool {
        let more_samples = self.samples.is_none_or(|seen| samples_done > seen);
        let more_rows = rows_done > self.rows;
        if more_samples {
            self.samples = Some(samples_done);
        }
        if more_rows {
            self.rows = rows_done;
        }
        let advanced = more_samples || more_rows;
        if advanced {
            self.advanced = now;
        }
        advanced
    }

    /// Records something that is progress by itself: an item event, a batch end, or payload
    /// bytes arriving.
    pub(in crate::coordinator) const fn note_activity(&mut self, now: Instant) {
        self.advanced = now;
    }

    /// Arms the clock at `now` if it is not armed yet, without counting anything as progress:
    /// the first byte of a reply starts the window, whatever event it belongs to, so a worker
    /// that never sends a heartbeat (only `PREPARING`, or events of another request) is still
    /// bounded. An armed clock is left alone.
    pub(in crate::coordinator) const fn arm(&mut self, now: Instant) {
        if self.samples.is_none() {
            self.samples = Some(0);
            self.advanced = now;
        }
    }

    /// Whether the clock is armed and the worker then sat still for longer than the window.
    /// A request whose reply has not started is bounded by the ordinary first-reply and
    /// liveness deadlines instead.
    pub(in crate::coordinator) fn is_stalled(&self, now: Instant) -> bool {
        self.samples.is_some() && now.saturating_duration_since(self.advanced) > self.window
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(60);

    fn secs(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }

    /// Only a genuine increase of the samples or of the rows moves the clock; a repeated
    /// heartbeat does not.
    #[test]
    fn only_a_genuine_advance_moves_the_clock() {
        let t0 = Instant::now();
        let mut clock = StallClock::new(WINDOW, t0);
        assert!(clock.note_progress(secs(t0, 1), 10, 0));
        assert!(!clock.note_progress(secs(t0, 2), 10, 0), "a repeat");
        assert!(clock.note_progress(secs(t0, 3), 10, 4), "rows grew");
        assert!(!clock.note_progress(secs(t0, 4), 10, 4), "a repeat");
        assert!(!clock.note_progress(secs(t0, 5), 9, 3), "a lower reading");
        assert!(clock.note_progress(secs(t0, 6), 11, 4), "samples grew");
        assert!(
            !clock.is_stalled(secs(t0, 66)),
            "exactly the window is not over it"
        );
        assert!(clock.is_stalled(secs(t0, 67)));
    }

    /// Before any heartbeat the clock is not armed, however long the wait.
    #[test]
    fn an_unarmed_clock_never_stalls() {
        let t0 = Instant::now();
        let clock = StallClock::new(WINDOW, t0);
        assert!(!clock.is_stalled(secs(t0, 3600)));
    }

    /// Activity (an item event, payload bytes) and a restart push the deadline back.
    #[test]
    fn activity_and_restart_push_the_deadline_back() {
        let t0 = Instant::now();
        let mut clock = StallClock::new(WINDOW, t0);
        assert!(clock.note_progress(t0, 0, 0));
        assert!(clock.is_stalled(secs(t0, 61)));
        clock.note_activity(secs(t0, 61));
        assert!(!clock.is_stalled(secs(t0, 120)));
        clock.restart(secs(t0, 200));
        assert!(!clock.is_stalled(secs(t0, 260)));
        assert!(clock.is_stalled(secs(t0, 261)));
    }

    /// A worker that grows its rows for longer than the window is never failed; one that only
    /// repeats its heartbeat is, once the window has passed.
    #[test]
    fn growing_rows_outlast_the_window_and_a_silent_heartbeat_does_not() {
        let t0 = Instant::now();
        let mut busy = StallClock::new(WINDOW, t0);
        let mut wedged = StallClock::new(WINDOW, t0);
        for s in 1..=300 {
            let now = secs(t0, s);
            busy.note_progress(now, 5, s);
            wedged.note_progress(now, 5, 0);
            assert!(!busy.is_stalled(now), "growing rows at {s} s");
        }
        assert!(wedged.is_stalled(secs(t0, 300)), "no advance for 299 s");
    }

    /// The first byte of any reply arms the clock without counting as progress, so a
    /// worker that never heartbeats is bounded too; arming twice does not move the window.
    #[test]
    fn arming_starts_the_window_once_and_counts_as_no_progress() {
        let t0 = Instant::now();
        let mut clock = StallClock::new(WINDOW, t0);
        clock.arm(secs(t0, 10));
        clock.arm(secs(t0, 50));
        assert!(
            !clock.is_stalled(secs(t0, 70)),
            "exactly the window from the first arm"
        );
        assert!(
            clock.is_stalled(secs(t0, 71)),
            "the second arm moved nothing"
        );
        assert!(
            !clock.note_progress(secs(t0, 72), 0, 0),
            "a zero heartbeat is no advance"
        );
        assert!(clock.is_stalled(secs(t0, 71)));
    }
}
