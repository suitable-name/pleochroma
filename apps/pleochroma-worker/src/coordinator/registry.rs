//! The coordinator's registry of joined worker connections.
//!
//! It handles id assignment,
//! each connection's reported [`RenderCapability`], liveness, check-out/check-in for
//! request execution, a capacity snapshot, and change notifications. It holds no
//! request-execution logic: that lives in `job`, built on [`Registry::checkout`].
//!
//! # One entry per connection
//!
//! A worker started with `join --slots K` opens K connections; each registers
//! separately and gets its own `worker_id`. Every connection serves one request stream
//! at a time, so an entry is either idle (in the registry), checked out (owned by a
//! [`WorkerHandle`]), or being pinged (owned by the liveness thread).
//!
//! # Liveness (see [`LivenessConfig`])
//!
//! Every idle connection that has seen no traffic for [`LivenessConfig::ping_interval`]
//! (default 10 s) gets a `PING`; it must answer `PONG` before
//! [`LivenessConfig::dead_after`] (default 30 s) has passed since its last traffic, or
//! it is dropped (connection closed, entry removed, subscribers notified). Traffic means
//! a `PONG`, a registration, or a returned [`WorkerHandle`] whose holder saw the stream's own
//! events. A holder that tracks its traffic ([`WorkerHandle::track_traffic`]) hands the real
//! time of the last byte back with the connection, so a handle that was held without any I/O
//! does not make a silent connection look fresh; any other handle counts as traffic at the
//! moment it is returned. A checked-out connection is never pinged; the job holding it is
//! responsible for noticing a dead stream and calling [`WorkerHandle::discard`].

use super::liveness;
use crate::{control::table::TrackedConnection, serve::ConnectionSlot};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicU32, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

mod types;

pub(super) use types::MAX_REPORTED_BATCH_CREDITS;
#[cfg(test)]
pub use types::test_fingerprint;
pub use types::{Capacity, LivenessConfig, SlotState, WorkerConn, WorkerEvent, WorkerInfo};

/// Where one entry's connection currently is.
enum Slot {
    Idle(Box<dyn WorkerConn>),
    CheckedOut,
    Pinging,
}

struct Entry {
    info: WorkerInfo,
    slot: Slot,
    last_traffic: Instant,
    /// The worker port's `--max-connections` slot, released when the entry goes.
    _connection_slot: Option<ConnectionSlot>,
    /// The connection's line in the coordinator's table of live connections: it goes when the
    /// entry does, with no thread watching for it.
    listing: Option<TrackedConnection>,
}

/// The function told about computers joining and leaving; it must not block.
type WorkerObserver = Arc<dyn Fn(&WorkerEvent) + Send + Sync>;

/// A function a test hangs on the delivery path.
#[cfg(any(test, feature = "test-support"))]
type DeliveryHook = Arc<dyn Fn() + Send + Sync>;

/// Test seam on the path of a change's notices, so a test holds one change between the
/// table and its notices and watches another wait for it, without reading a clock.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
struct DeliveryHooks {
    /// Called by [`Registry::insert`] and [`Registry::remove`] once the table has changed and
    /// before any notice goes out, with the delivery lock held.
    after_change: Option<DeliveryHook>,
    /// Called when a change finds the delivery lock taken, before it waits for it.
    waiting: Option<DeliveryHook>,
}

