//! What lanes report: answers, refusals and a lane's end.

use super::{
    super::{lane::LaneEvent, queue::QueuedItem, served},
    MAX_LOST, MAX_REFUSED, RouterState,
};
use crate::coordinator::LaneKey;
use pleochroma_net::messages::{
    BatchItemDoneHeader, BatchItemFailed, BatchItemProgress, ErrorMsg, StreamEvent,
};
use std::time::Instant;

/// What taking one answered item out of its lane request tells the router.
struct Taken {
    /// The viewer connection the item belongs to.
    conn: u64,
    /// The viewer's batch request id.
    request_id: u32,
    /// The item's pixel-samples.
    work: f64,
    /// Seconds the lane was busy on it, for the rate.
    busy_secs: f64,
}

impl RouterState {
    /// Applies one event of lane `key`; an event of a lane not in the books is ignored.
    pub(super) fn apply_event(&mut self, key: &LaneKey, event: LaneEvent, now: Instant) {
        if !self.lanes.contains_key(key) {
            tracing::debug!(lane = %key, "coordinator: an event of an unknown batch lane");
            return;
        }
        match event {
            LaneEvent::Item(event, payload) => self.on_item(key, event, payload, now),
            LaneEvent::Error(id, message) => self.on_request_error(key, id, &message, now),
            LaneEvent::Lost(why) => {
                served::log_lane_lost(key, &why);
                self.remove_lane(key, true, now);
            }
            LaneEvent::Released => {
                served::log_lane_released(key);
                self.remove_lane(key, false, now);
            }
        }
    }

    /// Routes one reply event of a lane request.
    fn on_item(
        &mut self,
        key: &LaneKey,
        event: StreamEvent,
        payload: Option<Vec<u8>>,
        now: Instant,
    ) {
        match event {
            StreamEvent::BatchItemProgress(progress) => self.on_item_progress(key, progress),
            StreamEvent::BatchItemDone(header) => self.on_item_done(key, header, payload, now),
            StreamEvent::BatchItemFailed(failed) => self.on_item_failed(key, failed, now),
            StreamEvent::BatchDone(done) => self.on_request_done(key, done.request_id, now),
            StreamEvent::Progress(progress) => {
                if let Some(lane) = self.lanes.get_mut(key) {
                    let base = *lane.heartbeat_base.get_or_insert(progress.samples_done);
                    let grown = progress.samples_done.saturating_sub(base);
                    lane.traced_total = lane.traced_total.max(grown);
                    let rows_base = *lane.rows_base.get_or_insert(progress.rows_done);
                    let rows = progress.rows_done.saturating_sub(rows_base);
                    lane.traced_rows = lane.traced_rows.max(rows);
                }
            }
            other => {
                tracing::debug!(lane = %key, ?other, "coordinator: a batch lane event was ignored");
            }
        }
    }

    /// Forwards an item's progress with the viewer's request id.
    fn on_item_progress(&self, key: &LaneKey, progress: BatchItemProgress) {
        let Some(request) = self.in_flight.get(&(key.clone(), progress.request_id)) else {
            return;
        };
        let (conn, request_id) = (request.conn, request.viewer_request_id);
        let unanswered = !request.answered.contains(&progress.item_id);
        if unanswered && self.batch_live(conn, request_id) {
            let event = BatchItemProgress {
                request_id,
                ..progress
            };
            self.send_event(conn, StreamEvent::BatchItemProgress(event), None);
        }
    }

    /// Takes item `item_id` out of lane request `lane_request`: marks it answered, drops its
    /// ticket and gives its credit back. `None` for a duplicate or an unknown item.
    fn take_lane_item(
        &mut self,
        key: &LaneKey,
        lane_request: u32,
        item_id: u32,
        now: Instant,
    ) -> Option<Taken> {
        let request = self.in_flight.get_mut(&(key.clone(), lane_request))?;
        let work = request
            .items
            .iter()
            .find(|queued| queued.item.item_id == item_id)?
            .work;
        if !request.answered.insert(item_id) {
            return None;
        }
        drop(request.tickets.remove(&item_id));
        let (conn, request_id) = (request.conn, request.viewer_request_id);
        let lane = self.lanes.get_mut(key)?;
        let busy_secs = lane.busy_span(now);
        lane.release_credit(work, now);
        lane.last_answer = Some(now);
        Some(Taken {
            conn,
            request_id,
            work,
            busy_secs,
        })
    }

    /// A finished picture: forward it unchanged under the viewer's ids.
    fn on_item_done(
        &mut self,
        key: &LaneKey,
        header: BatchItemDoneHeader,
        payload: Option<Vec<u8>>,
        now: Instant,
    ) {
        let Some(taken) = self.take_lane_item(key, header.request_id, header.item_id, now) else {
            tracing::debug!(lane = %key, item = header.item_id, "coordinator: duplicate answer");
            return;
        };
        self.load.note_stream_rate(key, taken.work, taken.busy_secs);
        let (conn, request_id) = (taken.conn, taken.request_id);
        let Some(png) = payload else {
            let reason = "the render computer sent no picture".to_owned();
            self.fail_item(conn, request_id, header.item_id, reason);
            self.finish_if_done(conn, request_id);
            return;
        };
        let Some(session) = self.sessions.get_mut(&conn) else {
            return;
        };
        let Some(batch) = session.batches.get_mut(&request_id) else {
            return;
        };
        if batch.cancelled || !batch.answered.insert(header.item_id) {
            tracing::debug!(lane = %key, item = header.item_id, "coordinator: answer dropped");
            return;
        }
        *batch.on.entry(key.clone()).or_default() += 1;
        session.samples += u64::from(header.samples_done);
        let header = BatchItemDoneHeader {
            request_id,
            ..header
        };
        let _ = session
            .tx
            .send((StreamEvent::BatchItemDone(header), Some(png)));
        self.finish_if_done(conn, request_id);
    }

