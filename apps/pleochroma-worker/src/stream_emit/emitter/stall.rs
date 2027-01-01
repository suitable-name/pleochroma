//! The producer stall watchdog the emitter loop consults every iteration.

use std::time::{Duration, Instant};

/// The instant every stall and wind-down deadline of the emitter reads: the real clock, except
/// in a test that installed a [`test_clock::StepClock`] on its thread.
pub(super) fn now() -> Instant {
    #[cfg(test)]
    {
        if let Some(at) = test_clock::read() {
            return at;
        }
    }
    Instant::now()
}

/// A clock a test installs on its own thread, so a stall window or a wind-down deadline passes
/// by counting reads of [`now`] and not by waiting.
#[cfg(test)]
pub(in crate::stream_emit) mod test_clock {
    use std::{
        cell::Cell,
        time::{Duration, Instant},
    };

    thread_local! {
        /// `(next instant to hand out, how far each read moves it)`; `None` is the real clock.
        static CLOCK: Cell<Option<(Instant, Duration)>> = const { Cell::new(None) };
    }

    /// Installs a frozen clock on this thread (every read returns the same instant) until the
    /// guard drops; [`set_step`] makes it move.
    pub(in crate::stream_emit) struct StepClock;

    impl StepClock {
        pub(in crate::stream_emit) fn frozen() -> Self {
            CLOCK.set(Some((Instant::now(), Duration::ZERO)));
            Self
        }

        /// A clock that moves `step` on every read from the start.
        pub(in crate::stream_emit) fn stepping(step: Duration) -> Self {
            CLOCK.set(Some((Instant::now(), step)));
            Self
        }
    }

    impl Drop for StepClock {
        fn drop(&mut self) {
            CLOCK.set(None);
        }
    }

    /// Makes every later read of this thread's clock move `step` (a no-op without a clock).
    pub(in crate::stream_emit) fn set_step(step: Duration) {
        if let Some((at, _)) = CLOCK.get() {
            CLOCK.set(Some((at, step)));
        }
    }

    pub(super) fn read() -> Option<Instant> {
        let (at, step) = CLOCK.get()?;
        CLOCK.set(Some((at + step, step)));
        Some(at)
    }
}

/// Watches the producer's progress against [`super::StreamSpec::stall_timeout`]: its
/// `samples_done` and the image rows it finished inside the sub-batch it is on.
///
/// The emitter's own `PROGRESS` heartbeat says nothing about the producer, so without
/// this a wedged tracer keeps every client's silence-based liveness deadline satisfied
/// for as long as the connection lives. A CPU sub-batch can run for minutes on a slow scene
/// without adding a sample, but every row it finishes counts, so only a producer that
/// moves neither is reported.
pub(super) struct StallWatch {
    timeout: Option<Duration>,
    progress: (u32, u64),
    since: Instant,
}

impl StallWatch {
    /// A watch that starts its window now; `None` never reports a stall.
    pub(super) fn new(timeout: Option<Duration>) -> Self {
        Self {
            timeout,
            progress: (0, 0),
            since: now(),
        }
    }

    /// Starts the window again: a producer waiting for the graphics card's shader build is not
    /// wedged.
    pub(super) fn restart(&mut self) {
        self.since = now();
    }

    /// Records the latest `(samples_done, rows_done)` (any change restarts the window) and
    /// returns the window once the producer has gone longer than it without a new sample or
    /// a new row.
    pub(super) fn observe(&mut self, progress: (u32, u64)) -> Option<Duration> {
        self.observe_at(progress, now())
    }

    /// How long until the window can first report a stall (a millisecond past its end, so a
    /// wait of that length ends strictly after it); `None` without a window.
    pub(super) fn until_stall(&self, now: Instant) -> Option<Duration> {
        self.timeout.map(|window| {
            (self.since + window)
                .saturating_duration_since(now)
                .saturating_add(Duration::from_millis(1))
        })
    }

