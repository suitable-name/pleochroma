//! The connection a [`super::JoinedWorkerLane`] holds, and the heartbeat that keeps it alive
//! between chunks.
//!
//! A job checks its workers out of the registry once and each lane keeps its connection across
//! chunks. Between two chunks the connection can sit idle for a while (a lane with nothing left
//! to claim waits while another lane's straggler is in flight), and the registry's own liveness
//! `PING` only reaches idle-in-the-registry connections, so each lane runs a small heartbeat
//! thread ([`held_ping_loop`]) that pings a held connection which has seen no traffic for
//! [`HELD_PING_INTERVAL`], well before the 45 s a joined worker hangs up at.
//!
//! # One state, one lock
//!
//! The connection is in exactly one of five places ([`Slot`]); the lane and its heartbeat both
//! move it, under one mutex held only for the move, never across I/O:
//!
//! - `Held`: idle between chunks. The heartbeat may take it to ping; a chunk takes it to run.
//! - `Pinging`: the heartbeat has it out. A chunk that arrives waits for the ping to resolve
//!   (bounded by the ping deadline) instead of checking out another worker, so a healthy
//!   connection is never parked in a lane the pool has just removed, and a ping to a dead
//!   worker never lands on a replacement.
//! - `Busy`: a chunk is running on it (or on its replacement).
//! - `Empty`: the lane holds none and has not found it gone (a refused chunk gave it back, or
//!   the pool released it); the next chunk checks one out.
//! - `Lost`: the connection broke or no worker was left: [`Held::lost`], which the pool reads
//!   to remove the lane while others remain. The heartbeat writes `Lost` only from `Pinging`,
//!   that is, only for the ping it started itself.

