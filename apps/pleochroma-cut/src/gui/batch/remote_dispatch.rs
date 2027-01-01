//! What the library batches share about running SEVERAL remote dispatchers at once.
//!
//! One dispatcher keeps one picture (or design) in flight on the remote and waits for
//! it, so a remote that renders a small picture in a fraction of the round trip sits
//! idle most of the time. A batch therefore spawns `AppSettings::remote_batch_lanes`
//! dispatchers over its one shared [`WorkQueue`](super::batch_queue::WorkQueue); each
//! claims, sends, waits and writes on its own, and `claim_shared` hands every item to
//! exactly one of them. Each holds a
//! [`MayReturn`](super::batch_queue::MayReturn) of the queue while it runs, so the local
//! lanes wait for what it may still hand back. Two pieces of state belong to all dispatchers
//! rather than to any one of them:
//!
//! - [`RemoteStatus`]: the remote half of the progress snapshot -- dispatchers running,
//!   items in flight, and the title of the item started most recently;
//! - [`RemotePeer`](super::remote_peer::RemotePeer), for the tilt and the RI range batch: how
//!   the remote is doing, so failures count for all dispatchers together.
//!
//! [`run_dispatcher`] is the loop of one dispatcher of a batch whose unit of work is a design
//! (RI ranges, tilt curves); what it knows about the remote is in
//! [`RemotePeer`](super::remote_peer::RemotePeer).

use super::{
    batch_queue::WorkQueue,
    design_tally::{Outcome, Tally},
    failures::{BatchFailures, FailureKind},
    remote_backoff::{REMOTE_WAIT_SLICE, wait_unless},
    remote_peer::{Attempt, Back, Notice, RemotePeer, Shortfall, Turn},
};
use crate::gui::background::guarded;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use tracing::warn;

/// What one dispatcher's attempt on one design came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteStep {
    /// Settled here, the remote was not asked.
    Unsent(Outcome),
    /// The remote delivered a result.
    Answered(Outcome),
    /// The design came back without a result.
    Short {
        /// The design's title.
        title: String,
        /// Why.
        short: Shortfall,
    },
}

/// The clock of the dispatchers: the real one, or a scripted one in a test.
#[derive(Clone, Copy)]
pub struct LaneClock<'a> {
    /// The time now.
    pub now: &'a (dyn Fn() -> Instant + Sync),
    /// Waits this long, or until the closure says stop.
    pub wait: &'a (dyn Fn(Duration, &dyn Fn() -> bool) + Sync),
}

impl LaneClock<'static> {
    /// The system clock and a wait a Cancel cuts short.
    #[must_use]
    pub const fn real() -> Self {
        Self {
            now: &Instant::now,
            wait: &wait_sliced,
        }
    }
}

fn wait_sliced(total: Duration, stop: &dyn Fn() -> bool) {
    wait_unless(total, REMOTE_WAIT_SLICE, stop);
}

/// What a dispatcher shares with the rest of its batch.
pub struct Dispatch<'a> {
    /// The designs still to do.
    pub queue: &'a WorkQueue<i64>,
    /// What the batch knows about its remote.
    pub peer: &'a RemotePeer,
    /// The counters of the batch.
    pub tally: &'a Tally,
    /// Raised by Cancel.
    pub cancel: &'a AtomicBool,
    /// The time and the waiting.
    pub clock: LaneClock<'a>,
    /// Why designs failed.
    pub failures: &'a BatchFailures,
}

/// Runs one dispatcher until the shared pool is empty, the remote is given up or the batch is
/// cancelled. `send` settles or sends one design, `tell` shows a notice about the remote, and
/// `moved` is called after every design.
pub fn run_dispatcher(
    shared: &Dispatch<'_>,
    send: &dyn Fn(i64) -> RemoteStep,
    tell: &dyn Fn(Notice),
    moved: &dyn Fn(),
) {
    let cancelled = || shared.cancel.load(Ordering::Relaxed);
    while !cancelled() {
        let attempt = match shared.peer.next_turn((shared.clock.now)()) {
            Turn::Over => break,
            Turn::Wait(delay) => {
                if shared.queue.shared_is_empty() {
                    break;
                }
                (shared.clock.wait)(delay, &|| cancelled() || shared.queue.shared_is_empty());
                continue;
            }
            Turn::Go(attempt) => attempt,
        };
        let Some(entry_id) = shared.queue.claim_shared() else {
            break;
        };
        let step = guarded("a remote batch request", || send(entry_id));
        settle(shared, attempt, entry_id, step, tell);
        moved();
    }
}

/// Counts or passes on the design `entry_id` according to what `send` made of it.
fn settle(
    shared: &Dispatch<'_>,
    attempt: Attempt<'_>,
    entry_id: i64,
    step: Result<RemoteStep, String>,
    tell: &dyn Fn(Notice),
) {
    let local = shared.peer.has_local_lanes();
    match step {
        Ok(RemoteStep::Unsent(outcome)) => {
            drop(attempt);
            shared.tally.account(outcome);
        }
        Ok(RemoteStep::Answered(outcome)) => {
            attempt.answered();
            // A local lane resolves a design that changed afresh.
            if outcome == Outcome::Stale && local {
                shared.queue.return_to_local(entry_id);
            } else {
                shared.tally.account(outcome);
            }
        }
        Ok(RemoteStep::Short { title, short }) => {
            fall_short(shared, attempt, entry_id, &title, &short, tell);
        }
        // A panic says nothing about the remote.
        Err(text) => {
            drop(attempt);
            if local {
                shared.queue.return_to_local(entry_id);
            } else {
                shared
                    .failures
                    .note(FailureKind::Internal, entry_id, "", &text);
                shared.tally.account(Outcome::Failed);
            }
        }
    }
}

