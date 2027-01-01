//! The router's state and its transitions: pure bookkeeping, no I/O.
//!
//! [`RouterState`] is what the router keeps behind its one mutex. Every method only changes
//! books and sends on channels (the viewer sessions' and the lane threads'), so none blocks.
//! `dispatch` runs at the end of each method that can free a lane or add work.
//!
//! - `dispatch` places the queued pictures on lanes and sends them as lane requests;
//! - `events` takes what lanes report: answers, refusals, a lost or released lane;
//! - this file holds the books, the viewer side (submit, cancel, close) and the clock (tick).

mod dispatch;
mod events;

use super::{
    lane::{LaneCommand, LaneEvent, LaneKind, LaneSpec},
    queue::{QueuedItem, SessionQueues},
    served,
};
use crate::{
    blocks::wake::WakingSender,
    coordinator::{
        LaneKey,
        job::{LoadBook, Ticket},
    },
    serve::{Outgoing, QueuedBatch, check_item},
};
use pleochroma_net::messages::{BatchDone, BatchItemFailed, StreamEvent};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

/// How long the manager sleeps between passes while pictures or lanes exist.
pub(super) const BUSY_PASS_INTERVAL: Duration = Duration::from_millis(100);

/// How long the manager sleeps between passes while the router has no picture and no lane.
pub(super) const IDLE_PASS_INTERVAL: Duration = Duration::from_secs(1);

/// How long a lane with nothing outstanding stays before the router releases its connection.
pub(super) const BATCH_LANE_LINGER: Duration = Duration::from_secs(2);

/// How long the own lane may idle before it is stopped.
pub(super) const OWN_LANE_IDLE: Duration = Duration::from_secs(60);

/// How long a picture waits while no machine at all can take batches before it fails.
pub(super) const NO_LANE_GRACE: Duration = Duration::from_secs(30);

/// How often an item's lane may be lost before the item fails.
pub(super) const MAX_LOST: u8 = 3;

/// How often a lane may refuse the request holding an item before the item fails.
pub(super) const MAX_REFUSED: u8 = 2;

/// One viewer connection: where its events go and its batches in progress.
#[derive(Debug)]
struct SessionBook {
    /// The session's channel; its connection thread writes what arrives here to the wire.
    tx: mpsc::Sender<Outgoing>,
    /// The batches not yet finished, by the viewer's request id.
    batches: HashMap<u32, BatchBook>,
    /// The samples of the items answered with a picture (the session's status total).
    samples: u64,
}

/// One viewer batch in progress.
#[derive(Debug)]
struct BatchBook {
    /// How many items the batch has.
    items: usize,
    /// The ids of the items answered (a picture or a failure).
    answered: HashSet<u32>,
    /// How many of those failed.
    failed: u32,
    /// The viewer cancelled it.
    cancelled: bool,
    /// When it was submitted; every item of it was enqueued then.
    started: Instant,
    /// Items traced per machine, for the served line.
    on: BTreeMap<LaneKey, u32>,
}

/// One batch lane: its window, load and channel.
#[derive(Debug)]
struct LaneBook {
    /// Items the lane may have in flight.
    window: u16,
    /// Items sent and not yet answered.
    outstanding: u16,
    /// Pixel-samples of those items.
    outstanding_work: f64,
    /// Remote or own.
    kind: LaneKind,
    /// Commands to the lane thread.
    cmd: WakingSender<LaneCommand>,
    /// The largest picture, in pixels, the lane accepts.
    max_pixels: u32,
    /// When the lane went from no outstanding item to some.
    busy_since: Option<Instant>,
    /// When it last answered an item.
    last_answer: Option<Instant>,
    /// How far the lane's heartbeats grew since its first one; never falls.
    traced_total: u32,
    /// The heartbeat total of the lane's first heartbeat. A remote lane can take over a joined
    /// worker's batch session that an earlier lane already counted into `traced_retired`, so
    /// only growth after this base is the lane's own.
    heartbeat_base: Option<u32>,
    /// How far the rows of the lane's heartbeats grew since its first one; never falls.
    traced_rows: u64,
    /// The row total of the lane's first heartbeat, as `heartbeat_base` for samples.
    rows_base: Option<u64>,
    /// Since when nothing is outstanding.
    idle_since: Option<Instant>,
    /// `Release` or `Stop` was sent: the lane gets no more items.
    leaving: bool,
    /// The lane is to end (its setting changed): it gets no more items, and `Stop` goes to it
    /// as soon as nothing is outstanding.
    retiring: bool,
    /// Which start of the machine's lane this is; a thread that ended names it, so a newer
    /// lane of the same machine is never taken for the dead one.
    generation: u64,
}

