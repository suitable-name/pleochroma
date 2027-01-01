//! The deadlines of one request to a coordinator: one rule for every loop of the export that
//! waits for a reply.
//!
//! A request has [`DISPATCH_TIMEOUT`] until it is sent, then [`FIRST_EVENT_TIMEOUT`] until the
//! first sign of life and [`LIVENESS_TIMEOUT`] between two signs. Bytes of a picture or an
//! upload that move count as a sign of life, so no speed of the line is assumed. After a cancel
//! only [`CANCEL_WAIT_TIMEOUT`] counts.

use crate::bridge::remote::remote_render::RemoteUpdate;
use std::time::{Duration, Instant};

/// Idle limit once a request has seen a sign of life. Without it a coordinator that accepted a
/// request and went silent would hang the whole remote lane. Kept separate from the
/// connection's constant of the same value because this is a one-shot request.
const LIVENESS_TIMEOUT: Duration = Duration::from_secs(8);

/// Idle limit before the first sign of life of a request.
///
/// # Why the first wait needs a longer grace
///
/// A calibration probe at 4K can legitimately take longer than [`LIVENESS_TIMEOUT`] to report
/// while still computing, so it must not be taken for a silent coordinator.
const FIRST_EVENT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long to wait for the `DONE { cancelled: true }` after a cancel is sent. A coordinator
/// that never confirms must not hang the export.
pub(super) const CANCEL_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Connection setup has its own budget (including an attempted pooled connection).
/// The first-render-response window starts only once the work has been sent.
pub(super) const DISPATCH_TIMEOUT: Duration = Duration::from_secs(45);

/// The idle deadline of a request that was sent: the longer one until the first sign of life.
#[must_use]
pub(super) const fn liveness_deadline(seen_first_update: bool) -> Duration {
    if seen_first_update {
        LIVENESS_TIMEOUT
    } else {
        FIRST_EVENT_TIMEOUT
    }
}

/// The deadlines of one request: until it is sent, until the first sign of life, between two
/// signs, and after a cancel. Handle a received message first, then ask `overdue`.
#[derive(Debug)]
pub(super) struct ReplyWatch {
    started: Instant,
    resumed: Option<Instant>,
    last_sign: Option<Instant>,
    cancel_sent_at: Option<Instant>,
}

/// Which deadline of a request has passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Overdue {
    /// The request was not sent in time; the time since it started.
    NotSent(Duration),
    /// No sign of life; the time since the last one.
    Silent(Duration),
    /// The cancel was not confirmed in time.
    CancelUnanswered,
}

impl ReplyWatch {
    /// The watch of a request that started at `started`.
    #[must_use]
    pub(super) const fn new(started: Instant) -> Self {
        Self {
            started,
            resumed: None,
            last_sign: None,
            cancel_sent_at: None,
        }
    }

    /// The coordinator was heard at `now`.
    pub(super) const fn sign_of_life(&mut self, now: Instant) {
        self.last_sign = Some(now);
    }

    /// This side sent more (its own share): the wait starts again as after a request.
    pub(super) const fn sent_more(&mut self, now: Instant) {
        self.resumed = Some(now);
        self.last_sign = None;
    }

    /// `true` the first time: the caller sends the cancel then.
    pub(super) const fn cancel_once(&mut self, now: Instant) -> bool {
        if self.cancel_sent_at.is_some() {
            return false;
        }
        self.cancel_sent_at = Some(now);
        true
    }

    /// Whether the cancel was asked for.
    #[must_use]
    pub(super) const fn cancelled(&self) -> bool {
        self.cancel_sent_at.is_some()
    }