/// Passes on a design the remote did not deliver.
fn fall_short(
    shared: &Dispatch<'_>,
    attempt: Attempt<'_>,
    entry_id: i64,
    title: &str,
    short: &Shortfall,
    tell: &dyn Fn(Notice),
) {
    let disposal = attempt.fell_short(entry_id, short, (shared.clock.now)());
    warn!(
        entry_id,
        title,
        "a remote batch request fell short ({}); {}",
        short.why(),
        disposal.back.place()
    );
    match disposal.back {
        Back::SharedPool => shared.queue.return_to_shared_front(vec![entry_id]),
        Back::LocalLanes => shared.queue.return_to_local(entry_id),
        Back::Failed => {
            shared
                .failures
                .note(FailureKind::Remote, entry_id, title, short.why());
            shared.tally.account(Outcome::Failed);
        }
    }
    if let Some(notice) = disposal.notice {
        tell(notice);
    }
}

/// The remote half of a batch's progress: shared by every dispatcher, snapshotted by
/// `push_progress` for the dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RemoteStatus {
    /// Dispatcher threads currently running.
    dispatchers: u32,
    /// Items sent to the remote and not yet answered.
    in_flight: u32,
    /// The title of the item a dispatcher started most recently, or a notice that the
    /// remote is being waited out; empty once the last dispatcher has ended.
    title: String,
}

impl RemoteStatus {
    /// A dispatcher thread has started.
    pub const fn dispatcher_started(&mut self) {
        self.dispatchers = self.dispatchers.saturating_add(1);
    }

    /// A dispatcher thread has ended; the last one out clears the title.
    pub fn dispatcher_ended(&mut self) {
        self.dispatchers = self.dispatchers.saturating_sub(1);
        if self.dispatchers == 0 {
            self.title.clear();
        }
    }

    /// A dispatcher has sent the item called `title` to the remote.
    pub fn item_started(&mut self, title: &str) {
        self.in_flight = self.in_flight.saturating_add(1);
        title.clone_into(&mut self.title);
    }

    /// The remote has answered, or failed, an item a dispatcher sent.
    pub const fn item_ended(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    /// Replaces the title with `text` without counting an item -- a notice, such as the
    /// remote being waited out after failures.
    pub fn note(&mut self, text: &str) {
        text.clone_into(&mut self.title);
    }

    /// Whether any dispatcher is running.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.dispatchers > 0
    }

    /// How many items are on the remote right now.
    #[must_use]
    pub const fn in_flight(&self) -> u32 {
        self.in_flight
    }

    /// The most recently started item's title, or the latest notice.
    #[must_use]
    pub const fn title(&self) -> &str {
        self.title.as_str()
    }
}

#[cfg(test)]
mod loop_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_status_is_active_while_any_dispatcher_runs() {
        let mut status = RemoteStatus::default();
        assert!(!status.is_active());
        status.dispatcher_started();
        status.dispatcher_started();
        assert!(status.is_active());
        status.dispatcher_ended();
        assert!(status.is_active(), "one dispatcher is still running");
        status.dispatcher_ended();
        assert!(!status.is_active());
        status.dispatcher_ended();
        assert!(!status.is_active(), "an extra end saturates at zero");
    }

    #[test]
    fn items_in_flight_are_counted_and_the_title_follows_the_latest_start() {
        let mut status = RemoteStatus::default();
        status.dispatcher_started();
        status.item_started("Round Brilliant");
        status.item_started("Princess");
        assert_eq!(status.in_flight(), 2);
        assert_eq!(status.title(), "Princess");
        status.item_ended();
        assert_eq!(status.in_flight(), 1);
        assert_eq!(
            status.title(),
            "Princess",
            "an ending leaves the title alone"
        );
        status.item_ended();
        status.item_ended();
        assert_eq!(status.in_flight(), 0, "an extra end saturates at zero");
    }

    #[test]
    fn the_last_dispatcher_out_clears_the_title() {
        let mut status = RemoteStatus::default();
        status.dispatcher_started();
        status.dispatcher_started();
        status.item_started("Oval");
        status.dispatcher_ended();
        assert_eq!(
            status.title(),
            "Oval",
            "another dispatcher is still running"
        );
        status.dispatcher_ended();
        assert_eq!(status.title(), "");
    }

    #[test]
    fn a_notice_replaces_the_title_without_counting_an_item() {
        let mut status = RemoteStatus::default();
        status.dispatcher_started();
        status.note("Paused after 2 failures, next try in 2s");
        assert_eq!(status.in_flight(), 0);
        assert!(status.title().starts_with("Paused after"));
    }
}