/// The joined-worker registry.
///
/// Shared as `Arc<Registry>` by the worker listener (which registers), the liveness thread, the
/// viewer connections (capacity for `WELCOME`) and request execution (check-out).
pub struct Registry {
    entries: Mutex<BTreeMap<u32, Entry>>,
    /// The capacity listeners, by id: a [`Subscription`] removes its own entry when it is
    /// dropped, so the map holds only listeners that are still alive.
    subscribers: Arc<Subscribers>,
    /// Counts every change a waiter may care about: a connection registering, leaving or
    /// coming back idle. A wait reads it before it looks and sleeps on `changed`
    /// until it moves, so no change between the look and the sleep is lost.
    generation: Mutex<u64>,
    changed: Condvar,
    /// Told when a computer joins or leaves.
    observer: Mutex<Option<WorkerObserver>>,
    /// Held from the change of the table to the last notice of it ([`Self::insert`],
    /// [`Self::remove`]), so the notices of two changes reach the observer and the
    /// subscribers in the order the changes were made.
    delivery: Mutex<()>,
    /// Test seam on the delivery path: see [`DeliveryHooks`].
    #[cfg(any(test, feature = "test-support"))]
    hooks: Mutex<DeliveryHooks>,
    next_id: AtomicU32,
    next_nonce: AtomicU64,
    liveness: LivenessConfig,
    /// `ASSET` transfers (HDR maps) sent to joined workers so far (diagnostics).
    assets_forwarded: AtomicU64,
    /// Connections handed out by [`Self::checkout`] so far (diagnostics; a test reads it to see
    /// whether a lane took a worker).
    checkouts: AtomicU64,
    /// Running jobs that hold a late-lane feed (see [`LateFeedGuard`]); a test reads it to see
    /// that a finished job no longer takes workers.
    late_feeds: AtomicU32,
    /// The `PREPARING` counts the joined computers report while their graphics card builds its
    /// shader cache. The coordinator's warm-up tracker adds them to its own, so this
    /// registry's computers and no other coordinator's are counted.
    preparing: Arc<crate::serve::warmup::RemotePreparing>,
}

