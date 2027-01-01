//! The last status snapshot, built by one refresher thread instead of by every poller.
//!
//! A coordinator window and every remote administration session poll the status once a second
//! or faster. Building it reads the device lists, the job store, the render book and the
//! registry, so with several watchers the same work ran several times a second. Now one thread
//! per coordinator builds the snapshot: when an event is published (the hub wakes it) and at
//! least once every [`TICK`]. Pollers read the last snapshot with [`latest`](super::latest).
//!
//! The first snapshot is built when the refresher starts, before the coordinator is handed out,
//! so a window or a session never builds one itself. An event that arrives while a snapshot is
//! being built stays queued and makes the next build follow at once: a build that read the
//! device lists before a revoke is never the last word.
//!
//! The thread holds only a weak reference to the [`ServeCore`], so it never keeps a coordinator
//! alive: it ends when the core is gone (the event hub it listens to is then dropped too).

use crate::{blocks::thread_start::spawn_named, control::events::EventReceiver, serve::ServeCore};
use pleochroma_net::admin::status::CoordinatorStatus;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, Weak, mpsc::RecvTimeoutError},
    time::Duration,
};

/// The longest a snapshot is allowed to be old when nothing was published.
pub const TICK: Duration = Duration::from_secs(1);

/// The shortest rest between two snapshots, so a burst of events builds one, not one each.
const MIN_GAP: Duration = Duration::from_millis(100);

/// Which threads built a status (`status()` records itself), so a test can tell a poller that
/// built its own snapshot from one that read the stored one.
#[cfg(test)]
#[derive(Default)]
struct Builds {
    /// The name of the building thread, one entry per build.
    threads: Mutex<Vec<String>>,
}

#[derive(Default)]
struct Slot {
    /// How many snapshots were stored; a waiter asks for one newer than it has seen.
    generation: u64,
    snapshot: Option<Arc<CoordinatorStatus>>,
}

/// The last snapshot of one coordinator.
#[derive(Default)]
pub struct StatusBoard {
    slot: Mutex<Slot>,
    stored: Condvar,
    #[cfg(test)]
    builds: Builds,
}

impl std::fmt::Debug for StatusBoard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StatusBoard").finish_non_exhaustive()
    }
}

impl StatusBoard {
    fn lock(&self) -> MutexGuard<'_, Slot> {
        crate::blocks::lock::lock(&self.slot)
    }

    /// Stores `snapshot` and wakes the waiters.
    pub fn store(&self, snapshot: CoordinatorStatus) {
        let mut slot = self.lock();
        slot.generation += 1;
        slot.snapshot = Some(Arc::new(snapshot));
        drop(slot);
        self.stored.notify_all();
    }

    /// The last snapshot and its number, `None` before the first one was stored.
    #[must_use]
    pub fn last(&self) -> Option<(u64, Arc<CoordinatorStatus>)> {
        let slot = self.lock();
        slot.snapshot
            .as_ref()
            .map(|snapshot| (slot.generation, Arc::clone(snapshot)))
    }

    /// Records that the calling thread builds a snapshot now (called by `status()`).
    #[cfg(test)]
    pub(crate) fn note_build(&self) {
        let name = std::thread::current().name().unwrap_or_default().to_owned();
        crate::blocks::lock::lock(&self.builds.threads).push(name);
    }

    /// How many snapshots were built by a thread other than the refresher (the one that starts
    /// the coordinator builds the first). A poller that reads the stored snapshot adds none.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn builds_outside_the_refresher(&self) -> usize {
        crate::blocks::lock::lock(&self.builds.threads)
            .iter()
            .filter(|name| name.as_str() != REFRESHER)
            .count()
    }

    /// Waits up to `limit` for a snapshot newer than number `seen`.
    #[must_use]
    pub fn wait_newer(&self, seen: u64, limit: Duration) -> Option<(u64, Arc<CoordinatorStatus>)> {
        let (slot, _) =
            crate::blocks::lock::wait_timeout_while(&self.stored, self.lock(), limit, |slot| {
                slot.generation <= seen
            });
        slot.snapshot
            .as_ref()
            .filter(|_| slot.generation > seen)
            .map(|snapshot| (slot.generation, Arc::clone(snapshot)))
    }
}

/// The name of the refresher thread.
const REFRESHER: &str = "status-refresher";

/// Builds the first snapshot of `core` and starts the refresher thread that keeps it current.
///
/// The thread listens from before the first build, so an event published meanwhile is not lost.
///
/// # Errors
///
/// A plain sentence when the thread cannot be started.
pub fn start_refresher(core: &Arc<ServeCore>) -> Result<(), String> {
    let weak = Arc::downgrade(core);
    let events = core.control.events();
    core.status_board().store(super::status(core));
    spawn_named(REFRESHER, move || {
        refresh_while(&events, MIN_GAP, TICK, || rebuild(&weak));
    })
    .map(drop)
    .map_err(|error| format!("The status refresher could not start ({error})."))
}

