//! The central queue: pictures of every viewer connection, served round-robin by connection.
//!
//! Pure data, no locks. The router keeps one [`SessionQueues`] behind its mutex. Each viewer
//! connection has its own FIFO of [`QueuedItem`]s; a cursor walks the connections that have work.
//! The cursor moves only on [`SessionQueues::advance`], so the caller can peek at
//! [`SessionQueues::head`], place it and take a run before it gives the turn away.

use super::place::{pixels_of, work_of};
use pleochroma_net::messages::BatchItem;
use std::{
    collections::{BTreeMap, VecDeque},
    time::Instant,
};

/// One picture waiting for a lane.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct QueuedItem {
    /// The viewer connection the picture belongs to.
    pub(super) conn: u64,
    /// The viewer's batch request id.
    pub(super) viewer_request_id: u32,
    /// The picture itself.
    pub(super) item: BatchItem,
    /// Pixel-samples of the picture.
    pub(super) work: f64,
    /// When the picture first entered the queue (kept when it is requeued).
    pub(super) enqueued: Instant,
    /// How often its lane was lost while it was outstanding.
    pub(super) lost: u8,
    /// How often a lane refused the request holding it.
    pub(super) refused: u8,
}

/// Per-connection FIFOs with a round-robin cursor.
#[derive(Debug, Default)]
pub(super) struct SessionQueues {
    /// The queue of each known connection (possibly empty until the next prune).
    queues: BTreeMap<u64, VecDeque<QueuedItem>>,
    /// The rotation: connections in the order they joined it.
    order: Vec<u64>,
    /// Index into `order` of the connection whose turn it is.
    cursor: usize,
}

impl SessionQueues {
    /// An empty queue set.
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Puts `conn` at the end of the rotation, dropping its old place if it had an empty queue.
    fn join_at_end(&mut self, conn: u64) {
        if self.queues.get(&conn).is_some_and(|q| !q.is_empty()) {
            return;
        }
        self.unlink(conn);
        self.queues.entry(conn).or_default();
        self.order.push(conn);
    }

    /// Takes `conn` out of the rotation, keeping the cursor on the same connection.
    fn unlink(&mut self, conn: u64) {
        if let Some(pos) = self.order.iter().position(|&c| c == conn) {
            self.order.remove(pos);
            if pos < self.cursor {
                self.cursor -= 1;
            }
            if self.cursor >= self.order.len() {
                self.cursor = 0;
            }
        }
    }

    /// Drops every connection whose queue is empty, keeping the cursor on its connection.
    fn prune(&mut self) {
        let queues = &self.queues;
        let live = |c: &u64| queues.get(c).is_some_and(|q| !q.is_empty());
        let before = self.order[..self.cursor.min(self.order.len())]
            .iter()
            .filter(|c| live(c))
            .count();
        self.order.retain(|c| live(c));
        self.queues.retain(|_, q| !q.is_empty());
        self.cursor = if self.order.is_empty() {
            0
        } else {
            before % self.order.len()
        };
    }

    /// Queues a viewer batch behind everything of its connection, keeping the item order.
    pub(super) fn push_batch(
        &mut self,
        conn: u64,
        request_id: u32,
        items: Vec<BatchItem>,
        now: Instant,
    ) {
        if items.is_empty() {
            return;
        }
        self.join_at_end(conn);
        let queue = self.queues.entry(conn).or_default();
        for item in items {
            queue.push_back(QueuedItem {
                conn,
                viewer_request_id: request_id,
                work: work_of(&item),
                item,
                enqueued: now,
                lost: 0,
                refused: 0,
            });
        }
    }

    /// Puts `items` back before everything else of `conn`, in the order given.
    pub(super) fn requeue_front(&mut self, conn: u64, items: Vec<QueuedItem>) {
        if items.is_empty() {
            return;
        }
        self.join_at_end(conn);
        let queue = self.queues.entry(conn).or_default();
        for item in items.into_iter().rev() {
            queue.push_front(item);
        }
    }

    /// Removes and returns every queued item of one viewer batch.
    pub(super) fn remove_batch(&mut self, conn: u64, request_id: u32) -> Vec<QueuedItem> {
        let Some(queue) = self.queues.get_mut(&conn) else {
            return Vec::new();
        };
        let (gone, keep): (Vec<_>, Vec<_>) = queue
            .drain(..)
            .partition(|q| q.viewer_request_id == request_id);
        queue.extend(keep);
        gone
    }

    /// Removes a connection and returns its queued items.
    pub(super) fn remove_conn(&mut self, conn: u64) -> Vec<QueuedItem> {
        self.unlink(conn);
        self.queues.remove(&conn).map_or_else(Vec::new, Vec::from)
    }

    /// The front item of the connection whose turn it is, skipping connections without work.
    pub(super) fn head(&self) -> Option<&QueuedItem> {
        let n = self.order.len();
        (0..n)
            .map(|k| self.order[(self.cursor + k) % n])
            .find_map(|c| self.queues.get(&c).and_then(VecDeque::front))
    }

    /// Takes up to `max` consecutive front items of `conn` that belong to batch `request_id`.
    pub(super) fn take_run(&mut self, conn: u64, request_id: u32, max: usize) -> Vec<QueuedItem> {
        let mut run = Vec::new();
        if let Some(queue) = self.queues.get_mut(&conn) {
            while run.len() < max
                && queue
                    .front()
                    .is_some_and(|q| q.viewer_request_id == request_id)
            {
                run.extend(queue.pop_front());
            }
        }
        run
    }

    /// Gives the turn to the connection after `served`, the one whose item was just taken, and
    /// drops connections without work. The turn is relative to the connection that was served:
    /// when its queue just ran dry, the connection after it is next, not the one after that.
    /// A `served` that is not in the rotation (it left meanwhile) leaves the cursor where it is.
    pub(super) fn advance(&mut self, served: u64) {
        if let Some(pos) = self.order.iter().position(|&c| c == served) {
            self.cursor = (pos + 1) % self.order.len();
        }
        self.prune();
    }

    /// Number of queued items over all connections.
    pub(super) fn len(&self) -> usize {
        self.queues.values().map(VecDeque::len).sum()
    }
}

/// Pixels of a queued picture, for placement.
pub(super) const fn pixels(queued: &QueuedItem) -> u32 {
    pixels_of(&queued.item)
}