    /// The deadline that has passed at `now`, for a request sent at `sent_at` whose connection
    /// last moved bytes of a picture or an upload at `last_transfer`.
    #[must_use]
    pub(super) fn overdue(
        &self,
        sent_at: Option<Instant>,
        last_transfer: Option<Instant>,
        now: Instant,
    ) -> Option<Overdue> {
        if let Some(cancelled) = self.cancel_sent_at {
            return (now.saturating_duration_since(cancelled) >= CANCEL_WAIT_TIMEOUT)
                .then_some(Overdue::CancelUnanswered);
        }
        let Some(sent) = sent_at else {
            let waited = now.saturating_duration_since(self.started);
            return (waited >= DISPATCH_TIMEOUT).then_some(Overdue::NotSent(waited));
        };
        let from = self.resumed.map_or(sent, |resumed| resumed.max(sent));
        let sign = self.last_sign.filter(|at| *at >= from);
        let last = [sign, last_transfer.filter(|at| *at >= from)]
            .into_iter()
            .flatten()
            .fold(from, Instant::max);
        let silent = now.saturating_duration_since(last);
        (silent >= liveness_deadline(sign.is_some())).then_some(Overdue::Silent(silent))
    }
}

/// Whether this update proves that the coordinator works on the request.
#[must_use]
pub(super) const fn is_sign_of_life(update: &RemoteUpdate) -> bool {
    matches!(
        update,
        RemoteUpdate::Frame { .. }
            | RemoteUpdate::Progress { .. }
            | RemoteUpdate::Preparing { .. }
            | RemoteUpdate::Preview { .. }
            | RemoteUpdate::DisplayFrame { .. }
            | RemoteUpdate::FinalImage { .. }
    )
}

#[cfg(test)]
mod tests {
    use super::{super::test_updates, *};
    use crate::bridge::remote::remote_render::{Down, FailureCause};

