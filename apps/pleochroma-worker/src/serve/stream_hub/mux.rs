//! The pure part of the stream hub: per-connection sub-queues served round-robin, and the
//! routing of outcomes back to the connection, request and item that asked.
//!
//! Nothing here knows about the GPU. [`HubCore`] is generic over the routing tag `T`, the
//! queued item `P` and the outcome `O`, so the tests drive it with a fake stream and the GPU
//! hub (`super::gpu`) instantiates it with its own types.
//!
//! # Determinism
//!
//! Every decision is made from ordered structures: the lanes are a `Vec` in registration
//! order with one cursor, each lane is a FIFO. The `HashMap`s hold routes and sinks and are
//! only ever looked up by key, never iterated to decide anything.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Condvar, Mutex, MutexGuard, mpsc},
    time::Duration,
};

/// One connection's bounded sub-queue.
struct Lane<T> {
    conn: u64,
    capacity: usize,
    queue: VecDeque<T>,
}

/// Why [`RoundRobin::push`] refused an item; the item comes back.
pub enum PushError<T> {
    /// The connection's lane is full.
    Full(T),
    /// The connection has no lane.
    Unknown(T),
}

/// Bounded FIFO lanes, one per connection, served in turn.
pub struct RoundRobin<T> {
    lanes: Vec<Lane<T>>,
    /// The lane the next [`Self::pop`] looks at first.
    cursor: usize,
}

impl<T> Default for RoundRobin<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> RoundRobin<T> {
    /// No lanes.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            lanes: Vec::new(),
            cursor: 0,
        }
    }

    /// Adds `conn`'s lane, holding at most `capacity` items (at least one).
    pub fn add_lane(&mut self, conn: u64, capacity: usize) {
        self.lanes.push(Lane {
            conn,
            capacity: capacity.max(1),
            queue: VecDeque::new(),
        });
    }

    /// Removes `conn`'s lane and returns the items still in it, oldest first.
    pub fn remove_lane(&mut self, conn: u64) -> Vec<T> {
        let Some(index) = self.lanes.iter().position(|lane| lane.conn == conn) else {
            return Vec::new();
        };
        let lane = self.lanes.remove(index);
        if index < self.cursor {
            self.cursor -= 1;
        }
        if self.cursor >= self.lanes.len() {
            self.cursor = 0;
        }
        lane.queue.into_iter().collect()
    }

    /// Whether `conn` has a lane.
    #[must_use]
    pub fn has_lane(&self, conn: u64) -> bool {
        self.lanes.iter().any(|lane| lane.conn == conn)
    }

    /// Whether `conn`'s lane has a free slot.
    #[must_use]
    pub fn has_room(&self, conn: u64) -> bool {
        self.lanes
            .iter()
            .find(|lane| lane.conn == conn)
            .is_some_and(|lane| lane.queue.len() < lane.capacity)
    }

    /// Queues `item` at the end of `conn`'s lane.
    ///
    /// # Errors
    ///
    /// [`PushError::Full`] or [`PushError::Unknown`], each handing the item back.
    pub fn push(&mut self, conn: u64, item: T) -> Result<(), PushError<T>> {
        match self.lanes.iter_mut().find(|lane| lane.conn == conn) {
            None => Err(PushError::Unknown(item)),
            Some(lane) if lane.queue.len() >= lane.capacity => Err(PushError::Full(item)),
            Some(lane) => {
                lane.queue.push_back(item);
                Ok(())
            }
        }
    }

    /// Takes the oldest item of the next non-empty lane after the one served last, with that
    /// lane's connection.
    ///
    /// Every non-empty lane is served within one turn of the lanes, so a connection never
    /// waits behind more than `lane_count() - 1` items of the others.
    pub fn pop(&mut self) -> Option<(u64, T)> {
        let count = self.lanes.len();
        for step in 0..count {
            let index = (self.cursor + step) % count;
            if let Some(item) = self.lanes[index].queue.pop_front() {
                self.cursor = (index + 1) % count;
                return Some((self.lanes[index].conn, item));
            }
        }
        None
    }

    /// The number of lanes.
    #[must_use]
    pub const fn lane_count(&self) -> usize {
        self.lanes.len()
    }

    /// The number of items queued across every lane.
    #[must_use]
    pub fn queued(&self) -> usize {
        self.lanes.iter().map(|lane| lane.queue.len()).sum()
    }
}

