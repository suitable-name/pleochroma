//! A small process-wide pool of idle, already-handshaken connections for the one-shot
//! lifecycle ([`super::one_shot`]).
//!
//! The export dispatches one `RenderRequest` per chunk. Opening a connection for each chunk
//! would repeat DNS, TCP, TLS and `HELLO`/`WELCOME` every time. A request that ends in a clean
//! `DONE` leaves the socket ready for another request, as the persistent live connection
//! relies on, so [`give_back`] parks it and the next chunk's [`take`] reuses it. A pooled
//! connection that fails is dropped by the caller, which connects fresh. Nothing here
//! repairs a stream.
//!
//! What is parked is closed after [`IDLE_TTL`] by the pool itself: a helper thread sleeps until
//! the oldest connection is due and ends when nothing is parked. When the system refuses that
//! thread, nothing is parked.

use super::link::Link;
use crate::{
    bridge::remote::route::{self, Route},
    gui::thread_start::start_thread,
    settings::WorkerSettings,
};
use pleochroma_net::messages::Welcome;
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// How long a connection stays parked; the pool closes it then. An export's chunks follow
/// each other within milliseconds, so a longer stay would only hold one of the coordinator's
/// places for this computer, and hand out a connection the worker (or a NAT) may have
/// silently dropped. A half-open socket would cost the 30 s first-event wait before the
/// caller's retry on a fresh connection.
const IDLE_TTL: Duration = Duration::from_secs(10);

/// The most idle connections kept per worker: one per concurrently dispatching lane
/// (the export's remote lane plus a batch preview) with a little slack.
const MAX_IDLE_PER_WORKER: usize = 2;

/// How long after a connection is due the closer looks, so that it is over its time then.
const AFTER_DUE: Duration = Duration::from_millis(1);

/// What identifies "the same connection target": the address, the certificate directory
/// (two settings entries may point one address at different identities) and the route the
/// connection is opened under, which changes when the coordinator moves.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct PoolKey {
    address: String,
    cert_dir: String,
    route: Option<Route>,
}

impl PoolKey {
    /// The key of a connection to `worker` opened now.
    #[must_use]
    pub(super) fn of(worker: &WorkerSettings) -> Self {
        Self {
            address: worker.address.clone(),
            cert_dir: worker.cert_dir.clone(),
            route: route::lookup_for(&worker.cert_dir, &worker.address),
        }
    }
}

/// A parked connection and the `WELCOME` it holds.
pub(super) struct Parked {
    pub(super) link: Link,
    pub(super) welcome: Welcome,
}

/// One entry of an [`IdlePool`].
struct Idle<T> {
    key: PoolKey,
    entry: T,
    /// When it was parked, for [`IDLE_TTL`].
    since: Instant,
}

impl<T> Idle<T> {
    /// Whether the entry is over its time; exactly at the limit it is not.
    fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) > IDLE_TTL
    }
}

/// The rules of the pool, apart from the connections it holds. What a method takes out is
/// returned or dropped by the caller after the lock is released: closing a connection touches
/// the socket.
struct IdlePool<T> {
    /// The oldest first.
    idle: Vec<Idle<T>>,
    /// A thread closes what is parked here.
    closer_runs: bool,
}

impl<T> IdlePool<T> {
    const fn new() -> Self {
        Self {
            idle: Vec::new(),
            closer_runs: false,
        }
    }

    /// The youngest entry of `key` that is not over its time.
    fn take(&mut self, key: &PoolKey, now: Instant) -> Option<T> {
        let at = self
            .idle
            .iter()
            .rposition(|idle| idle.key == *key && !idle.expired(now))?;
        Some(self.idle.remove(at).entry)
    }

    /// Adds `entry`; returns the oldest entries of `key` that no longer fit under
    /// [`MAX_IDLE_PER_WORKER`].
    fn park(&mut self, key: PoolKey, entry: T, now: Instant) -> Vec<T> {
        let mut evicted = Vec::new();
        while self.idle.iter().filter(|idle| idle.key == key).count() >= MAX_IDLE_PER_WORKER {
            let Some(oldest) = self.idle.iter().position(|idle| idle.key == key) else {
                break;
            };
            evicted.push(self.idle.remove(oldest).entry);
        }
        self.idle.push(Idle {
            key,
            entry,
            since: now,
        });
        evicted
    }

