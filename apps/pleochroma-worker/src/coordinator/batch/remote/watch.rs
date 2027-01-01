//! The batch lane's deadline decisions, apart from its connection.
//!
//! [`Watch`] holds what the lane needs to decide that a worker is dead or wedged: the time of
//! the last event, whether the first reply is still awaited, and the [`StallClock`]. The lane
//! feeds it each event ([`Watch::on_event`]) and each request it sends ([`Watch::sent`]), and
//! asks it ([`Watch::check`]) whether a deadline has passed. Every call takes the instant, so a
//! test drives it with made-up instants: no connection, no sleeps.

use crate::coordinator::{LaneTimeouts, lanes::StallClock};
use pleochroma_net::messages::StreamEvent;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// The lane requests without a `BATCH_DONE` yet, each with the time its `CANCEL` went out.
pub(super) type Outstanding = BTreeMap<u32, Option<Instant>>;

/// See the module docs.
pub(super) struct Watch {
    timeouts: LaneTimeouts,
    stall: StallClock,
    /// No event has arrived since a request went to an idle lane.
    awaiting_first: bool,
    /// The last event of any kind.
    last_event: Instant,
}

impl Watch {
    /// A watch started at `now` that fails a worker after `stall_window` without progress.
    pub(super) const fn new(timeouts: LaneTimeouts, stall_window: Duration, now: Instant) -> Self {
        Self {
            timeouts,
            stall: StallClock::new(stall_window, now),
            awaiting_first: false,
            last_event: now,
        }
    }

    /// A request went out; `to_idle_lane` when nothing was outstanding before it, which starts
    /// the first-reply wait and the stall window afresh.
    pub(super) const fn sent(&mut self, to_idle_lane: bool, now: Instant) {
        if to_idle_lane {
            self.awaiting_first = true;
            self.last_event = now;
            self.stall.restart(now);
        }
    }

    /// Records one event of the worker. Any event is proof of life; a heartbeat counts as
    /// progress only when its samples or its rows grew, and an item event or a batch end
    /// always does.
    pub(super) fn on_event(&mut self, event: &StreamEvent, now: Instant) {
        self.last_event = now;
        self.awaiting_first = false;
        match event {
            StreamEvent::Progress(progress) => {
                self.stall
                    .note_progress(now, progress.samples_done, progress.rows_done);
            }
            StreamEvent::BatchDone(_)
            | StreamEvent::BatchItemProgress(_)
            | StreamEvent::BatchItemDone(_)
            | StreamEvent::BatchItemFailed(_) => self.stall.note_activity(now),
            _ => {}
        }
    }

