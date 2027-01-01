//! How the coordinator of the current endpoint did in this session.
//!
//! A coordinator that gave up a lane is not asked again for a pause that doubles with each
//! further failure; a delivered sample or picture ends the pause.

use crate::bridge::remote::remote_render::Down;
use std::time::{Duration, Instant};

/// The pause after the first lane that gave up.
const FIRST_PAUSE: Duration = Duration::from_secs(5);
/// The longest pause, however often it failed.
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
/// How often the pause doubles before it has passed [`LONGEST_PAUSE`].
const MOST_DOUBLINGS: u32 = 4;

/// How the coordinator of the current endpoint did in this session.
#[derive(Debug, Default)]
pub(super) struct CoordinatorHealth {
    /// The lanes that gave up since the last delivery.
    failures: u32,
    /// Why and when the last one gave up.
    down: Option<(Down, Instant)>,
}

impl CoordinatorHealth {
    /// The pause that follows the last failure.
    fn pause(&self) -> Duration {
        let doublings = self.failures.saturating_sub(1).min(MOST_DOUBLINGS);
        (FIRST_PAUSE * (1_u32 << doublings)).min(LONGEST_PAUSE)
    }

    /// Whether a settle may ask it at `now`.
    pub(super) fn may_ask(&self, now: Instant) -> bool {
        self.down
            .is_none_or(|(_, since)| now.saturating_duration_since(since) >= self.pause())
    }

    /// A lane gave up. Whether that is news: it was fine before, or was down for another cause.
    pub(super) fn gave_up(&mut self, cause: Down, now: Instant) -> bool {
        let news = self.cause() != Some(cause);
        self.failures = self.failures.saturating_add(1);
        self.down = Some((cause, now));
        news
    }

    /// A sample or a picture arrived.
    pub(super) fn delivered(&mut self) {
        *self = Self::default();
    }

    /// Why it is taken to be of no use, until it delivers again.
    pub(super) const fn cause(&self) -> Option<Down> {
        match self.down {
            Some((cause, _)) => Some(cause),
            None => None,
        }
    }

    /// The coordinator answered outside the live view; `renders` says whether it can render now.
    /// A request it ended with an error is not explained by a greeting, so that cause stays.
    pub(super) fn reached(&mut self, renders: bool) {
        match self.cause() {
            Some(Down::NoAnswer) => self.delivered(),
            Some(Down::NoCapacity) if renders => self.delivered(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pause doubles up to a minute, and a delivery ends it.
    #[test]
    fn the_pause_grows_to_a_minute_and_ends_with_a_delivery() {
        let mut t = Instant::now();
        let mut health = CoordinatorHealth::default();
        assert!(health.may_ask(t), "never failed");
        for (index, seconds) in [5, 10, 20, 40, 60, 60, 60].into_iter().enumerate() {
            assert_eq!(health.gave_up(Down::NoAnswer, t), index == 0, "news {index}");
            let pause = Duration::from_secs(seconds);
            let just_before = Duration::from_millis(seconds * 1000 - 1);
            assert!(!health.may_ask(t + just_before), "{index}");
            assert!(health.may_ask(t + pause), "{index}");
            t += pause;
        }
        assert_eq!(health.cause(), Some(Down::NoAnswer), "the pause ending changes nothing");
        assert!(health.gave_up(Down::NoCapacity, t), "another cause");
        health.delivered();
        assert_eq!(health.cause(), None);
        assert!(health.gave_up(Down::NoCapacity, t), "after a delivery");
        assert!(!health.may_ask(t + Duration::from_millis(4999)));
        assert!(health.may_ask(t + Duration::from_secs(5)));
    }

    #[test]
    fn a_successful_test_connection_ends_the_pause() {
        let t = Instant::now();
        let rows = [
            (Down::NoAnswer, false, true),
            (Down::NoAnswer, true, true),
            (Down::NoCapacity, false, false),
            (Down::NoCapacity, true, true),
            (Down::Request, true, false),
        ];
        for (cause, renders, asks) in rows {
            let mut health = CoordinatorHealth::default();
            health.gave_up(cause, t);
            health.reached(renders);
            assert_eq!(health.may_ask(t), asks, "{cause:?} {renders}");
        }
        let mut fine = CoordinatorHealth::default();
        fine.reached(true);
        assert!(fine.may_ask(t));
    }
}