/// Hub ids and the route of each: which connection and which tag asked for it.
pub struct Router<T> {
    next_id: u64,
    routes: HashMap<u64, (u64, T)>,
}

impl<T> Default for Router<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Router<T> {
    /// No routes; the first id is 0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_id: 0,
            routes: HashMap::new(),
        }
    }

    /// Registers a route for `conn` and returns its fresh hub id.
    pub fn insert(&mut self, conn: u64, tag: T) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.routes.insert(id, (conn, tag));
        id
    }

    /// Removes and returns the route of `id`.
    pub fn take(&mut self, id: u64) -> Option<(u64, T)> {
        self.routes.remove(&id)
    }

    /// Drops the route of `id`.
    pub fn forget(&mut self, id: u64) {
        self.routes.remove(&id);
    }

    /// The number of open routes.
    #[cfg(test)]
    #[must_use]
    pub fn len(&self) -> usize {
        self.routes.len()
    }
}

/// What a connection receives for one item: the tag it submitted it with and the outcome.
#[derive(Debug, PartialEq, Eq)]
pub struct Delivery<T, O> {
    /// The tag the item was submitted with.
    pub tag: T,
    /// What became of it.
    pub outcome: O,
}

/// An item waiting in a lane, with the hub id its route is filed under.
struct Queued<P> {
    id: u64,
    body: P,
}

/// What [`HubCore::next`] found.
pub enum Next<P> {
    /// The next item in round-robin order, with its hub id.
    Item(u64, P),
    /// Nothing arrived within the limit given to [`HubCore::next`].
    Idle,
    /// The hub was closed.
    Closed,
}

struct State<T, P, O> {
    lanes: RoundRobin<Queued<P>>,
    router: Router<T>,
    sinks: HashMap<u64, mpsc::Sender<Delivery<T, O>>>,
    next_conn: u64,
    closed: bool,
    /// Submits waiting for room (counted only in tests).
    #[cfg(test)]
    waiting: usize,
}

/// The shared state of one hub: the lanes, the router and every connection's delivery sink.
pub struct HubCore<T, P, O> {
    state: Mutex<State<T, P, O>>,
    /// Raised when an item was queued or the hub closed.
    work: Condvar,
    /// Raised when a lane gained room, a lane went away or the hub closed.
    space: Condvar,
    /// Raised only when the hub closed; the router waits on it while no stream is open.
    closing: Condvar,
    /// The router's one inbox: the stream's outcomes, the end of a stream and the close.
    events: mpsc::Sender<RouterEvent<O>>,
    /// The receiving end of [`Self::events`], taken once by the router.
    router_inbox: Mutex<Option<mpsc::Receiver<RouterEvent<O>>>>,
}

/// What the router waits for while a stream is open. Everything that can end its wait arrives in
/// one channel, so the wait has no timeout and the order of the events is the channel's order.
#[derive(Debug, PartialEq, Eq)]
pub enum RouterEvent<O> {
    /// The stream produced this outcome.
    Outcome(O),
    /// The stream with this generation ended (its feeder is gone).
    StreamEnded(u64),
    /// The hub was closed ([`HubCore::close`]).
    Closed,
}

/// Blocks until the next event of the router's inbox. An inbox whose senders are all gone reads
/// as a close.
pub fn wait_event<O>(inbox: &mpsc::Receiver<RouterEvent<O>>) -> RouterEvent<O> {
    inbox.recv().unwrap_or(RouterEvent::Closed)
}

/// What wakes the submits that wait for room at a hub. [`HubCore`] is the production one; a test
/// gives a recording one, so the step before it (a pipeline that raised a cancel flag) is
/// checked without a hub and without a GPU.
pub trait WakeSubmitters: Send + Sync {
    /// Makes every waiting submit test its `give_up` again, as [`HubCore::wake_submitters`].
    fn wake_submitters(&self);
}