use super::super::{ping, registry::WorkerHandle};
use std::{
    sync::{
        Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// How long a checked-out connection may go without traffic before a lane pings it itself,
/// well under the 45 s a joined worker hangs up at (`join::session::JOIN_IDLE_TIMEOUT`).
/// The registry's liveness pings skip checked-out connections, so the lane must do it.
pub(super) const HELD_PING_INTERVAL: Duration = Duration::from_secs(15);

/// How often [`held_ping_loop`] wakes to check whether a ping is due. It only bounds how
/// late past [`HELD_PING_INTERVAL`] a ping may go out: the lane's `Drop` wakes the thread at
/// once (`unpark`) instead of waiting for it to notice `stop`.
const HELD_PING_POLL: Duration = Duration::from_secs(1);

/// How long one heartbeat `PING` may take to get its `PONG`, in all.
pub(super) const HELD_PING_DEADLINE: Duration = Duration::from_secs(5);

/// How long a chunk waits for a ping in flight to resolve: the ping's own deadline, with room
/// for the thread to get scheduled. A ping always ends within [`HELD_PING_DEADLINE`].
const PING_WAIT: Duration = Duration::from_secs(10);

/// Where a lane's connection is (see the module doc comment).
enum Slot {
    Held(WorkerHandle),
    Pinging,
    Busy,
    Empty,
    Lost,
}

/// How a chunk left the connection.
pub(super) enum ChunkEnd {
    /// The chunk was clean: the connection waits for the next one.
    Keep(WorkerHandle),
    /// The connection went back to the registry (the worker refused the chunk).
    Released,
    /// The connection broke, or there was no worker to carry the chunk.
    Lost,
}

/// A [`super::JoinedWorkerLane`]'s connection, shared with its own heartbeat thread.
pub(super) struct Held {
    state: Mutex<Slot>,
    /// Told whenever the state changes, for a chunk that waits for a ping.
    changed: Condvar,
    /// How many times a chunk has gone to sleep waiting for a ping (what a test observes).
    #[cfg(test)]
    waits: std::sync::atomic::AtomicUsize,
}

impl Held {
    /// A lane that starts out holding `handle`.
    pub(super) const fn new(handle: WorkerHandle) -> Self {
        Self {
            state: Mutex::new(Slot::Held(handle)),
            changed: Condvar::new(),
            #[cfg(test)]
            waits: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Slot> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Whether the connection broke (or no worker was left) and nothing has replaced it.
    pub(super) fn lost(&self) -> bool {
        matches!(*self.lock(), Slot::Lost)
    }

    /// A chunk starts: waits for a ping in flight to resolve, then takes the idle connection
    /// if the lane holds one. `None` means the lane holds none and the caller checks one out.
    pub(super) fn begin_chunk(&self) -> Option<WorkerHandle> {
        let started = Instant::now();
        let mut state = self.lock();
        while matches!(*state, Slot::Pinging) {
            let Some(left) = PING_WAIT.checked_sub(started.elapsed()) else {
                break;
            };
            #[cfg(test)]
            self.waits.fetch_add(1, Ordering::SeqCst);
            state = crate::blocks::lock::wait_timeout(&self.changed, state, left).0;
        }
        match std::mem::replace(&mut *state, Slot::Busy) {
            Slot::Held(handle) => Some(handle),
            _ => None,
        }
    }

    /// The chunk ended: the connection goes where `end` says.
    pub(super) fn end_chunk(&self, end: ChunkEnd) {
        let mut state = self.lock();
        *state = match end {
            ChunkEnd::Keep(handle) => Slot::Held(handle),
            ChunkEnd::Released => Slot::Empty,
            ChunkEnd::Lost => Slot::Lost,
        };
        drop(state);
        self.changed.notify_all();
    }

    /// Gives the idle connection back to the registry and returns whether the lane held one.
    /// A lane inside a chunk or a ping keeps its connection.
    pub(super) fn release(&self) -> bool {
        let mut state = self.lock();
        if !matches!(*state, Slot::Held(_)) {
            return false;
        }
        let released = std::mem::replace(&mut *state, Slot::Empty);
        drop(state);
        drop(released);
        true
    }

    /// The heartbeat takes the idle connection out to ping it, if it is due: no traffic for
    /// [`HELD_PING_INTERVAL`], by the connection's own record of its last byte.
    fn begin_ping_at(&self, now: Instant) -> Option<WorkerHandle> {
        let mut state = self.lock();
        let due = matches!(
            &*state,
            Slot::Held(handle)
                if now.saturating_duration_since(handle.last_traffic()) >= HELD_PING_INTERVAL
        );
        if !due {
            return None;
        }
        match std::mem::replace(&mut *state, Slot::Pinging) {
            Slot::Held(handle) => Some(handle),
            other => {
                *state = other;
                None
            }
        }
    }

    /// The ping resolved: the connection is back (`Some`) or gone (`None`). Only the ping that is
    /// still in flight changes the state; if a chunk gave up waiting for it and moved on, the
    /// connection is simply dropped (checked back in) and nothing is marked lost.
    fn end_ping(&self, answered: Option<WorkerHandle>) {
        let mut state = self.lock();
        if matches!(*state, Slot::Pinging) {
            *state = answered.map_or(Slot::Lost, Slot::Held);
        }
        drop(state);
        self.changed.notify_all();
    }

    /// One heartbeat attempt: pings the idle connection if one is due, bumping its traffic time
    /// on success and discarding it on failure. A no-op while a chunk uses the connection.
    pub(super) fn heartbeat_once(&self) {
        let Some(mut handle) = self.begin_ping_at(Instant::now()) else {
            return;
        };
        match ping_held(&mut handle) {
            Ok(()) => {
                handle.note_traffic();
                self.end_ping(Some(handle));
            }
            Err(why) => {
                tracing::info!(
                    "coordinator job: heartbeat ping to worker #{} failed while it idled between \
                     chunks: {why}",
                    handle.info().worker_id
                );
                handle.discard(&why);
                self.end_ping(None);
            }
        }
    }
}

/// One lane's heartbeat thread body: while `stop` isn't set, wakes every [`HELD_PING_POLL`] and
/// pings the held connection if it is due. The thread parks between checks rather than sleeping,
/// so the lane's `Drop` can wake it the moment `stop` is set (a spurious wake-up only re-runs
/// the checks).
pub(super) fn held_ping_loop(held: &Held, stop: &AtomicBool) {
    while !stop.load(Ordering::Acquire) {
        thread::park_timeout(HELD_PING_POLL);
        if stop.load(Ordering::Acquire) {
            return;
        }
        held.heartbeat_once();
    }
}

/// Sends `PING` on `handle`'s connection and waits (bounded by [`HELD_PING_DEADLINE`], all in
/// all) for the matching `PONG`.
fn ping_held(handle: &mut WorkerHandle) -> Result<(), String> {
    // A fixed nonce is fine: the connection is out of the lane's hands for the whole exchange
    // (state `Pinging`), so nothing else can be waiting on a PONG of its own over it.
    const NONCE: u64 = 0x4845_4152_5442_4954; // "HEARTBIT" in ASCII hex, arbitrary.
    ping::ping(handle.stream(), NONCE, Instant::now() + HELD_PING_DEADLINE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        blocks::thread_start::spawn_named,
        coordinator::{
            LivenessConfig, Registry,
            lanes::{
                JobLanes, JoinedWorkerLane, LaneNeed, LaneTimeouts,
                fixtures::{answer_one_ping, checked_out_handle},
            },
        },
    };
    use std::sync::Arc;

    /// A handle whose connection saw its last byte just now, tracked by its holder. The tests
    /// move the clock forward ([`later`]) instead of rewinding an `Instant`, which the monotonic
    /// clock's origin may not allow.
    fn fresh_handle() -> (WorkerHandle, std::net::TcpStream) {
        let (mut handle, far, _registry) = checked_out_handle();
        handle.track_traffic();
        handle.note_traffic();
        (handle, far)
    }

    /// The clock `by` after now.
    fn later(by: Duration) -> Instant {
        Instant::now() + by
    }

    #[test]
    fn ping_held_succeeds_against_a_peer_that_answers_pong() {
        let (mut handle, far, _registry) = checked_out_handle();
        answer_one_ping(far);
        ping_held(&mut handle).expect("a live peer answering PONG must succeed");
    }

    /// A chunk that arrives while the heartbeat has the connection out to ping it
    /// waits for the ping and then runs on that same healthy connection; it neither checks out
    /// another worker nor marks the lane lost.
    #[test]
    fn a_chunk_waits_for_a_ping_in_flight_and_takes_the_same_connection() {
        let (handle, _far) = fresh_handle();
        let held = Arc::new(Held::new(handle));
        let out = held
            .begin_ping_at(later(HELD_PING_INTERVAL * 2))
            .expect("a connection idle for 30 s is due");
        let waiting = Arc::clone(&held);
        let chunk = spawn_named("held-test-chunk", move || waiting.begin_chunk())
            .expect("a thread for the chunk");
        // The chunk is asleep in its wait (it registered under the lock, which it gives up
        // only inside the wait), or it has returned without waiting at all.
        while held.waits.load(Ordering::SeqCst) == 0 && !chunk.is_finished() {
            thread::yield_now();
        }
        assert!(
            held.waits.load(Ordering::SeqCst) >= 1,
            "the chunk waited for the ping instead of returning at once"
        );
        assert!(
            !chunk.is_finished(),
            "the chunk holds back while the ping is out"
        );
        held.end_ping(Some(out));
        let taken = chunk.join().expect("the chunk thread ends");
        assert!(
            taken.is_some(),
            "the chunk got the connection the ping gave back"
        );
        assert!(!held.lost());
    }

    /// A ping that fails marks the lane lost only while it still owns the ping. A
    /// chunk that has moved on (it holds the connection or its replacement) is not told it is
    /// lost by a ping that finished late.
    #[test]
    fn a_failed_ping_does_not_mark_a_lane_lost_that_has_moved_on() {
        let (handle, _far) = fresh_handle();
        let held = Held::new(handle);
        let running = held.begin_chunk().expect("an idle connection");
        held.end_ping(None);
        assert!(
            !held.lost(),
            "a chunk is running: the late failure changes nothing"
        );
        held.end_chunk(ChunkEnd::Keep(running));

        let (idle, _far) = fresh_handle();
        let held = Held::new(idle);
        let out = held
            .begin_ping_at(later(HELD_PING_INTERVAL * 2))
            .expect("due");
        drop(out);
        held.end_ping(None);
        assert!(
            held.lost(),
            "the ping that still owned the state marks the lane lost"
        );
    }

    /// The heartbeat's clock is the connection's own last byte, not the moment the lane
    /// took it: a connection that idled before the lane got it is pinged at once, one that just
    /// carried traffic is left alone.
    #[test]
    fn the_heartbeat_is_due_by_the_connections_own_last_byte() {
        let (stale, _far) = fresh_handle();
        assert!(
            Held::new(stale)
                .begin_ping_at(later(HELD_PING_INTERVAL * 2))
                .is_some()
        );
        let (fresh, _far) = fresh_handle();
        assert!(Held::new(fresh).begin_ping_at(Instant::now()).is_none());
    }

    /// The time of a connection's last byte travels with it through the registry. A
    /// tracked handle is checked in with that time (not the time of its return), a checkout
    /// carries the entry's time (not the time of the checkout), the lane's heartbeat is due
    /// by it, and the registry's own ping is due by it once the lane gives the connection back.
    ///
    /// The clock is moved forward: the last byte is stamped half a minute ahead of the real
    /// now, so neither a return nor a checkout can produce the same time by accident.
    #[test]
    fn the_last_byte_time_travels_through_check_in_and_checkout() {
        let (mut handle, _far, registry) = checked_out_handle();
        let stamp = later(Duration::from_secs(30));
        handle.track_traffic();
        handle.set_last_traffic(stamp);
        drop(handle);
        let ping_interval = LivenessConfig::default().ping_interval;

        let handle =
            Registry::checkout(&registry, |_| true).expect("the checked-in connection is idle");
        assert_eq!(
            handle.last_traffic(),
            stamp,
            "the checkout carries the entry's own time"
        );
        let held = Held::new(handle);
        assert!(
            held.begin_ping_at(
                (stamp + HELD_PING_INTERVAL)
                    .checked_sub(Duration::from_millis(1))
                    .expect("a millisecond before a later instant is representable")
            )
            .is_none(),
            "not due before an interval of silence after the last byte"
        );
        let mut out = held
            .begin_ping_at(stamp + HELD_PING_INTERVAL)
            .expect("due an interval after the last byte");
        out.track_traffic();
        held.end_ping(Some(out));
        assert!(held.release(), "the idle connection goes back");

        assert!(
            registry
                .take_due_pings(
                    (stamp + ping_interval)
                        .checked_sub(Duration::from_millis(1))
                        .expect("a millisecond before a later instant is representable")
                )
                .is_empty(),
            "the returned connection is not due before an interval after its last byte"
        );
        assert_eq!(
            registry.take_due_pings(stamp + ping_interval).len(),
            1,
            "and is due exactly then"
        );
    }

    /// A lane that carried nothing gives its connection back with the time of its
    /// last byte, not the time of the return. Fails when `JoinedWorkerLane::new` no longer
    /// tracks the connection's traffic.
    #[test]
    fn a_lane_that_carried_nothing_returns_the_connection_with_its_old_last_byte() {
        let (mut handle, _far, registry) = checked_out_handle();
        let stamp = later(Duration::from_secs(30));
        handle.set_last_traffic(stamp);
        let job = Arc::new(JobLanes::new(
            LaneNeed::pixels(1),
            None,
            LaneTimeouts::default(),
        ));
        let lane = JoinedWorkerLane::new(handle, Arc::clone(&registry), job);
        assert!(lane.release(), "the idle connection goes back");
        let handle = Registry::checkout(&registry, |_| true).expect("idle again");
        assert_eq!(handle.last_traffic(), stamp, "its own last byte");
    }

    /// With the one-state lane: an idle connection is given back once, a connection in
    /// use is not.
    #[test]
    fn release_gives_back_an_idle_connection_and_not_one_in_use() {
        let (handle, _far) = fresh_handle();
        let held = Held::new(handle);
        let running = held.begin_chunk().expect("an idle connection");
        assert!(!held.release(), "a chunk is running");
        held.end_chunk(ChunkEnd::Keep(running));
        assert!(held.release(), "an idle connection goes back");
        assert!(!held.release(), "only once");
        assert!(!held.lost(), "giving it back is not losing it");
    }
}