impl Registry {
    /// An empty registry with the given liveness schedule. Call
    /// [`Self::spawn_liveness`] to start pinging.
    #[must_use]
    pub fn new(liveness: LivenessConfig) -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(BTreeMap::new()),
            subscribers: Arc::new(Subscribers::default()),
            generation: Mutex::new(0),
            changed: Condvar::new(),
            observer: Mutex::new(None),
            delivery: Mutex::new(()),
            #[cfg(any(test, feature = "test-support"))]
            hooks: Mutex::new(DeliveryHooks::default()),
            next_id: AtomicU32::new(1),
            next_nonce: AtomicU64::new(1),
            liveness,
            assets_forwarded: AtomicU64::new(0),
            checkouts: AtomicU64::new(0),
            late_feeds: AtomicU32::new(0),
            preparing: Arc::default(),
        })
    }

    /// The joined computers' `PREPARING` counts: lane threads note them, and the warm-up
    /// tracker of the same coordinator reads them (see `serve::warmup::Tracker::with_remote`).
    #[must_use]
    pub const fn preparing_counts(&self) -> &Arc<crate::serve::warmup::RemotePreparing> {
        &self.preparing
    }

    /// How many `ASSET` transfers (HDR maps answering a worker's `NEED_ASSET`) the
    /// coordinator has sent to joined workers so far.
    #[must_use]
    pub fn assets_forwarded(&self) -> u64 {
        self.assets_forwarded.load(Ordering::Relaxed)
    }

    /// How many connections [`Self::checkout`] has handed out so far: a lane taking a worker
    /// moves it, a job that is over takes nothing more.
    #[must_use]
    pub fn checkouts(&self) -> u64 {
        self.checkouts.load(Ordering::Relaxed)
    }

    /// How many running jobs hold a late-lane feed right now: the feed is what takes a worker that
    /// registers while the job runs, so a job that is over must show 0 here for its share.
    #[must_use]
    pub fn late_feeds(&self) -> u32 {
        self.late_feeds.load(Ordering::SeqCst)
    }

    /// Counts a late-lane feed as open until the returned guard is dropped.
    pub(super) fn open_late_feed(self: &Arc<Self>) -> LateFeedGuard {
        self.late_feeds.fetch_add(1, Ordering::SeqCst);
        LateFeedGuard(Arc::clone(self))
    }

    /// Counts `count` more `ASSET` transfers to joined workers.
    pub(super) fn note_assets_forwarded(&self, count: u32) {
        self.assets_forwarded
            .fetch_add(u64::from(count), Ordering::Relaxed);
    }

    /// Starts the liveness thread (see the module doc comment). It holds only a `Weak`
    /// reference and exits once the registry is dropped.
    pub fn spawn_liveness(this: &Arc<Self>) {
        liveness::spawn(Arc::downgrade(this));
    }

    /// The liveness schedule this registry was built with.
    #[must_use]
    pub const fn liveness(&self) -> LivenessConfig {
        self.liveness
    }

    /// Reserves the next `worker_id` -- before `WELCOME` is written, so the id can go
    /// out in `WELCOME.registration`; [`Self::insert`] then registers the connection.
    pub fn allocate_id(&self) -> u32 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// A fresh `PING` nonce.
    pub(super) fn next_nonce(&self) -> u64 {
        self.next_nonce.fetch_add(1, Ordering::Relaxed)
    }

    /// Registers an idle, already-welcomed connection under `info.worker_id` and notifies
    /// subscribers.
    ///
    /// `connection_slot` (the worker port's cap) is released when the entry is removed.
    pub fn insert(
        &self,
        info: WorkerInfo,
        conn: Box<dyn WorkerConn>,
        connection_slot: Option<ConnectionSlot>,
    ) {
        let id = info.worker_id;
        let _order = self.lock_delivery();
        let first_of_computer = {
            let mut entries = self.lock_entries();
            let first = !shares_computer(&entries, &info);
            entries.insert(
                id,
                Entry {
                    info: info.clone(),
                    slot: Slot::Idle(conn),
                    last_traffic: Instant::now(),
                    _connection_slot: connection_slot,
                    listing: None,
                },
            );
            first
        };
        #[cfg(any(test, feature = "test-support"))]
        self.run_hook(|hooks| hooks.after_change.clone());
        self.notify();
        if first_of_computer {
            self.tell(&WorkerEvent::Joined(info));
        }
    }

    /// Registers the function told when a render computer joins or leaves (see
    /// [`WorkerEvent`]). A second call replaces the first.
    pub fn set_observer(&self, observer: impl Fn(&WorkerEvent) + Send + Sync + 'static) {
        *crate::blocks::lock::lock(&self.observer) = Some(Arc::new(observer));
    }

    fn tell(&self, event: &WorkerEvent) {
        let observer = crate::blocks::lock::lock(&self.observer).clone();
        if let Some(observer) = observer {
            observer(event);
        }
    }

    /// The current capacity snapshot (every registered connection counts, busy or not).
    #[must_use]
    pub fn capacity(&self) -> Capacity {
        let mut capacity = Capacity::default();
        for entry in self.lock_entries().values() {
            capacity.add(&entry.info.capability);
        }
        capacity
    }

    /// Every registered connection's info, with whether it is idle right now. A connection
    /// the liveness thread is pinging is not idle here (it cannot be handed out), but it is
    /// not working either: see [`Self::slots`].
    #[must_use]
    pub fn workers(&self) -> Vec<(WorkerInfo, bool)> {
        self.slots()
            .into_iter()
            .map(|(info, state)| (info, state == SlotState::Idle))
            .collect()
    }

    /// Every registered connection's info with what its slot is doing: waiting, being pinged,
    /// not answering a ping, or held by a job.
    #[must_use]
    pub fn slots(&self) -> Vec<(WorkerInfo, SlotState)> {
        self.slots_at(Instant::now())
    }

    /// [`Self::slots`] at the clock `now`, so a test decides how long a ping has been out.
    #[must_use]
    pub fn slots_at(&self, now: Instant) -> Vec<(WorkerInfo, SlotState)> {
        let overdue = self.liveness.answer_overdue_after();
        self.lock_entries()
            .values()
            .map(|e| {
                let state = match e.slot {
                    Slot::Idle(_) => SlotState::Idle,
                    Slot::Pinging if now.saturating_duration_since(e.last_traffic) > overdue => {
                        SlotState::NotAnswering
                    }
                    Slot::Pinging => SlotState::Checking,
                    Slot::CheckedOut => SlotState::Busy,
                };
                (e.info.clone(), state)
            })
            .collect()
    }

    /// A channel that receives the new [`Capacity`] after every registration or removal
    /// (for the viewer side's `CapabilityChanged`). Dropping the [`Subscription`] removes it
    /// from the registry at once.
    #[must_use]
    pub fn subscribe(&self) -> Subscription {
        let (tx, rx) = mpsc::channel();
        let id = self.subscribers.add(tx);
        Subscription {
            rx,
            id,
            list: Arc::clone(&self.subscribers),
        }
    }

    /// How many capacity listeners are registered now.
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.subscribers.lock().len()
    }

    /// The change counter: it grows whenever a connection registers, leaves or comes back
    /// idle. Read it BEFORE looking at the registry, then hand it to [`Self::wait_changed`].
    #[must_use]
    pub fn generation(&self) -> u64 {
        *self.lock_generation()
    }

    /// Blocks until the change counter differs from `seen` or `wait` has passed, and returns
    /// the counter. Returns at once when it already moved since `seen`.
    pub fn wait_changed(&self, seen: u64, wait: Duration) -> u64 {
        let guard = self.lock_generation();
        *crate::blocks::lock::wait_timeout_while(&self.changed, guard, wait, |generation| {
            *generation == seen
        })
        .0
    }

    /// [`Self::wait_changed`] with no time limit: returns only when the counter moved since
    /// `seen` (a connection, a queue or a cancel woke it through [`Self::wake`]).
    pub fn wait_until_changed(&self, seen: u64) -> u64 {
        let guard = self.lock_generation();
        *crate::blocks::lock::wait_while(&self.changed, guard, |generation| *generation == seen)
    }

    /// Moves the change counter and wakes every wait: for a waiter that leaves its place in
    /// a queue, or a run that ended, so the others look again.
    pub fn wake(&self) {
        *self.lock_generation() += 1;
        self.changed.notify_all();
    }

    fn lock_generation(&self) -> MutexGuard<'_, u64> {
        crate::blocks::lock::lock(&self.generation)
    }

    /// Borrows the lowest-id IDLE connection whose info satisfies `filter`, or `None`.
    ///
    /// The returned [`WorkerHandle`] owns the connection exclusively (one request stream
    /// at a time) and gives it back on drop; call [`WorkerHandle::discard`] instead when
    /// the stream broke. A connection being pinged at that instant is skipped, like a
    /// busy one -- retry shortly.
    pub fn checkout(
        this: &Arc<Self>,
        filter: impl Fn(&WorkerInfo) -> bool,
    ) -> Option<WorkerHandle> {
        let (info, conn, last_traffic) = this.lock_entries().values_mut().find_map(|entry| {
            if !filter(&entry.info) {
                return None;
            }
            match std::mem::replace(&mut entry.slot, Slot::CheckedOut) {
                Slot::Idle(conn) => Some((entry.info.clone(), conn, entry.last_traffic)),
                busy => {
                    entry.slot = busy;
                    None
                }
            }
        })?;
        this.checkouts.fetch_add(1, Ordering::Relaxed);
        Some(WorkerHandle {
            registry: Arc::clone(this),
            info,
            conn: Some(conn),
            last_traffic,
            tracked: false,
        })
    }

    /// Gives a checked-out or pinged connection back: idle again, with `last_traffic` as the
    /// time of its last byte.
    pub(super) fn check_in(
        &self,
        worker_id: u32,
        conn: Box<dyn WorkerConn>,
        last_traffic: Instant,
    ) {
        if let Some(entry) = self.lock_entries().get_mut(&worker_id) {
            entry.slot = Slot::Idle(conn);
            entry.last_traffic = last_traffic;
        }
        // A connection that is idle again is what a waiting request is waiting for.
        self.wake();
    }

    /// Unregisters `worker_id` (its connection, if held here, is closed by dropping it)
    /// and notifies subscribers.
    pub fn remove(&self, worker_id: u32, why: &str) {
        let _order = self.lock_delivery();
        let (removed, last_of_computer) = {
            let mut entries = self.lock_entries();
            let removed = entries.remove(&worker_id);
            let last = removed
                .as_ref()
                .is_some_and(|entry| !shares_computer(&entries, &entry.info));
            drop(entries);
            (removed, last)
        };
        #[cfg(any(test, feature = "test-support"))]
        if removed.is_some() {
            self.run_hook(|hooks| hooks.after_change.clone());
        }
        if let Some(entry) = removed {
            tracing::warn!(
                "coordinator: worker #{worker_id} ({:?}) dropped: {why}",
                entry.info.peer
            );
            let info = entry.info.clone();
            drop(entry);
            self.notify();
            if last_of_computer {
                self.tell(&WorkerEvent::Left(info));
            }
        }
    }

    /// Takes every idle connection whose last traffic is at least `ping_interval` old,
    /// marking it as being pinged. Returns `(worker_id, connection, drop deadline)`.
    pub(super) fn take_due_pings(&self, now: Instant) -> Vec<(u32, Box<dyn WorkerConn>, Instant)> {
        let mut due = Vec::new();
        for (id, entry) in self.lock_entries().iter_mut() {
            if !matches!(entry.slot, Slot::Idle(_))
                || now.duration_since(entry.last_traffic) < self.liveness.ping_interval
            {
                continue;
            }
            if let Slot::Idle(conn) = std::mem::replace(&mut entry.slot, Slot::Pinging) {
                due.push((*id, conn, entry.last_traffic + self.liveness.dead_after));
            }
        }
        due
    }

    /// Lists `listing` (the connection's line in the connection table) with `worker_id`'s
    /// entry: it is dropped, and the line with it, the moment the entry is removed. When the
    /// entry is gone already, `listing` is dropped here.
    pub fn attach_listing(&self, worker_id: u32, listing: TrackedConnection) {
        let rejected = match self.lock_entries().get_mut(&worker_id) {
            Some(entry) => {
                drop(entry.listing.replace(listing));
                None
            }
            None => Some(listing),
        };
        drop(rejected);
    }

    fn lock_delivery(&self) -> MutexGuard<'_, ()> {
        match self.delivery.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                #[cfg(any(test, feature = "test-support"))]
                self.run_hook(|hooks| hooks.waiting.clone());
                crate::blocks::lock::lock(&self.delivery)
            }
        }
    }

    /// Runs the hook `pick` selects, outside the hooks lock.
    #[cfg(any(test, feature = "test-support"))]
    fn run_hook(&self, pick: impl FnOnce(&DeliveryHooks) -> Option<DeliveryHook>) {
        let hook = pick(&crate::blocks::lock::lock(&self.hooks));
        if let Some(hook) = hook {
            hook();
        }
    }

    /// Hangs the test seam: `after_change` runs between a change of the table and its notices,
    /// `waiting` when a change has to wait for another's notices.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_delivery_hooks(
        &self,
        after_change: impl Fn() + Send + Sync + 'static,
        waiting: impl Fn() + Send + Sync + 'static,
    ) {
        *crate::blocks::lock::lock(&self.hooks) = DeliveryHooks {
            after_change: Some(Arc::new(after_change)),
            waiting: Some(Arc::new(waiting)),
        };
    }

    fn lock_entries(&self) -> MutexGuard<'_, BTreeMap<u32, Entry>> {
        crate::blocks::lock::lock(&self.entries)
    }

    fn notify(&self) {
        let capacity = self.capacity();
        self.subscribers.send_all(capacity);
        self.wake();
    }
}

