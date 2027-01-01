//! Placement: the queued pictures go to lanes as lane requests.

use super::{
    super::{
        lane::{LaneCommand, LaneKind, LaneRequest},
        place::{Choice, LaneView, choose, estimates},
        queue::{QueuedItem, pixels},
        served,
    },
    LaneRequestBook, RouterState,
};
use crate::coordinator::{LaneKey, job::LoadBook, lanes::next_worker_request_id};
use pleochroma_net::messages::MAX_BATCH_ITEMS;
use std::{collections::HashSet, time::Instant};

impl RouterState {
    /// Places or refuses queued pictures until the head must wait or the queue is empty.
    pub(super) fn dispatch(&mut self, now: Instant, capacity: Option<(u64, u32)>) {
        while let Some(head) = self.queue.head() {
            let (conn, request_id) = (head.conn, head.viewer_request_id);
            let (work, size) = (head.work, pixels(head));
            let views = self.views();
            match choose(&views, work, size) {
                Choice::Lane(i) => {
                    let key = views[i].key.clone();
                    let estimates = estimates(&views, work, size, i);
                    self.place_run(&key, (conn, request_id), estimates, now);
                    self.queue.advance(conn);
                }
                Choice::TooLarge | Choice::NoLane => {
                    // Only a manager pass has checked unopened machines. Check the generation
                    // for each head because a failed send can requeue work during dispatch.
                    let Some((generation, max_pixels)) = capacity else {
                        break;
                    };
                    // With no eligible machine, the no-machine grace still applies.
                    if generation != self.queue_generation
                        || max_pixels == 0
                        || max_pixels >= size
                        || !self.fail_head(conn, request_id, size)
                    {
                        break;
                    }
                    self.queue.advance(conn);
                }
                Choice::Wait => break,
            }
        }
    }

    /// One view per lane that is not leaving or retiring, for [`choose`].
    fn views(&self) -> Vec<LaneView> {
        self.lanes
            .iter()
            .filter(|(_, lane)| !lane.leaving && !lane.retiring)
            .map(|(key, lane)| LaneView {
                key: key.clone(),
                free: lane.window.saturating_sub(lane.outstanding),
                outstanding: lane.outstanding,
                outstanding_work: lane.outstanding_work,
                rate: self.load.rate(key),
                own: lane.kind == LaneKind::Own,
                max_pixels: lane.max_pixels,
            })
            .collect()
    }

    /// Whether the next item of `(conn, request_id)` goes to lane `key` as well.
    fn next_goes_to(&self, key: &LaneKey, conn: u64, request_id: u32) -> bool {
        let Some(head) = self.queue.head() else {
            return false;
        };
        if head.conn != conn || head.viewer_request_id != request_id {
            return false;
        }
        let views = self.views();
        matches!(
            choose(&views, head.work, pixels(head)),
            Choice::Lane(i) if views[i].key == *key
        )
    }

    /// Takes a run of consecutive items of one viewer batch for lane `key` while it keeps
    /// winning and has credits, and sends it as one lane request.
    fn place_run(
        &mut self,
        key: &LaneKey,
        from: (u64, u32),
        estimates: (Option<f64>, Option<f64>),
        now: Instant,
    ) {
        let (conn, request_id) = from;
        let mut run: Vec<QueuedItem> = Vec::new();
        while let Some(item) = self.queue.take_run(conn, request_id, 1).pop() {
            self.book_on_lane(key, item.work, now);
            run.push(item);
            if run.len() >= MAX_BATCH_ITEMS || !self.next_goes_to(key, conn, request_id) {
                break;
            }
        }
        let Some(first) = run.first() else {
            return;
        };
        let waited = now.saturating_duration_since(first.enqueued);
        served::log_placement(key, run.len(), estimates.0, estimates.1, waited);
        self.send_run(key, from, run, now);
    }

    /// Counts one more outstanding item of `work` pixel-samples on lane `key`.
    fn book_on_lane(&mut self, key: &LaneKey, work: f64, now: Instant) {
        let Some(lane) = self.lanes.get_mut(key) else {
            return;
        };
        if lane.outstanding == 0 {
            lane.busy_since = Some(now);
        }
        lane.idle_since = None;
        lane.outstanding += 1;
        lane.outstanding_work += work;
    }

    /// Books the run in the load book and the in-flight map and sends it to the lane. A lane
    /// whose thread is gone is lost at once, its run requeued.
    fn send_run(&mut self, key: &LaneKey, from: (u64, u32), run: Vec<QueuedItem>, now: Instant) {
        let lane_request_id = next_worker_request_id();
        let items = run.iter().map(|queued| queued.item.clone()).collect();
        let tickets = run
            .iter()
            .map(|queued| {
                let ticket = LoadBook::book_stream_item(&self.load, key.clone(), queued.work);
                (queued.item.item_id, ticket)
            })
            .collect();
        self.in_flight.insert(
            (key.clone(), lane_request_id),
            LaneRequestBook {
                conn: from.0,
                viewer_request_id: from.1,
                items: run,
                answered: HashSet::new(),
                tickets,
                cancel_sent: false,
            },
        );
        let request = LaneRequest {
            lane_request_id,
            items,
        };
        let sent = self
            .lanes
            .get(key)
            .is_some_and(|lane| lane.cmd.send(LaneCommand::Send(request)).is_ok());
        if !sent {
            served::log_lane_lost(key, "its thread ended");
            self.remove_lane(key, true, now);
        }
    }

    /// Fails the head item of `(conn, request_id)`: no lane takes a picture this large.
    fn fail_head(&mut self, conn: u64, request_id: u32, size: u32) -> bool {
        let Some(queued) = self.queue.take_run(conn, request_id, 1).pop() else {
            return false;
        };
        let reason = format!(
            "a {}x{} picture ({size} pixels) is larger than any render computer of this \
             coordinator takes",
            queued.item.width, queued.item.height
        );
        self.fail_item(conn, request_id, queued.item.item_id, reason);
        self.finish_if_done(conn, request_id);
        true
    }
}