impl LaneBook {
    /// Seconds the lane has been busy since its last answer (or since it became busy).
    fn busy_span(&self, now: Instant) -> f64 {
        let Some(busy) = self.busy_since else {
            return 0.0;
        };
        let start = self.last_answer.map_or(busy, |last| last.max(busy));
        now.saturating_duration_since(start).as_secs_f64()
    }

    /// Gives the credit of one answered item of `work` pixel-samples back.
    const fn release_credit(&mut self, work: f64, now: Instant) {
        self.outstanding = self.outstanding.saturating_sub(1);
        self.outstanding_work = (self.outstanding_work - work).max(0.0);
        if self.outstanding == 0 {
            self.outstanding_work = 0.0;
            self.busy_since = None;
            self.idle_since = Some(now);
        }
    }
}

/// One request sent to a lane: items of a single viewer batch.
#[derive(Debug)]
struct LaneRequestBook {
    /// The viewer connection.
    conn: u64,
    /// The viewer's batch request id.
    viewer_request_id: u32,
    /// The items as queued, in order, for requeueing.
    items: Vec<QueuedItem>,
    /// The ids of the items the lane answered.
    answered: HashSet<u32>,
    /// One load-book ticket per unanswered item, by item id.
    tickets: HashMap<u32, Ticket>,
    /// A `Cancel` went to the lane.
    cancel_sent: bool,
}

/// Everything the router knows: viewer sessions, the queue, the lanes and what they hold.
#[derive(Debug)]
pub(super) struct RouterState {
    /// The coordinator-wide load book.
    load: Arc<LoadBook>,
    /// The next viewer connection id.
    next_conn: u64,
    /// The viewer connections.
    sessions: HashMap<u64, SessionBook>,
    /// The pictures waiting for a lane.
    queue: SessionQueues,
    /// The batch lanes, one per machine.
    lanes: BTreeMap<LaneKey, LaneBook>,
    /// The lane requests not yet closed, by lane and lane request id.
    in_flight: BTreeMap<(LaneKey, u32), LaneRequestBook>,
    /// The traced totals of lanes that left, so the router total never falls.
    traced_retired: u64,
    /// The traced rows of lanes that left, so the router's row total never falls.
    rows_retired: u64,
    /// Since when no machine at all can take batches; `None` while one can.
    no_machine_since: Option<Instant>,
    /// The generation the next lane gets.
    next_generation: u64,
    /// Something happened that the manager has to act on (work arrived, a lane ended, the
    /// router stops); the manager clears it when it waits for its next pass.
    pass_wanted: bool,
    /// Changes whenever pictures enter the queue, including after a lost lane or refusal.
    queue_generation: u64,
    /// The viewer connections that hold a credit grant (see `Router::grant_credits`).
    grants: usize,
}

impl RouterState {
    /// An empty state on `load`.
    pub(super) fn new(load: Arc<LoadBook>) -> Self {
        Self {
            load,
            next_conn: 1,
            sessions: HashMap::new(),
            queue: SessionQueues::new(),
            lanes: BTreeMap::new(),
            in_flight: BTreeMap::new(),
            traced_retired: 0,
            rows_retired: 0,
            no_machine_since: None,
            next_generation: 1,
            pass_wanted: false,
            queue_generation: 0,
            grants: 0,
        }
    }