/// One job's late-lane feed as the registry counts it ([`Registry::late_feeds`]): held by the
/// feed for as long as it can check a worker out.
pub(super) struct LateFeedGuard(Arc<Registry>);

impl Drop for LateFeedGuard {
    fn drop(&mut self) {
        self.0.late_feeds.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The capacity listeners of a [`Registry`], by id.
#[derive(Default)]
struct Subscribers {
    next: AtomicU64,
    senders: Mutex<BTreeMap<u64, mpsc::Sender<Capacity>>>,
}

impl Subscribers {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<u64, mpsc::Sender<Capacity>>> {
        crate::blocks::lock::lock(&self.senders)
    }

    fn add(&self, sender: mpsc::Sender<Capacity>) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.lock().insert(id, sender);
        id
    }

    /// Sends `capacity` to every listener; one whose receiver is gone is forgotten.
    fn send_all(&self, capacity: Capacity) {
        self.lock().retain(|_, tx| tx.send(capacity).is_ok());
    }
}

/// One capacity listener from [`Registry::subscribe`].
///
/// It is the receiving end of its channel (it derefs to the [`mpsc::Receiver`]). Dropping it removes the listener from the
/// registry, so the registry never keeps the senders of connections and jobs that ended.
pub struct Subscription {
    rx: mpsc::Receiver<Capacity>,
    id: u64,
    list: Arc<Subscribers>,
}

impl std::ops::Deref for Subscription {
    type Target = mpsc::Receiver<Capacity>;