    /// A failed item: forward the reason.
    fn on_item_failed(&mut self, key: &LaneKey, failed: BatchItemFailed, now: Instant) {
        let Some(taken) = self.take_lane_item(key, failed.request_id, failed.item_id, now) else {
            tracing::debug!(lane = %key, item = failed.item_id, "coordinator: duplicate answer");
            return;
        };
        let (conn, request_id) = (taken.conn, taken.request_id);
        self.fail_item(conn, request_id, failed.item_id, failed.reason);
        self.finish_if_done(conn, request_id);
    }

    /// Closes lane request `id`: gives the credits of its unanswered items back and returns
    /// them with the viewer connection and batch they belong to.
    fn close_request(
        &mut self,
        key: &LaneKey,
        id: u32,
        now: Instant,
    ) -> Option<(u64, u32, Vec<QueuedItem>)> {
        let request = self.in_flight.remove(&(key.clone(), id))?;
        let unanswered: Vec<QueuedItem> = request
            .items
            .into_iter()
            .filter(|queued| !request.answered.contains(&queued.item.item_id))
            .collect();
        if let Some(lane) = self.lanes.get_mut(key) {
            for queued in &unanswered {
                lane.release_credit(queued.work, now);
            }
        }
        Some((request.conn, request.viewer_request_id, unanswered))
    }

    /// The lane ended a request: its unanswered items are dropped when the viewer batch is
    /// cancelled. Else they count as refused (a worker ended the request early): each goes back
    /// to the front once, and an item that reaches `MAX_REFUSED` fails.
    fn on_request_done(&mut self, key: &LaneKey, lane_request: u32, now: Instant) {
        let Some((conn, request_id, items)) = self.close_request(key, lane_request, now) else {
            return;
        };
        if self.batch_live(conn, request_id) {
            let reason = "its render computer ended the request without answering it";
            self.requeue_refused(conn, request_id, items, reason);
        }
        self.finish_if_done(conn, request_id);
    }

    /// Counts a refusal on each of `items`: one at `MAX_REFUSED` fails with `reason`, the
    /// others go back to the front of their queue in order.
    fn requeue_refused(
        &mut self,
        conn: u64,
        request_id: u32,
        items: Vec<QueuedItem>,
        reason: &str,
    ) {
        let mut keep = Vec::new();
        for mut queued in items {
            queued.refused += 1;
            if queued.refused >= MAX_REFUSED {
                let id = queued.item.item_id;
                self.fail_item(conn, request_id, id, reason.to_owned());
            } else {
                keep.push(queued);
            }
        }
        self.requeue(conn, keep);
    }

    /// A lane refused a request: its items go back once; an item refused twice fails.
    fn on_request_error(
        &mut self,
        key: &LaneKey,
        lane_request: u32,
        error: &ErrorMsg,
        now: Instant,
    ) {
        let Some((conn, request_id, items)) = self.close_request(key, lane_request, now) else {
            tracing::debug!(lane = %key, "coordinator: an error of an unknown lane request");
            return;
        };
        tracing::debug!(
            lane = %key,
            code = error.code,
            message = %error.message,
            "coordinator: a lane refused a request"
        );
        if self.batch_live(conn, request_id) {
            self.requeue_refused(conn, request_id, items, &error.message);
        }
        self.finish_if_done(conn, request_id);
    }

    /// Takes lane `key` out of the books. Its unanswered items of live batches go back to the
    /// front of their queues in their original order (`lost`: counting a loss; an item lost
    /// three times fails); those of cancelled batches are dropped.
    pub(super) fn remove_lane(&mut self, key: &LaneKey, lost: bool, now: Instant) {
        let ids: Vec<u32> = self
            .in_flight
            .range((key.clone(), 0)..=(key.clone(), u32::MAX))
            .map(|((_, id), _)| *id)
            .collect();
        let mut touched = Vec::new();
        for id in ids.into_iter().rev() {
            let Some((conn, request_id, items)) = self.close_request(key, id, now) else {
                continue;
            };
            touched.push((conn, request_id));
            if !self.batch_live(conn, request_id) {
                continue;
            }
            let mut keep = Vec::new();
            for mut queued in items {
                queued.lost += u8::from(lost);
                if queued.lost >= MAX_LOST {
                    let reason = "its render computer was lost three times".to_owned();
                    self.fail_item(conn, request_id, queued.item.item_id, reason);
                } else {
                    keep.push(queued);
                }
            }
            self.requeue(conn, keep);
        }
        self.pass_wanted = true;
        if let Some(lane) = self.lanes.remove(key) {
            self.traced_retired = self
                .traced_retired
                .saturating_add(u64::from(lane.traced_total));
            self.rows_retired = self.rows_retired.saturating_add(lane.traced_rows);
        }
        for (conn, request_id) in touched {
            self.finish_if_done(conn, request_id);
        }
    }
}