    /// Says the manager has work: it runs its next pass at once.
    #[cfg(test)]
    pub(super) const fn request_pass(&mut self) {
        self.pass_wanted = true;
    }

    /// Whether [`Self::request_pass`] was called since the manager last cleared it.
    pub(super) const fn pass_requested(&self) -> bool {
        self.pass_wanted
    }

    /// The manager starts its pass: the request is answered.
    pub(super) const fn clear_pass_request(&mut self) {
        self.pass_wanted = false;
    }

    /// How long the manager may sleep before its next pass when nothing wakes it: a short
    /// interval while pictures or lanes exist (the clock-driven work needs it), a long one
    /// when the router has nothing at all to do. Everything that creates work calls
    /// [`Self::request_pass`], so the long sleep never delays it.
    pub(super) fn pass_interval(&self) -> Duration {
        if self.lanes.is_empty() && self.queue.len() == 0 {
            IDLE_PASS_INTERVAL
        } else {
            BUSY_PASS_INTERVAL
        }
    }

    /// The generation a capacity check will cover, if any picture is waiting.
    pub(super) fn waiting_generation(&self) -> Option<u64> {
        self.queue.head().map(|_| self.queue_generation)
    }

    /// A retry must get a new capacity check just like a fresh submission.
    fn requeue(&mut self, conn: u64, items: Vec<QueuedItem>) {
        if !items.is_empty() {
            self.queue_generation += 1;
            self.queue.requeue_front(conn, items);
        }
    }

    /// A viewer connection took a credit grant.
    pub(super) const fn add_grant(&mut self) {
        self.grants += 1;
    }

    /// A viewer connection that held a credit grant ended.
    pub(super) const fn release_grant(&mut self) {
        self.grants = self.grants.saturating_sub(1);
    }

    /// Registers a viewer connection whose events go to `tx`; returns its connection id.
    pub(super) fn open_session(&mut self, tx: mpsc::Sender<Outgoing>) -> u64 {
        let conn = self.next_conn;
        self.next_conn += 1;
        self.sessions.insert(
            conn,
            SessionBook {
                tx,
                batches: HashMap::new(),
                samples: 0,
            },
        );
        conn
    }

    /// Takes a viewer batch: items the worker would refuse fail at once, the rest are queued.
    pub(super) fn submit(&mut self, conn: u64, batch: QueuedBatch, now: Instant) {
        let request_id = batch.request.request_id;
        let Some(session) = self.sessions.get_mut(&conn) else {
            return;
        };
        session.batches.insert(
            request_id,
            BatchBook {
                items: batch.request.items.len(),
                answered: HashSet::new(),
                failed: 0,
                cancelled: false,
                started: now,
                on: BTreeMap::new(),
            },
        );
        let mut accepted = Vec::new();
        for item in batch.request.items {
            match check_item(&item) {
                Ok(()) => accepted.push(item),
                Err(reason) => {
                    self.fail_item(conn, request_id, item.item_id, reason);
                }
            }
        }
        if !accepted.is_empty() {
            self.queue_generation += 1;
            self.queue.push_batch(conn, request_id, accepted, now);
        }
        self.finish_if_done(conn, request_id);
        self.pass_wanted = true;
        self.dispatch(now, None);
    }

    /// Cancels a viewer batch: its queued items go, its lane requests are cancelled.
    pub(super) fn cancel(&mut self, conn: u64, request_id: u32, now: Instant) {
        self.cancel_batch(conn, request_id, now);
        self.finish_if_done(conn, request_id);
        self.pass_wanted = true;
        self.dispatch(now, None);
    }

    /// Forgets a viewer connection that is gone; nothing is sent to it.
    pub(super) fn close_session(&mut self, conn: u64, now: Instant) {
        let ids: Vec<u32> = self
            .sessions
            .get(&conn)
            .map_or_else(Vec::new, |s| s.batches.keys().copied().collect());
        for id in ids {
            self.cancel_batch(conn, id, now);
        }
        drop(self.queue.remove_conn(conn));
        self.sessions.remove(&conn);
        self.pass_wanted = true;
        self.dispatch(now, None);
    }