    fn deref(&self) -> &Self::Target {
        &self.rx
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.list.lock().remove(&self.id);
    }
}

/// Whether another registered connection belongs to the same computer as `info` (the same
/// certificate fingerprint, so two computers with one label stay two; a connection without a
/// certificate belongs to no one else).
fn shares_computer(entries: &BTreeMap<u32, Entry>, info: &WorkerInfo) -> bool {
    info.fingerprint.is_some()
        && entries.values().any(|entry| {
            entry.info.worker_id != info.worker_id && entry.info.fingerprint == info.fingerprint
        })
}

/// Exclusive use of one joined worker connection for one request stream, from
/// [`Registry::checkout`].
///
/// Dropping it checks the connection back in (idle again); [`Self::discard`] unregisters it
/// instead.
pub struct WorkerHandle {
    registry: Arc<Registry>,
    info: WorkerInfo,
    conn: Option<Box<dyn WorkerConn>>,
    /// When the connection last saw a byte: the entry's own time at check-out, moved on by
    /// [`Self::note_traffic`].
    last_traffic: Instant,
    /// Whether the holder keeps `last_traffic` true ([`Self::track_traffic`]); an untracked
    /// handle is checked in with the time of its return.
    tracked: bool,
}

impl WorkerHandle {
    /// From now on the holder reports the connection's traffic itself
    /// ([`Self::note_traffic`]): the handle is checked back in with the time of the last byte
    /// it was told of, not with the time of its return.
    pub(super) const fn track_traffic(&mut self) {
        self.tracked = true;
    }