    /// Removes every entry that is over its time.
    fn expire(&mut self, now: Instant) -> Vec<T> {
        let (expired, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.idle)
            .into_iter()
            .partition(|idle| idle.expired(now));
        self.idle = kept;
        expired.into_iter().map(|idle| idle.entry).collect()
    }

    /// When the oldest entry is due.
    fn next_due(&self) -> Option<Instant> {
        self.idle.iter().map(|idle| idle.since + IDLE_TTL).min()
    }

    /// `true` once when no closer runs, and notes that one does.
    const fn wants_closer(&mut self) -> bool {
        !std::mem::replace(&mut self.closer_runs, true)
    }
}

static POOL: Mutex<IdlePool<Parked>> = Mutex::new(IdlePool::new());

fn locked<T>(pool: &Mutex<IdlePool<T>>) -> MutexGuard<'_, IdlePool<T>> {
    pool.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One turn of the closer: what is over its time, and when to look again. Without a due time
/// the closer ends, which is noted here.
fn closer_step<T>(pool: &mut IdlePool<T>, now: Instant) -> (Vec<T>, Option<Instant>) {
    let expired = pool.expire(now);
    let due = pool.next_due();
    if due.is_none() {
        pool.closer_runs = false;
    }
    (expired, due)
}

/// The closer thread. All entries have the same lifetime, so one parked later is never due
/// earlier, and nothing has to wake the thread.
fn close_due<T>(pool: &Mutex<IdlePool<T>>) {
    loop {
        let (expired, due) = closer_step(&mut locked(pool), Instant::now());
        drop(expired);
        let Some(due) = due else {
            return;
        };
        thread::sleep(due.saturating_duration_since(Instant::now()) + AFTER_DUE);
    }
}

/// Parks `entry` and sees to it that a thread closes it in time; a refused thread parks nothing.
fn park_in<T: Send + 'static>(pool: &'static Mutex<IdlePool<T>>, key: PoolKey, entry: T) {
    let (evicted, wants_closer) = {
        let mut pool = locked(pool);
        let evicted = pool.park(key, entry, Instant::now());
        (evicted, pool.wants_closer())
    };
    drop(evicted);
    if !wants_closer {
        return;
    }
    if let Err(error) = start_thread("remote-pool", move || close_due(pool)) {
        let unkept = {
            let mut pool = locked(pool);
            pool.closer_runs = false;
            std::mem::take(&mut pool.idle)
        };
        drop(unkept);
        tracing::debug!("a connection is closed instead of parked: {error}");
    }
}

/// Removes and returns the most recently parked connection for `key` that is not over its
/// time. `None` means the caller connects fresh.
pub(super) fn take(key: &PoolKey) -> Option<Parked> {
    locked(&POOL).take(key, Instant::now())
}

/// Closes every parked connection (each one says goodbye as it drops, see
/// [`super::super::types::RemoteStream`]). For a process about to exit: the pool is a `static`, which is never
/// dropped, so a connection left parked would be cut off by the operating system instead.
pub fn close_idle() {
    let idle = std::mem::take(&mut locked(&POOL).idle);
    drop(idle);
}