    /// A lane the manager is about to start (its thread may run only after this call, so its
    /// first event finds it in the books); dispatches at once. Returns the lane's generation.
    pub(super) fn add_lane(&mut self, key: LaneKey, spec: LaneSpec, now: Instant) -> u64 {
        served::log_lane_acquired(&key, spec.window);
        let generation = self.next_generation;
        self.next_generation += 1;
        self.pass_wanted = true;
        self.lanes.insert(
            key,
            LaneBook {
                window: spec.window,
                outstanding: 0,
                outstanding_work: 0.0,
                kind: spec.kind,
                cmd: spec.cmd,
                max_pixels: spec.max_pixels,
                busy_since: None,
                last_answer: None,
                traced_total: 0,
                heartbeat_base: None,
                traced_rows: 0,
                rows_base: None,
                idle_since: Some(now),
                leaving: false,
                retiring: false,
                generation,
            },
        );
        self.dispatch(now, None);
        generation
    }

    /// Takes lane `key` of `generation` out of the books because its thread is gone without a
    /// last report (it panicked, or could not be started): its unanswered items go back to
    /// their queues, counting a loss when `lost`. `false` when that generation is no longer in
    /// the books (it reported its end, or a newer lane of the machine took its place).
    pub(super) fn end_lane(
        &mut self,
        key: &LaneKey,
        generation: u64,
        lost: bool,
        now: Instant,
    ) -> bool {
        if self
            .lanes
            .get(key)
            .is_none_or(|lane| lane.generation != generation)
        {
            return false;
        }
        served::log_lane_lost(key, "its thread ended without a last report");
        self.remove_lane(key, lost, now);
        self.dispatch(now, None);
        true
    }

    /// Ends the lane of machine `key` once its outstanding items are answered: it gets no new
    /// item from now on and `Stop` goes to it when it is idle. What it holds is not cancelled,
    /// so a batch that runs on it finishes. The next item that needs a lane of `key` opens a
    /// new one.
    pub(super) fn retire_lane(&mut self, key: &LaneKey) {
        if let Some(lane) = self.lanes.get_mut(key) {
            lane.retiring = true;
        }
    }

    /// Takes one event of lane `key`, then places whatever can go.
    pub(super) fn on_event(&mut self, key: &LaneKey, event: LaneEvent, now: Instant) {
        self.apply_event(key, event, now);
        self.dispatch(now, None);
    }

    /// The time-based work. `can_batch`: whether any machine can take batches right now (an
    /// open lane, the own lane configured, or a registered joined computer with batch credits).
    /// The no-machine grace runs from when the last machine went or from the batch's start,
    /// whichever is later. `capacity` gives the queue generation before the manager
    /// checked all eligible machines and the largest picture they accept, in pixels.
    pub(super) fn tick(&mut self, now: Instant, can_batch: bool, capacity: Option<(u64, u32)>) {
        if can_batch {
            self.no_machine_since = None;
        } else {
            let since = *self.no_machine_since.get_or_insert(now);
            self.expire_waiting(now, since);
        }
        self.dispatch(now, capacity);
        self.release_idle_lanes(now);
    }

    /// The router-wide traced total of every lane that ever ran, each counted from its first
    /// heartbeat; never falls.
    pub(super) fn traced_total(&self) -> u32 {
        let sum = self.lanes.values().fold(self.traced_retired, |sum, lane| {
            sum.saturating_add(u64::from(lane.traced_total))
        });
        u32::try_from(sum).unwrap_or(u32::MAX)
    }

    /// The router-wide row total of every lane that ever ran, counted like
    /// [`Self::traced_total`]; never falls.
    pub(super) fn traced_rows(&self) -> u64 {
        self.lanes.values().fold(self.rows_retired, |sum, lane| {
            sum.saturating_add(lane.traced_rows)
        })
    }