    /// Fails the lane when a cancelled request was not answered in `cancel_wait`, or, while
    /// uncancelled requests are outstanding, when the worker was silent too long or its
    /// progress stood still.
    ///
    /// # Errors
    ///
    /// The reason the lane is lost.
    pub(super) fn check(&self, outstanding: &Outstanding, now: Instant) -> Result<(), String> {
        for (id, cancelled_at) in outstanding {
            if let Some(sent) = cancelled_at
                && now.saturating_duration_since(*sent) > self.timeouts.cancel_wait
            {
                return Err(format!(
                    "no BATCH_DONE for request {id} within {:?} of its CANCEL",
                    self.timeouts.cancel_wait
                ));
            }
        }
        if !outstanding.values().any(Option::is_none) {
            return Ok(());
        }
        let (limit, what) = if self.awaiting_first {
            (self.timeouts.first_event, "no reply")
        } else {
            (self.timeouts.liveness, "worker silent")
        };
        if now.saturating_duration_since(self.last_event) > limit {
            return Err(format!("{what} for {limit:?}"));
        }
        if self.stall.is_stalled(now) {
            return Err(format!(
                "worker reported no sample or row progress for {:?} \
                 (heartbeats only, no advance)",
                self.stall.window()
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coordinator::lanes::PROGRESS_STALL;
    use pleochroma_net::messages::{BatchItemProgress, Progress};

    fn secs(base: Instant, s: u64) -> Instant {
        base + Duration::from_secs(s)
    }

    fn heartbeat(samples_done: u32, rows_done: u64) -> StreamEvent {
        StreamEvent::Progress(Progress {
            request_id: 1,
            samples_done,
            rows_done,
        })
    }

    fn item_event() -> StreamEvent {
        StreamEvent::BatchItemProgress(BatchItemProgress {
            request_id: 1,
            item_id: 0,
            samples_done: 1,
        })
    }

    /// A watch with one uncancelled request outstanding and no deadline but the stall rule
    /// in the way.
    fn watch(t0: Instant) -> (Watch, Outstanding) {
        let timeouts = LaneTimeouts {
            first_event: Duration::from_secs(3600),
            liveness: Duration::from_secs(3600),
            cancel_wait: Duration::from_secs(3600),
        };
        let mut watch = Watch::new(timeouts, PROGRESS_STALL, t0);
        watch.sent(true, t0);
        (watch, Outstanding::from([(1, None)]))
    }

    /// A worker whose rows grow for twice the stall window is never failed.
    #[test]
    fn growing_rows_past_the_window_are_not_a_stall() {
        let t0 = Instant::now();
        let (mut watch, outstanding) = watch(t0);
        for s in 1..=PROGRESS_STALL.as_secs() * 2 {
            watch.on_event(&heartbeat(5, s), secs(t0, s));
            assert_eq!(watch.check(&outstanding, secs(t0, s)), Ok(()), "at {s} s");
        }
    }

    /// The same heartbeat repeated without growth fails once the window has passed, and not
    /// before.
    #[test]
    fn a_repeated_heartbeat_is_failed_after_the_window() {
        let t0 = Instant::now();
        let (mut watch, outstanding) = watch(t0);
        watch.on_event(&heartbeat(5, 3), secs(t0, 1));
        let limit = PROGRESS_STALL.as_secs();
        for s in 2..=limit + 1 {
            watch.on_event(&heartbeat(5, 3), secs(t0, s));
            assert_eq!(watch.check(&outstanding, secs(t0, s)), Ok(()), "at {s} s");
        }
        watch.on_event(&heartbeat(5, 3), secs(t0, limit + 2));
        let why = watch
            .check(&outstanding, secs(t0, limit + 2))
            .expect_err("no advance for longer than the window");
        assert!(why.contains("no sample or row progress"), "{why}");
    }

    /// An item event resets the window, however long the heartbeat had been still.
    #[test]
    fn an_item_event_resets_the_window() {
        let t0 = Instant::now();
        let (mut watch, outstanding) = watch(t0);
        let window = PROGRESS_STALL.as_secs();
        watch.on_event(&heartbeat(5, 3), secs(t0, 1));
        watch.on_event(&heartbeat(5, 3), secs(t0, window));
        watch.on_event(&item_event(), secs(t0, window + 1));
        // Past the window counted from the last heartbeat that advanced, inside it counted from
        // the item event.
        watch.on_event(&heartbeat(5, 3), secs(t0, 2 * window));
        assert_eq!(watch.check(&outstanding, secs(t0, 2 * window)), Ok(()));
        watch.on_event(&heartbeat(5, 3), secs(t0, 2 * window + 2));
        let why = watch
            .check(&outstanding, secs(t0, 2 * window + 2))
            .expect_err("a window without progress after the item event");
        assert!(why.contains("no sample or row progress"), "{why}");
    }

    /// Before the first heartbeat the stall rule is not armed; the first-reply deadline rules.
    #[test]
    fn the_stall_rule_waits_for_the_first_heartbeat() {
        let t0 = Instant::now();
        let (watch, outstanding) = watch(t0);
        assert_eq!(watch.check(&outstanding, secs(t0, 600)), Ok(()));
    }

    /// A cancelled request is bounded by `cancel_wait`, not by the stall rule.
    #[test]
    fn a_cancelled_request_is_bounded_by_cancel_wait() {
        let t0 = Instant::now();
        let timeouts = LaneTimeouts {
            first_event: Duration::from_secs(3600),
            liveness: Duration::from_secs(3600),
            cancel_wait: Duration::from_secs(10),
        };
        let mut watch = Watch::new(timeouts, PROGRESS_STALL, t0);
        watch.sent(true, t0);
        let outstanding = Outstanding::from([(1, Some(secs(t0, 0)))]);
        assert_eq!(watch.check(&outstanding, secs(t0, 10)), Ok(()));
        let why = watch
            .check(&outstanding, secs(t0, 11))
            .expect_err("no BATCH_DONE in time");
        assert!(why.contains("no BATCH_DONE"), "{why}");
    }

    /// The first reply to a request on an idle lane is bounded by `first_event`; once any event
    /// has come, silence is bounded by `liveness`.
    #[test]
    fn the_first_reply_and_later_silence_have_their_own_deadlines() {
        let t0 = Instant::now();
        let timeouts = LaneTimeouts {
            first_event: Duration::from_secs(30),
            liveness: Duration::from_secs(8),
            cancel_wait: Duration::from_secs(3600),
        };
        let mut watch = Watch::new(timeouts, PROGRESS_STALL, t0);
        watch.sent(true, t0);
        let outstanding = Outstanding::from([(1, None)]);
        assert_eq!(watch.check(&outstanding, secs(t0, 30)), Ok(()));
        let why = watch
            .check(&outstanding, secs(t0, 31))
            .expect_err("no first reply in time");
        assert!(why.contains("no reply"), "{why}");

        watch.on_event(&item_event(), secs(t0, 5));
        assert_eq!(watch.check(&outstanding, secs(t0, 13)), Ok(()));
        let why = watch
            .check(&outstanding, secs(t0, 14))
            .expect_err("silent for longer than liveness");
        assert!(why.contains("worker silent"), "{why}");
    }

    /// A lane with nothing uncancelled outstanding is never failed for silence.
    #[test]
    fn an_idle_lane_is_not_failed_for_silence() {
        let t0 = Instant::now();
        let (watch, _) = watch(t0);
        assert_eq!(watch.check(&Outstanding::new(), secs(t0, 100_000)), Ok(()));
    }
}