    /// The time of the connection's last byte, as the holder has told it.
    pub(super) const fn last_traffic(&self) -> Instant {
        self.last_traffic
    }

    /// Records that the connection carried traffic just now.
    pub(super) fn note_traffic(&mut self) {
        self.last_traffic = Instant::now();
    }

    /// Sets the time of the connection's last byte (a test sets an old one).
    #[cfg(test)]
    pub(super) const fn set_last_traffic(&mut self, at: Instant) {
        self.last_traffic = at;
    }

    /// The worker's registry info (id, capability, peer, negotiated encoding).
    #[must_use]
    pub const fn info(&self) -> &WorkerInfo {
        &self.info
    }

    /// The connection: write `ClientMessage`s, read `StreamEvent`s.
    ///
    /// Leave it with no partially read or written frame before giving it back.
    ///
    /// # Panics
    ///
    /// Never in practice: a handle holds its connection until dropped or discarded.
    pub fn stream(&mut self) -> &mut dyn WorkerConn {
        self.conn
            .as_deref_mut()
            .expect("a WorkerHandle holds its connection until dropped or discarded")
    }

    /// The stream broke (I/O error, protocol violation, deadline): close the connection
    /// and unregister the worker -- `join` reconnects on its own.
    pub fn discard(mut self, why: &str) {
        drop(self.conn.take());
        self.registry.remove(self.info.worker_id, why);
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let seen = if self.tracked {
                self.last_traffic
            } else {
                Instant::now()
            };
            self.registry.check_in(self.info.worker_id, conn, seen);
        }
    }
}