/// Parks `link` (whose last request just ended in a clean `DONE`) for the next
/// [`take`] with the same key, evicting the oldest parked connection of that key when
/// [`MAX_IDLE_PER_WORKER`] would be exceeded. `key` is the one made when the connection was
/// opened or taken.
pub(super) fn give_back(key: PoolKey, link: Link, welcome: Welcome) {
    park_in(&POOL, key, Parked { link, welcome });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness_support::refuse_next_thread;

    fn key(n: u32) -> PoolKey {
        PoolKey {
            address: format!("a:{n}"),
            cert_dir: String::new(),
            route: None,
        }
    }

    #[test]
    fn parked_entries_leave_the_pool_when_their_time_is_up() {
        let t0 = Instant::now();
        let secs = |s| t0 + Duration::from_secs(s);
        let just_after = secs(10) + Duration::from_millis(1);
        let none: [u32; 0] = [];

        let mut pool = IdlePool::new();
        assert_eq!(pool.next_due(), None);
        assert_eq!(pool.park(key(1), 1_u32, t0), none);
        assert_eq!(pool.park(key(1), 2, secs(4)), none);
        assert_eq!(pool.next_due(), Some(secs(10)));
        assert_eq!(pool.expire(secs(10)), none);
        assert_eq!(pool.expire(just_after), [1]);
        assert_eq!(pool.next_due(), Some(secs(14)));
        assert_eq!(pool.take(&key(1), secs(14)), Some(2));

        let mut full = IdlePool::new();
        assert_eq!(full.park(key(1), 1_u32, t0), none);
        assert_eq!(full.park(key(1), 2, secs(1)), none);
        assert_eq!(full.park(key(1), 3, secs(2)), [1]);
        assert_eq!(full.park(key(2), 4, secs(2)), none);

        let mut old = IdlePool::new();
        assert_eq!(old.park(key(1), 1_u32, t0), none);
        assert_eq!(old.take(&key(1), just_after), None);
        assert_eq!(old.take(&key(2), t0), None);
        assert_eq!(old.park(key(1), 2, secs(1)), none);
        assert_eq!(old.take(&key(1), secs(1)), Some(2));
    }

    #[test]
    fn the_closer_ends_with_the_last_parked_connection_and_starts_again() {
        let t0 = Instant::now();
        let secs = |s| t0 + Duration::from_secs(s);
        let mut pool = IdlePool::new();
        assert!(pool.wants_closer());
        assert!(!pool.wants_closer());
        pool.park(key(1), 5_u32, t0);
        assert_eq!(closer_step(&mut pool, secs(1)), (Vec::new(), Some(secs(10))));
        let just_after = secs(10) + Duration::from_millis(1);
        assert_eq!(closer_step(&mut pool, just_after), (vec![5], None));
        assert!(pool.wants_closer());
    }

    #[test]
    fn a_refused_closer_parks_nothing() {
        static MINE: Mutex<IdlePool<u32>> = Mutex::new(IdlePool::new());
        let fault = refuse_next_thread("remote-pool");
        park_in(&MINE, key(1), 5);
        assert!(fault.reached());
        let pool = locked(&MINE);
        assert!(pool.idle.is_empty());
        assert!(!pool.closer_runs);
        drop(pool);
        park_in(&MINE, key(1), 5);
        assert_eq!(locked(&MINE).take(&key(1), Instant::now()), Some(5));
    }

    #[test]
    fn a_moved_coordinator_gets_no_connection_to_its_old_place() {
        let dir = "C:/certs/pool-moved";
        let worker = WorkerSettings {
            address: "a:1".into(),
            cert_dir: dir.into(),
            ..WorkerSettings::default()
        };
        let now = Instant::now();
        let mut pool = IdlePool::new();
        route::publish(dir, &["a:1".into()], true);
        pool.park(PoolKey::of(&worker), 1_u32, now);
        route::publish(dir, &["b:1".into()], true);
        assert_eq!(pool.take(&PoolKey::of(&worker), now), None);
        route::publish(dir, &["a:1".into()], true);
        assert_eq!(pool.take(&PoolKey::of(&worker), now), Some(1));
        route::remove(dir);

        let other_folder = WorkerSettings {
            cert_dir: "C:/certs/pool-other".into(),
            ..worker.clone()
        };
        let other_address = WorkerSettings {
            address: "a:2".into(),
            ..worker.clone()
        };
        assert!(PoolKey::of(&worker) != PoolKey::of(&other_folder));
        assert!(PoolKey::of(&worker) != PoolKey::of(&other_address));
    }
}