    /// The samples of `conn`'s answered items (its status total).
    pub(super) fn session_samples(&self, conn: u64) -> u32 {
        let samples = self.sessions.get(&conn).map_or(0, |s| s.samples);
        u32::try_from(samples).unwrap_or(u32::MAX)
    }

    /// The credits a viewer connection starting now is granted: its share of the lane windows
    /// among the connections that already hold a grant and itself, at least four. `pending` is
    /// the summed window of machines that can take batches but have no lane yet.
    pub(super) fn credits_for_new_connection(&self, pending: u32) -> u16 {
        let open = self.lanes.values().fold(0_u32, |sum, lane| {
            sum.saturating_add(u32::from(lane.window))
        });
        let window = open.saturating_add(pending).max(10);
        let holders = u32::try_from(self.grants).unwrap_or(u32::MAX);
        let share = window / holders.saturating_add(1);
        u16::try_from(share.max(4)).unwrap_or(u16::MAX)
    }

    /// Whether a lane of machine `key` is in the books (a leaving one included).
    pub(super) fn has_lane(&self, key: &LaneKey) -> bool {
        self.lanes.contains_key(key)
    }

    /// Pictures waiting for a lane.
    pub(super) fn queued(&self) -> usize {
        self.queue.len()
    }

    /// Stops every lane, drops every session's sender and clears every book.
    pub(super) fn stop_all(&mut self) {
        self.pass_wanted = true;
        for lane in self.lanes.values_mut() {
            lane.leaving = true;
            let _ = lane.cmd.send(LaneCommand::Stop);
        }
        for lane in self.lanes.values() {
            self.traced_retired = self
                .traced_retired
                .saturating_add(u64::from(lane.traced_total));
            self.rows_retired = self.rows_retired.saturating_add(lane.traced_rows);
        }
        self.lanes.clear();
        self.in_flight.clear();
        self.sessions.clear();
        self.queue = SessionQueues::new();
    }

    /// Sends one event to a session, if it is still there.
    fn send_event(&self, conn: u64, event: StreamEvent, payload: Option<Vec<u8>>) {
        if let Some(session) = self.sessions.get(&conn) {
            let _ = session.tx.send((event, payload));
        }
    }

    /// Whether the viewer batch exists and is not cancelled.
    fn batch_live(&self, conn: u64, request_id: u32) -> bool {
        self.sessions
            .get(&conn)
            .and_then(|s| s.batches.get(&request_id))
            .is_some_and(|b| !b.cancelled)
    }

    /// Answers a viewer item with a failure. `false` when it was dropped: the batch is gone or
    /// cancelled, or the item was answered already.
    fn fail_item(&mut self, conn: u64, request_id: u32, item_id: u32, reason: String) -> bool {
        let Some(batch) = self
            .sessions
            .get_mut(&conn)
            .and_then(|s| s.batches.get_mut(&request_id))
        else {
            return false;
        };
        if batch.cancelled || !batch.answered.insert(item_id) {
            return false;
        }
        batch.failed += 1;
        let failed = BatchItemFailed {
            request_id,
            item_id,
            reason,
        };
        self.send_event(conn, StreamEvent::BatchItemFailed(failed), None);
        true
    }

    /// Ends the viewer batch when it is complete: every item answered, or cancelled with none of
    /// its lane requests in flight. Its `BatchDone` is its last event and goes out once.
    fn finish_if_done(&mut self, conn: u64, request_id: u32) {
        let Some(batch) = self
            .sessions
            .get(&conn)
            .and_then(|s| s.batches.get(&request_id))
        else {
            return;
        };
        let in_flight = self
            .in_flight
            .values()
            .any(|r| r.conn == conn && r.viewer_request_id == request_id);
        let done = if batch.cancelled {
            !in_flight
        } else {
            batch.answered.len() >= batch.items
        };
        if !done {
            return;
        }
        let Some(batch) = self
            .sessions
            .get_mut(&conn)
            .and_then(|s| s.batches.remove(&request_id))
        else {
            return;
        };
        let done = BatchDone {
            request_id,
            cancelled: batch.cancelled,
        };
        self.send_event(conn, StreamEvent::BatchDone(done), None);
        served::log_batch_served(
            request_id,
            batch.items,
            batch.failed,
            batch.cancelled,
            &batch.on,
            batch.started.elapsed(),
        );
    }