/// Builds and stores a snapshot; `false` once the coordinator is gone.
fn rebuild(core: &Weak<ServeCore>) -> bool {
    let Some(core) = core.upgrade() else {
        return false;
    };
    let snapshot = super::status(&core);
    core.status_board().store(snapshot);
    true
}

/// Runs `build` whenever an event arrives and at least every `tick`, until `build` says the
/// coordinator is gone (`false`) or the event stream ends.
///
/// A burst of events is one build: after the first event the loop rests `gap` and then drops
/// what piled up, because the build that follows reads everything those events announced. The
/// drop happens before the build, never after it: an event that arrives during a build is not
/// covered by it, so it stays queued and wakes the next round at once.
fn refresh_while(
    events: &EventReceiver,
    gap: Duration,
    tick: Duration,
    mut build: impl FnMut() -> bool,
) {
    loop {
        if events.recv_timeout(tick) == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        std::thread::sleep(gap);
        while events.try_recv().is_ok() {}
        if !build() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> CoordinatorStatus {
        CoordinatorStatus::minimal(
            name,
            "0",
            1,
            pleochroma_net::admin::status::CoordinatorState::Running,
        )
    }

    #[test]
    fn a_waiter_gets_only_a_snapshot_newer_than_the_one_it_has() {
        let board = StatusBoard::default();
        assert!(board.last().is_none());
        board.store(named("first"));
        let (first, shown) = board.last().expect("one is stored");
        assert_eq!(shown.name, "first");
        assert!(
            board.wait_newer(first, Duration::from_millis(10)).is_none(),
            "nothing newer yet"
        );
        board.store(named("second"));
        let (second, shown) = board
            .wait_newer(first, Duration::from_secs(10))
            .expect("a newer one is there");
        assert!(second > first);
        assert_eq!(shown.name, "second");
    }

    /// The loop builds with nothing published (the tick) and, with a tick longer than the test's
    /// wait, as soon as an event is published. Fails when either way of waking it is dropped.
    #[test]
    fn the_refresher_loop_builds_on_a_tick_and_on_an_event() {
        use crate::control::events::EventHub;
        use pleochroma_net::admin::status::{CoordinatorEvent, TokenId};

        for (tick, publish) in [
            (Duration::from_millis(10), false),
            (Duration::from_secs(30), true),
        ] {
            let hub = EventHub::new();
            let events = hub.subscribe();
            let (built, builds) = std::sync::mpsc::channel();
            let looping = spawn_named("status-board-wake-test", move || {
                refresh_while(&events, Duration::ZERO, tick, || {
                    let _ = built.send(());
                    false
                });
            })
            .expect("the test thread starts");
            if publish {
                hub.publish(&CoordinatorEvent::TokenCancelled { id: TokenId(3) });
            }
            assert_eq!(
                builds.recv_timeout(Duration::from_secs(10)),
                Ok(()),
                "tick {tick:?}, published {publish}"
            );
            looping.join().expect("the loop ended after its build");
        }
    }

    /// An event that arrives while a snapshot is being built (a revoke after the build read the
    /// device lists) makes the next build follow at once. With the queue drained after the
    /// build, the event would be lost and the stale snapshot would stand for a whole tick (here
    /// thirty seconds, so the second build never comes within the test's wait).
    #[test]
    fn an_event_published_during_a_build_makes_the_next_build_follow_at_once() {
        use crate::control::events::EventHub;
        use pleochroma_net::admin::status::{CoordinatorEvent, TokenId};

        let hub = EventHub::new();
        let events = hub.subscribe();
        let publisher = hub.clone();
        let (built, builds) = std::sync::mpsc::channel();
        let looping = spawn_named("status-board-test", move || {
            let mut count = 0_u32;
            refresh_while(&events, Duration::ZERO, Duration::from_secs(30), || {
                count += 1;
                if count == 1 {
                    // Published while the first build runs.
                    publisher.publish(&CoordinatorEvent::TokenCancelled { id: TokenId(2) });
                }
                built.send(count).is_ok() && count < 2
            });
        })
        .expect("the test thread starts");

        hub.publish(&CoordinatorEvent::TokenCancelled { id: TokenId(1) });
        assert_eq!(builds.recv_timeout(Duration::from_secs(10)), Ok(1));
        assert_eq!(
            builds.recv_timeout(Duration::from_secs(10)),
            Ok(2),
            "the event that arrived during the first build forces a second one"
        );
        looping
            .join()
            .expect("the loop ended after the second build");
    }
}
