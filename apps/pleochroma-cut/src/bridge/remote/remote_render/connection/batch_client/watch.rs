//! [`BatchWatch`]: the progress and wall-clock deadlines of a batch connection.

use crate::bridge::preview_wait::{
    PREVIEW_PROGRESS_STALL, PREVIEW_REMOTE_MAX_WALL, PreparingClock, RemoteShortfall, WorkCount,
};
use std::time::{Duration, Instant};

/// The wall-clock allowance of a batch of `items` pictures:
/// [`PREVIEW_REMOTE_MAX_WALL`] per picture.
#[must_use]
pub fn batch_wall(items: usize) -> Duration {
    PREVIEW_REMOTE_MAX_WALL.saturating_mul(u32::try_from(items.max(1)).unwrap_or(u32::MAX))
}

/// A connection's progress and wall-clock deadlines.
///
/// "Progress" is any item event or a heartbeat whose traced samples or finished rows grew --
/// never a bare repeated heartbeat, which is exactly what a wedged worker sends. The wall clock
/// is per batch and starts when the batch reaches the front of the worker's queue, so a
/// batch waiting behind its predecessor is not charged for the wait.
#[derive(Debug, Clone)]
pub struct BatchWatch {
    last_progress: Instant,
    work: WorkCount,
    front_started: Instant,
    front_wall: Duration,
    preparing: PreparingClock,
}

impl BatchWatch {
    /// Starts watching a front batch of `items` pictures at `now`.
    #[must_use]
    pub fn new(now: Instant, items: usize) -> Self {
        Self {
            last_progress: now,
            work: WorkCount::default(),
            front_started: now,
            front_wall: batch_wall(items),
            preparing: PreparingClock::new(now),
        }
    }

    /// An item event (progress, picture, failure) or a batch end arrived.
    pub const fn item_event(&mut self, now: Instant) {
        self.last_progress = now;
        self.preparing.advanced();
    }

    /// A heartbeat carrying the worker's traced-sample and finished-row totals arrived.
    pub const fn heartbeat(&mut self, samples_done: u32, rows_done: u64, now: Instant) {
        if self.work.advance(samples_done, rows_done) {
            self.last_progress = now;
            self.preparing.advanced();
        }
    }

    /// The worker reported `Preparing`. Before the first progress of the front batch the worker
    /// builds its shader cache: the stall clock restarts and the time is credited back to the
    /// batch's allowance, at most `PREVIEW_PREPARING_MAX` of it. After that the report restarts
    /// nothing.
    pub fn preparing(&mut self, now: Instant) {
        if self.preparing.preparing(now) {
            self.last_progress = now;
        }
    }

    /// The next batch of `items` pictures became the front one at `now`.
    pub fn next_front(&mut self, now: Instant, items: usize) {
        self.front_started = now;
        self.front_wall = batch_wall(items);
        self.last_progress = now;
        self.preparing = PreparingClock::new(now);
    }

    /// `Some(shortfall)` once the worker has not advanced for [`PREVIEW_PROGRESS_STALL`] or
    /// the front batch has outlived its wall allowance.
    #[must_use]
    pub fn verdict(&self, now: Instant) -> Option<RemoteShortfall> {
        let elapsed = now
            .saturating_duration_since(self.front_started)
            .saturating_sub(self.preparing.credit());
        if elapsed > self.front_wall {
            return Some(RemoteShortfall::WallClock {
                samples_done: self.work.samples(),
                elapsed,
            });
        }
        if let Some(preparing_for) = self.preparing.stuck_for(now) {
            return Some(RemoteShortfall::PreparingStuck { preparing_for });
        }
        let stalled_for = now.saturating_duration_since(self.last_progress);
        (stalled_for > PREVIEW_PROGRESS_STALL).then_some(RemoteShortfall::Stalled {
            samples_done: self.work.samples(),
            stalled_for,
        })
    }
}