    fn at(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    /// What one row does to a new watch before it is asked.
    #[derive(Clone, Copy)]
    enum Step {
        Sign(u64),
        More(u64),
        Cancel(u64),
    }

    #[test]
    fn the_deadlines_of_a_request() {
        use Step::{Cancel, More, Sign};
        let secs = Duration::from_secs;
        let t0 = Instant::now();
        let rows: [(Option<u64>, &[Step], u64, Overdue); 8] = [
            (None, &[], 45, Overdue::NotSent(secs(45))),
            (Some(10), &[], 40, Overdue::Silent(secs(30))),
            (Some(10), &[Sign(5)], 40, Overdue::Silent(secs(30))),
            (Some(10), &[Sign(12)], 20, Overdue::Silent(secs(8))),
            (Some(10), &[Sign(12), More(15)], 45, Overdue::Silent(secs(30))),
            (
                Some(10),
                &[Sign(12), More(15), Sign(16)],
                24,
                Overdue::Silent(secs(8)),
            ),
            (Some(10), &[More(5)], 40, Overdue::Silent(secs(30))),
            (
                Some(10),
                &[Cancel(20), Sign(29)],
                30,
                Overdue::CancelUnanswered,
            ),
        ];
        for (row, (sent, steps, ask, expected)) in rows.into_iter().enumerate() {
            let mut watch = ReplyWatch::new(t0);
            for &step in steps {
                match step {
                    Sign(second) => watch.sign_of_life(at(t0, second)),
                    More(second) => watch.sent_more(at(t0, second)),
                    Cancel(second) => {
                        assert!(watch.cancel_once(at(t0, second)));
                    }
                }
            }
            let sent = sent.map(|second| at(t0, second));
            let below = at(t0, ask).checked_sub(Duration::from_millis(1)).unwrap();
            assert_eq!(watch.overdue(sent, None, below), None, "row {row}");
            assert_eq!(
                watch.overdue(sent, None, at(t0, ask)),
                Some(expected),
                "row {row}"
            );
        }

        let mut watch = ReplyWatch::new(t0);
        assert!(!watch.cancelled());
        assert!(watch.cancel_once(t0));
        assert!(!watch.cancel_once(t0));
        assert!(watch.cancelled());
    }

    #[test]
    fn a_picture_that_keeps_arriving_is_never_silence() {
        let t0 = Instant::now();
        let mut watch = ReplyWatch::new(t0);
        watch.sign_of_life(at(t0, 1));
        for second in 1..=600_u64 {
            let moved = second / 4 * 4;
            let last = (moved > 0).then(|| at(t0, moved));
            assert_eq!(
                watch.overdue(Some(t0), last, at(t0, second)),
                None,
                "second {second}"
            );
        }
        let last = Some(at(t0, 600));
        let below = at(t0, 608).checked_sub(Duration::from_millis(1)).unwrap();
        assert_eq!(watch.overdue(Some(t0), last, below), None);
        assert_eq!(
            watch.overdue(Some(t0), last, at(t0, 608)),
            Some(Overdue::Silent(Duration::from_secs(8)))
        );

        // A moment from before the request does not count.
        let unheard = ReplyWatch::new(t0);
        assert_eq!(
            unheard.overdue(Some(at(t0, 5)), Some(at(t0, 3)), at(t0, 35)),
            Some(Overdue::Silent(Duration::from_secs(30)))
        );
    }

    #[test]
    fn a_share_on_its_way_out_is_never_silence() {
        let t0 = Instant::now();
        let mut watch = ReplyWatch::new(t0);
        watch.sign_of_life(at(t0, 10));
        watch.sent_more(at(t0, 20));
        for second in 20..=200_u64 {
            let last = Some(at(t0, second / 5 * 5));
            assert_eq!(
                watch.overdue(Some(t0), last, at(t0, second)),
                None,
                "second {second}"
            );
        }
        let last = Some(at(t0, 200));
        let below = at(t0, 230).checked_sub(Duration::from_millis(1)).unwrap();
        assert_eq!(watch.overdue(Some(t0), last, below), None);
        assert_eq!(
            watch.overdue(Some(t0), last, at(t0, 230)),
            Some(Overdue::Silent(Duration::from_secs(30)))
        );
        watch.sign_of_life(at(t0, 210));
        assert_eq!(
            watch.overdue(Some(t0), last, at(t0, 218)),
            Some(Overdue::Silent(Duration::from_secs(8)))
        );
    }

    #[test]
    fn liveness_deadline_grants_the_first_event_grace_before_any_update_has_arrived() {
        assert_eq!(
            liveness_deadline(false),
            Duration::from_secs(30),
            "the wait for a request's very first sign of life must use the longer grace"
        );
    }

    #[test]
    fn liveness_deadline_switches_to_the_tighter_steady_state_timeout_once_seen() {
        assert_eq!(liveness_deadline(true), Duration::from_secs(8));
    }

    #[test]
    fn first_event_timeout_is_strictly_longer_than_liveness_timeout() {
        assert!(liveness_deadline(false) > liveness_deadline(true));
    }

    #[test]
    fn only_news_about_the_request_is_a_sign_of_life() {
        let request_id = 1;
        for update in [
            RemoteUpdate::Frame {
                request_id,
                samples_done: 1,
            },
            RemoteUpdate::Progress {
                request_id,
                samples_done: 1,
                rows_done: 0,
            },
            RemoteUpdate::Preparing {
                request_id,
                done: 0,
                total: 0,
            },
            RemoteUpdate::Preview { request_id },
            RemoteUpdate::DisplayFrame {
                request_id,
                samples_done: 1,
            },
            RemoteUpdate::FinalImage { request_id },
        ] {
            assert!(is_sign_of_life(&update), "{update:?}");
        }
        for update in [
            test_updates::connected(request_id),
            RemoteUpdate::Done {
                request_id,
                cancelled: false,
            },
            RemoteUpdate::Failed {
                request_id,
                cause: FailureCause::Down(Down::NoAnswer),
                message: "x".to_owned(),
            },
            RemoteUpdate::Unsupported {
                request_id,
                message: "x".to_owned(),
            },
            RemoteUpdate::CapabilityChanged {
                request_id,
                render: None,
            },
        ] {
            assert!(!is_sign_of_life(&update), "{update:?}");
        }
    }
}