impl<T: Send, P: Send, O: Send> WakeSubmitters for HubCore<T, P, O> {
    fn wake_submitters(&self) {
        Self::wake_submitters(self);
    }
}

impl<T, P, O> Default for HubCore<T, P, O> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, P, O> HubCore<T, P, O> {
    /// An open hub without connections.
    #[must_use]
    pub fn new() -> Self {
        let (events, inbox) = mpsc::channel();
        Self {
            events,
            router_inbox: Mutex::new(Some(inbox)),
            state: Mutex::new(State {
                lanes: RoundRobin::new(),
                router: Router::new(),
                sinks: HashMap::new(),
                next_conn: 0,
                closed: false,
                #[cfg(test)]
                waiting: 0,
            }),
            work: Condvar::new(),
            space: Condvar::new(),
            closing: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T, P, O>> {
        crate::blocks::lock::lock(&self.state)
    }

    /// Adds a connection with a lane of `capacity` items; returns its id and the receiver of
    /// its deliveries.
    pub fn register(&self, capacity: usize) -> (u64, mpsc::Receiver<Delivery<T, O>>) {
        let (sink, deliveries) = mpsc::channel();
        let conn = {
            let mut state = self.lock();
            let conn = state.next_conn;
            state.next_conn += 1;
            state.lanes.add_lane(conn, capacity);
            state.sinks.insert(conn, sink);
            conn
        };
        (conn, deliveries)
    }

    /// Removes a connection: its queued items and their routes are dropped, and outcomes of
    /// its items already at the stream are dropped when they arrive.
    pub fn unregister(&self, conn: u64) {
        {
            let mut state = self.lock();
            for queued in state.lanes.remove_lane(conn) {
                state.router.forget(queued.id);
            }
            state.sinks.remove(&conn);
        }
        self.space.notify_all();
    }

    /// Queues `body` in `conn`'s lane under `tag`, waiting while the lane is full, and
    /// returns its hub id.
    ///
    /// # Errors
    ///
    /// Hands `body` back when the hub is closed, `conn` is not registered, or `give_up`
    /// returns true while the lane is still full. `give_up` is tested only when something
    /// wakes the wait, so whoever makes it true must call [`Self::wake_submitters`] after.
    pub fn submit(&self, conn: u64, tag: T, body: P, give_up: &dyn Fn() -> bool) -> Result<u64, P> {
        let mut state = self.lock();
        loop {
            if state.closed || !state.lanes.has_lane(conn) {
                return Err(body);
            }
            if state.lanes.has_room(conn) {
                break;
            }
            if give_up() {
                return Err(body);
            }
            // No timeout: a pop, an unregister, the close and [`Self::wake_submitters`] (what a
            // cancel calls after raising its flag) all notify `space`.
            #[cfg(test)]
            {
                state.waiting += 1;
            }
            state = crate::blocks::lock::wait(&self.space, state);
            #[cfg(test)]
            {
                state.waiting -= 1;
            }
        }
        let id = state.router.insert(conn, tag);
        match state.lanes.push(conn, Queued { id, body }) {
            Ok(()) => {
                drop(state);
                self.work.notify_one();
                Ok(id)
            }
            Err(PushError::Full(queued) | PushError::Unknown(queued)) => {
                state.router.forget(id);
                drop(state);
                Err(queued.body)
            }
        }
    }

    /// Wakes every submit that waits for room, so it tests its `give_up` again. Call it after
    /// raising whatever `give_up` reads (a cancel flag). It takes the state lock first: a submit
    /// tests `give_up` and starts waiting without releasing that lock in between, so the wake
    /// cannot fall into the gap and be lost.
    pub fn wake_submitters(&self) {
        drop(self.lock());
        self.space.notify_all();
    }

    /// How many submits are waiting for room right now (a test's seam: proof that a wait began
    /// and that a wake, not a timer, ended it).
    #[cfg(test)]
    #[must_use]
    pub fn waiting_submits(&self) -> usize {
        self.lock().waiting
    }

    /// The next item in round-robin order. With `wait` of `None` it blocks until an item is
    /// queued or the hub closes (both raise the `work` condition, so an idle pump costs no
    /// wake-ups); with `Some(wait)` it gives up after that long with [`Next::Idle`].
    pub fn next(&self, wait: Option<Duration>) -> Next<P> {
        let mut state = self.lock();
        loop {
            if state.closed {
                return Next::Closed;
            }
            if let Some((_, queued)) = state.lanes.pop() {
                drop(state);
                self.space.notify_all();
                return Next::Item(queued.id, queued.body);
            }
            let Some(wait) = wait else {
                state = crate::blocks::lock::wait(&self.work, state);
                continue;
            };
            let (guard, timeout) = crate::blocks::lock::wait_timeout(&self.work, state, wait);
            state = guard;
            if timeout.timed_out() && state.lanes.queued() == 0 {
                return Next::Idle;
            }
        }
    }

    /// Waits until the hub is closed or `limit` has passed; returns whether it is closed. The
    /// router's wait while no stream is open: it ends at once on [`Self::close`] instead of
    /// sleeping a fixed step. It waits on its own condition, so it never takes the wake-up
    /// that belongs to the pump.
    #[cfg(any(feature = "gpu", test))]
    pub fn wait_closed(&self, limit: Duration) -> bool {
        let deadline = std::time::Instant::now() + limit;
        let mut state = self.lock();
        while !state.closed {
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else {
                break;
            };
            if left.is_zero() {
                break;
            }
            state = crate::blocks::lock::wait_timeout(&self.closing, state, left).0;
        }
        state.closed
    }

    /// Sends `outcome` to the connection that submitted hub id `id`, with its tag. An item whose
    /// connection is gone is dropped.
    pub fn deliver(&self, id: u64, outcome: O) {
        let mut state = self.lock();
        let route = state.router.take(id);
        let target =
            route.and_then(|(conn, tag)| state.sinks.get(&conn).map(|sink| (sink.clone(), tag)));
        drop(state);
        if let Some((sink, tag)) = target {
            let _ = sink.send(Delivery { tag, outcome });
        }
    }

    /// The number of registered connections.
    #[must_use]
    pub fn active(&self) -> usize {
        self.lock().lanes.lane_count()
    }

    /// The number of items waiting in lanes.
    #[cfg(feature = "gpu")]
    #[must_use]
    pub fn queued(&self) -> usize {
        self.lock().lanes.queued()
    }

    /// The number of items submitted whose outcome has not been delivered yet.
    #[cfg(test)]
    #[must_use]
    pub fn open_routes(&self) -> usize {
        self.lock().router.len()
    }

    /// Whether [`Self::close`] was called.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.lock().closed
    }

    /// Closes the hub: waiting submits and the pump return, and the router's inbox gets
    /// [`RouterEvent::Closed`] behind every event posted before.
    pub fn close(&self) {
        self.lock().closed = true;
        self.work.notify_all();
        self.space.notify_all();
        self.closing.notify_all();
        // The inbox may be gone already (the router ended): nobody is left to wake.
        let _ = self.events.send(RouterEvent::Closed);
    }

    /// A sender into the router's inbox, for whatever produces its events (the stream's sink).
    #[must_use]
    pub fn events(&self) -> mpsc::Sender<RouterEvent<O>> {
        self.events.clone()
    }

    /// The router's inbox; `Some` once, for the router.
    #[must_use]
    pub fn take_router_inbox(&self) -> Option<mpsc::Receiver<RouterEvent<O>>> {
        crate::blocks::lock::lock(&self.router_inbox).take()
    }
}

/// Moves items from the lanes to the stream in round-robin order until the hub closes.
///
/// `send` hands one item (with its hub id) to the stream. It returns the outcome to deliver
/// at once when the stream cannot take the item, so that the item is still answered.
pub fn pump<T, P, O>(core: &HubCore<T, P, O>, mut send: impl FnMut(u64, P) -> Result<(), O>) {
    loop {
        match core.next(None) {
            Next::Item(id, body) => {
                if let Err(outcome) = send(id, body) {
                    core.deliver(id, outcome);
                }
            }
            // Without a limit the wait ends only with an item or the close.
            Next::Idle => {}
            Next::Closed => return,
        }
    }
}