    /// Marks a batch cancelled, drops its queued items and cancels its lane requests.
    fn cancel_batch(&mut self, conn: u64, request_id: u32, now: Instant) {
        let Some(batch) = self
            .sessions
            .get_mut(&conn)
            .and_then(|s| s.batches.get_mut(&request_id))
        else {
            return;
        };
        if batch.cancelled {
            return;
        }
        batch.cancelled = true;
        drop(self.queue.remove_batch(conn, request_id));
        let mut gone: Vec<LaneKey> = Vec::new();
        for ((key, id), request) in &mut self.in_flight {
            if request.cancel_sent
                || request.conn != conn
                || request.viewer_request_id != request_id
            {
                continue;
            }
            request.cancel_sent = true;
            let dead = self
                .lanes
                .get(key)
                .is_some_and(|lane| lane.cmd.send(LaneCommand::Cancel(*id)).is_err());
            if dead && !gone.contains(key) {
                gone.push(key.clone());
            }
        }
        self.drop_dead_lanes(&gone, now);
    }

    /// Takes the lanes whose thread is gone (a command to it found its channel closed) out of
    /// the books, as lost: what they held goes back to the queues.
    fn drop_dead_lanes(&mut self, gone: &[LaneKey], now: Instant) {
        for key in gone {
            served::log_lane_lost(key, "its thread ended");
            self.remove_lane(key, true, now);
        }
    }

    /// Fails the queued items of batches that waited [`NO_LANE_GRACE`] while no machine could take
    /// them, counted from `since` (when the last machine went) or from the batch's start,
    /// whichever is later.
    fn expire_waiting(&mut self, now: Instant, since: Instant) {
        let expired: Vec<(u64, u32)> = self
            .sessions
            .iter()
            .flat_map(|(conn, session)| {
                session
                    .batches
                    .iter()
                    .filter(|(_, b)| {
                        !b.cancelled
                            && now.saturating_duration_since(b.started.max(since)) >= NO_LANE_GRACE
                    })
                    .map(move |(id, _)| (*conn, *id))
            })
            .collect();
        for (conn, request_id) in expired {
            for queued in self.queue.remove_batch(conn, request_id) {
                self.fail_item(
                    conn,
                    request_id,
                    queued.item.item_id,
                    "no render computer of this coordinator takes batches right now".to_owned(),
                );
            }
            self.finish_if_done(conn, request_id);
        }
    }

    /// Sends `Release` to remote lanes idle for the linger and `Stop` to an own lane idle long.
    fn release_idle_lanes(&mut self, now: Instant) {
        let mut gone: Vec<LaneKey> = Vec::new();
        for (key, lane) in &mut self.lanes {
            if lane.leaving || lane.outstanding > 0 {
                continue;
            }
            let command = if lane.retiring {
                LaneCommand::Stop
            } else {
                let Some(since) = lane.idle_since else {
                    continue;
                };
                let (limit, command) = match lane.kind {
                    LaneKind::Remote => (BATCH_LANE_LINGER, LaneCommand::Release),
                    LaneKind::Own => (OWN_LANE_IDLE, LaneCommand::Stop),
                };
                if now.saturating_duration_since(since) < limit {
                    continue;
                }
                command
            };
            lane.leaving = true;
            // A closed channel means the thread is gone and no `Released` will ever come.
            if lane.cmd.send(command).is_err() {
                gone.push(key.clone());
            }
        }
        self.drop_dead_lanes(&gone, now);
        if !gone.is_empty() {
            self.dispatch(now, None);
        }
    }
}