    /// [`Self::observe`] at the instant `now`, so a test reads the window without waiting.
    pub(super) fn observe_at(&mut self, progress: (u32, u64), now: Instant) -> Option<Duration> {
        if progress != self.progress {
            self.progress = progress;
            self.since = now;
        }
        self.timeout
            .filter(|window| now.saturating_duration_since(self.since) > *window)
    }

    /// The window starts at `at` (for a test that supplies its own clock).
    #[cfg(test)]
    pub(super) const fn started_at(mut self, at: Instant) -> Self {
        self.since = at;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Duration = Duration::from_secs(120);

    /// A CPU sub-batch that adds no sample for longer than the window but keeps
    /// finishing rows is alive; only a producer that stops moving both is stalled.
    #[test]
    fn rows_finished_inside_a_sub_batch_keep_the_producer_alive() {
        let t0 = Instant::now();
        let mut watch = StallWatch::new(Some(WINDOW)).started_at(t0);
        // 200 s without a sample, a new row every 30 s.
        for step in 1..=6u64 {
            let now = t0 + Duration::from_secs(30 * step);
            assert_eq!(watch.observe_at((0, step), now), None, "row {step}");
        }
        // The rows stop: stalled once the window has passed since the last row.
        let last_row = t0 + Duration::from_secs(180);
        assert_eq!(watch.observe_at((0, 6), last_row + WINDOW), None);
        assert_eq!(
            watch.observe_at((0, 6), last_row + WINDOW + Duration::from_secs(1)),
            Some(WINDOW)
        );
    }

    /// Through the input the loop really reads (`producer_progress` of a `SharedState`):
    /// advancing `rows_done` alone, with `samples_done` fixed, keeps the producer from being
    /// declared stalled across several windows; once the rows stop it is.
    #[test]
    fn the_loops_progress_input_counts_rows_done_alone_as_progress() {
        use crate::stream_emit::tracer::SharedState;
        use std::sync::{Arc, Mutex};

        let state = Arc::new(Mutex::new(SharedState::new(4)));
        let rows = Arc::clone(&state.lock().unwrap().rows_done);
        let t0 = Instant::now();
        let mut watch = StallWatch::new(Some(WINDOW)).started_at(t0);
        for step in 1..=5u64 {
            rows.row_done();
            let now = t0 + Duration::from_secs(100 * step);
            let progress = super::super::producer_progress(&state);
            assert_eq!(progress, (0, step));
            assert_eq!(watch.observe_at(progress, now), None, "row {step}");
        }
        let last = t0 + Duration::from_secs(500);
        let still = super::super::producer_progress(&state);
        assert_eq!(
            watch.observe_at(still, last + WINDOW + Duration::from_secs(1)),
            Some(WINDOW)
        );
    }

    /// A producer queued for processors longer than the window is alive: its signs of life move
    /// the counter the watch reads. Fails when a queued pass counts nothing.
    #[test]
    fn a_producer_queued_for_processors_is_not_stalled() {
        use crate::render_core::row_progress::{RowSink, note_queued};
        use std::sync::atomic::AtomicU64;

        let rows = AtomicU64::new(0);
        let t0 = Instant::now();
        let mut watch = StallWatch::new(Some(WINDOW)).started_at(t0);
        for step in 1..=5u64 {
            note_queued(Some(&rows));
            let now = t0 + Duration::from_secs(100 * step);
            assert_eq!(watch.observe_at((0, rows.rows()), now), None, "{step}");
        }
    }

    /// The window of the old watch (samples only) still applies to a producer without rows.
    #[test]
    fn a_producer_that_moves_neither_samples_nor_rows_is_stalled() {
        let t0 = Instant::now();
        let mut watch = StallWatch::new(Some(WINDOW)).started_at(t0);
        assert_eq!(
            watch.observe_at((3, 0), t0 + Duration::from_secs(100)),
            None
        );
        assert_eq!(
            watch.observe_at((3, 0), t0 + Duration::from_secs(221)),
            Some(WINDOW)
        );
        assert_eq!(
            StallWatch::new(None).observe_at((0, 0), t0 + Duration::from_secs(9999)),
            None,
            "no timeout never stalls"
        );
    }
}
