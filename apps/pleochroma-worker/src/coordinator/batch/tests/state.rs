//! Tests of the router state: lane requests, answers, cancel, lost lanes and the clock.
//!
//! Pure: fake channels, one thread, time passed by hand.

use super::{
    super::{
        lane::{LaneCommand, LaneEvent, LaneKind, LaneRequest, LaneSpec},
        state::RouterState,
    },
    item, items,
};
use crate::{
    coordinator::{
        LaneKey,
        job::{LoadBook, WorkerIdentity},
    },
    serve::{Outgoing, QueuedBatch},
    test_support::{hdr_scene, unique_hdr},
};
use pleochroma_net::messages::{
    BatchDone, BatchItem, BatchItemDoneHeader, BatchItemFailed, BatchItemProgress,
    BatchRenderRequest, BatchReply, ErrorMsg, Progress, StreamEvent, error_codes,
};
use std::{
    collections::VecDeque,
    sync::{Arc, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};

/// The picture bytes every test lane answers with.
const PNG: [u8; 3] = [0x89, 0x50, 0x4e];

fn worker(label: &str) -> LaneKey {
    LaneKey::Worker(WorkerIdentity::Fingerprint(
        crate::coordinator::test_fingerprint(label),
    ))
}

/// A viewer connection of the rig.
struct Viewer {
    conn: u64,
    rx: mpsc::Receiver<Outgoing>,
}

impl Viewer {
    /// Everything sent to the viewer since the last call.
    fn outgoing(&self) -> Vec<Outgoing> {
        self.rx.try_iter().collect()
    }

    /// The same without payloads.
    fn events(&self) -> Vec<StreamEvent> {
        self.rx.try_iter().map(|(event, _)| event).collect()
    }
}

/// What the router sent to a lane thread.
#[derive(Default)]
struct Sent {
    requests: Vec<LaneRequest>,
    cancels: Vec<u32>,
    released: bool,
    stopped: bool,
}

/// The command channel of a test lane.
struct LaneRx(mpsc::Receiver<LaneCommand>);

impl LaneRx {
    fn drain(&self) -> Sent {
        let mut sent = Sent::default();
        for command in self.0.try_iter() {
            match command {
                LaneCommand::Send(request) => sent.requests.push(request),
                LaneCommand::Cancel(id) => sent.cancels.push(id),
                LaneCommand::Release => sent.released = true,
                LaneCommand::Stop => sent.stopped = true,
            }
        }
        sent
    }
}

/// The state under test, with a clock the test moves by hand.
struct Rig {
    state: RouterState,
    start: Instant,
}

impl Rig {
    fn new() -> Self {
        Self {
            state: RouterState::new(Arc::new(LoadBook::default())),
            start: Instant::now(),
        }
    }

    fn open(&mut self) -> Viewer {
        let (tx, rx) = mpsc::channel();
        Viewer {
            conn: self.state.open_session(tx),
            rx,
        }
    }

    fn submit_items(&mut self, viewer: &Viewer, request_id: u32, items: Vec<BatchItem>) {
        self.submit_items_at(viewer, request_id, items, 0);
    }

    fn submit_items_at(
        &mut self,
        viewer: &Viewer,
        request_id: u32,
        items: Vec<BatchItem>,
        secs: u64,
    ) {
        let batch = QueuedBatch {
            request: BatchRenderRequest {
                request_id,
                reply: BatchReply::FinalPng,
                items,
            },
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let at = self.start + Duration::from_secs(secs);
        self.state.submit(viewer.conn, batch, at);
    }

    fn submit(&mut self, viewer: &Viewer, request_id: u32, ids: &[u32]) {
        self.submit_items(viewer, request_id, items(ids));
    }

    fn submit_at(&mut self, viewer: &Viewer, request_id: u32, ids: &[u32], secs: u64) {
        self.submit_items_at(viewer, request_id, items(ids), secs);
    }

    fn lane(&mut self, key: &LaneKey, kind: LaneKind, window: u16) -> LaneRx {
        self.lane_generation(key, kind, window).0
    }

    /// [`Self::lane`], also returning the generation the state gave the lane.
    fn lane_generation(&mut self, key: &LaneKey, kind: LaneKind, window: u16) -> (LaneRx, u64) {
        self.lane_sized(key, kind, window, 1_000_000)
    }

    /// A lane that accepts pictures up to `max_pixels`.
    fn lane_sized(
        &mut self,
        key: &LaneKey,
        kind: LaneKind,
        window: u16,
        max_pixels: u32,
    ) -> (LaneRx, u64) {
        let (cmd, rx) = mpsc::channel();
        let spec = LaneSpec {
            kind,
            window,
            max_pixels,
            cmd: cmd.into(),
        };
        let generation = self.state.add_lane(key.clone(), spec, self.start);
        (LaneRx(rx), generation)
    }

    fn event(&mut self, key: &LaneKey, event: LaneEvent) {
        self.event_at(key, event, 0);
    }

    /// An event of lane `key` `secs` seconds after the start.
    fn event_at(&mut self, key: &LaneKey, event: LaneEvent, secs: u64) {
        let at = self.start + Duration::from_secs(secs);
        self.state.on_event(key, event, at);
    }

    fn tick(&mut self, secs: u64, can_batch: bool) {
        self.state
            .tick(self.start + Duration::from_secs(secs), can_batch, None);
    }
}

fn done_event(lane_request: u32, item_id: u32) -> LaneEvent {
    let header = BatchItemDoneHeader {
        request_id: lane_request,
        item_id,
        samples_done: 8,
        payload_len: 3,
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    LaneEvent::Item(StreamEvent::BatchItemDone(header), Some(PNG.to_vec()))
}

fn failed_event(lane_request: u32, item_id: u32, reason: &str) -> LaneEvent {
    let failed = BatchItemFailed {
        request_id: lane_request,
        item_id,
        reason: reason.to_owned(),
    };
    LaneEvent::Item(StreamEvent::BatchItemFailed(failed), None)
}

const fn request_done(lane_request: u32) -> LaneEvent {
    let done = BatchDone {
        request_id: lane_request,
        cancelled: false,
    };
    LaneEvent::Item(StreamEvent::BatchDone(done), None)
}

const fn heartbeat(samples_done: u32, rows_done: u64) -> LaneEvent {
    let progress = Progress {
        request_id: 0,
        samples_done,
        rows_done,
    };
    LaneEvent::Item(StreamEvent::Progress(progress), None)
}

fn item_ids(request: &LaneRequest) -> Vec<u32> {
    request.items.iter().map(|i| i.item_id).collect()
}

fn count_batch_done(events: &[StreamEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, StreamEvent::BatchDone(_)))
        .count()
}

#[test]
fn a_batch_is_split_into_lane_requests_of_one_viewer_batch() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 64);
    let first: Vec<u32> = (0..40).collect();
    rig.submit(&viewer, 1, &first);
    rig.submit(&viewer, 2, &[100, 101]);
    let sent = lane.drain();
    let shapes: Vec<Vec<u32>> = sent.requests.iter().map(item_ids).collect();
    assert_eq!(shapes[0], (0..32).collect::<Vec<u32>>());
    assert_eq!(shapes[1], (32..40).collect::<Vec<u32>>());
    assert_eq!(shapes[2], [100, 101]);
    assert_eq!(shapes.len(), 3);
    let mut ids: Vec<u32> = sent.requests.iter().map(|r| r.lane_request_id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 3, "every lane request has its own id");
}

#[test]
fn a_lane_never_gets_more_than_its_window() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 3);
    rig.submit(&viewer, 1, &(0..8).collect::<Vec<u32>>());
    let mut open: VecDeque<(u32, u32)> = VecDeque::new();
    for request in lane.drain().requests {
        open.extend(
            request
                .items
                .iter()
                .map(|i| (request.lane_request_id, i.item_id)),
        );
    }
    assert_eq!(open.len(), 3);
    assert_eq!(rig.state.queued(), 5);
    let mut answered = 0;
    while let Some((request, item_id)) = open.pop_front() {
        rig.event(&key, done_event(request, item_id));
        answered += 1;
        for next in lane.drain().requests {
            assert!(open.len() + next.items.len() <= 3, "the window is 3");
            open.extend(next.items.iter().map(|i| (next.lane_request_id, i.item_id)));
        }
    }
    assert_eq!(answered, 8);
    let events = viewer.events();
    assert_eq!(events.len(), 9, "eight pictures and the batch end");
    assert!(matches!(events.last(), Some(StreamEvent::BatchDone(_))));
}

#[test]
fn answers_reach_the_right_viewer_with_its_ids_and_the_png_bytes_unchanged() {
    let mut rig = Rig::new();
    let first = rig.open();
    let second = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 8);
    rig.submit(&first, 7, &[1]);
    rig.submit(&second, 9, &[1, 2]);
    let sent = lane.drain();
    assert_eq!(sent.requests.len(), 2);
    let for_first = sent.requests[0].lane_request_id;
    let for_second = sent.requests[1].lane_request_id;
    let progress = BatchItemProgress {
        request_id: for_second,
        item_id: 2,
        samples_done: 8,
    };
    rig.event(
        &key,
        LaneEvent::Item(StreamEvent::BatchItemProgress(progress), None),
    );
    rig.event(&key, done_event(for_second, 2));
    rig.event(&key, done_event(for_first, 1));
    let header = |request_id, item_id| {
        StreamEvent::BatchItemDone(BatchItemDoneHeader {
            request_id,
            item_id,
            samples_done: 8,
            payload_len: 3,
            lost: pleochroma_net::messages::LostLight::NONE,
        })
    };
    assert_eq!(
        first.outgoing(),
        [
            (header(7, 1), Some(PNG.to_vec())),
            (
                StreamEvent::BatchDone(BatchDone {
                    request_id: 7,
                    cancelled: false
                }),
                None
            ),
        ]
    );
    let progress = BatchItemProgress {
        request_id: 9,
        item_id: 2,
        samples_done: 8,
    };
    assert_eq!(
        second.outgoing(),
        [
            (StreamEvent::BatchItemProgress(progress), None),
            (header(9, 2), Some(PNG.to_vec())),
        ]
    );
}

#[test]
fn a_duplicate_answer_is_dropped() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1, 2, 3]);
    let first = lane.drain().requests;
    let request = first[0].lane_request_id;
    rig.event(&key, done_event(request, 0));
    let next = lane.drain().requests;
    assert_eq!(next.len(), 1, "one credit came back");
    rig.event(&key, done_event(request, 0));
    assert_eq!(
        lane.drain().requests.len(),
        0,
        "a duplicate frees no credit"
    );
    let events = viewer.events();
    let dones = events
        .iter()
        .filter(|e| matches!(e, StreamEvent::BatchItemDone(_)))
        .count();
    assert_eq!(dones, 1);
}

#[test]
fn the_viewer_batch_done_comes_last_and_once() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 8);
    rig.submit(&viewer, 1, &[0, 1]);
    let request = lane.drain().requests[0].lane_request_id;
    rig.event(&key, failed_event(request, 1, "no good"));
    rig.event(&key, done_event(request, 0));
    rig.event(&key, request_done(request));
    rig.event(&key, request_done(request));
    rig.event(&key, done_event(request, 0));
    let events = viewer.events();
    assert_eq!(events.len(), 3);
    assert_eq!(count_batch_done(&events), 1);
    assert_eq!(
        events.last(),
        Some(&StreamEvent::BatchDone(BatchDone {
            request_id: 1,
            cancelled: false
        }))
    );
}

#[test]
fn a_cancel_removes_queued_items_and_cancels_lane_requests() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1, 2, 3, 4]);
    let request = lane.drain().requests[0].lane_request_id;
    assert_eq!(rig.state.queued(), 3);
    rig.state.cancel(viewer.conn, 1, rig.start);
    rig.state.cancel(viewer.conn, 1, rig.start);
    let sent = lane.drain();
    assert_eq!(sent.cancels, [request], "once per lane request");
    assert_eq!(sent.requests.len(), 0);
    assert_eq!(rig.state.queued(), 0);
    assert_eq!(
        viewer.events(),
        [] as [StreamEvent; 0],
        "the lane still ends"
    );
}

#[test]
fn a_cancelled_batch_ends_cancelled_after_its_lane_requests_end() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1, 2, 3]);
    let request = lane.drain().requests[0].lane_request_id;
    rig.state.cancel(viewer.conn, 1, rig.start);
    rig.event(&key, done_event(request, 0));
    assert_eq!(
        viewer.events(),
        [] as [StreamEvent; 0],
        "late pictures are dropped"
    );
    assert_eq!(
        lane.drain().requests.len(),
        0,
        "a cancelled batch places nothing"
    );
    rig.event(&key, request_done(request));
    assert_eq!(
        viewer.events(),
        [StreamEvent::BatchDone(BatchDone {
            request_id: 1,
            cancelled: true
        })]
    );
    // With no lane request in flight the batch ends at once.
    let mut other = Rig::new();
    let waiting = other.open();
    other.submit(&waiting, 2, &[5]);
    other.state.cancel(waiting.conn, 2, other.start);
    assert_eq!(
        waiting.events(),
        [StreamEvent::BatchDone(BatchDone {
            request_id: 2,
            cancelled: true
        })]
    );
    assert_eq!(other.state.queued(), 0);
}

#[test]
fn a_lost_lane_requeues_its_items_at_the_front_in_order() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let first = worker("a");
    let lane = rig.lane(&first, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[0, 1, 2, 3, 4, 5]);
    assert_eq!(item_ids(&lane.drain().requests[0]), [0, 1, 2, 3]);
    rig.event(&first, LaneEvent::Lost("the connection broke".to_owned()));
    assert!(!rig.state.has_lane(&first));
    assert_eq!(rig.state.queued(), 6);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    let second = worker("b");
    let replacement = rig.lane(&second, LaneKind::Remote, 8);
    let sent = replacement.drain();
    assert_eq!(sent.requests.len(), 1);
    assert_eq!(item_ids(&sent.requests[0]), [0, 1, 2, 3, 4, 5]);
}

#[test]
fn an_item_lost_three_times_fails() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let mut lane = rig.lane(&key, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[0]);
    for round in 1..=3 {
        assert_eq!(lane.drain().requests.len(), 1, "round {round}");
        rig.event(&key, LaneEvent::Lost("gone".to_owned()));
        if round < 3 {
            assert_eq!(viewer.events(), [] as [StreamEvent; 0], "round {round}");
            lane = rig.lane(&key, LaneKind::Remote, 4);
        }
    }
    let events = viewer.events();
    assert_eq!(events.len(), 2);
    let StreamEvent::BatchItemFailed(failed) = &events[0] else {
        panic!("expected a failure, got {:?}", events[0]);
    };
    assert_eq!(failed.item_id, 0);
    assert!(
        failed.reason.contains("lost three times"),
        "{}",
        failed.reason
    );
    assert!(matches!(events[1], StreamEvent::BatchDone(_)));
    assert_eq!(rig.state.queued(), 0);
}

#[test]
fn a_lane_error_requeues_once_then_fails() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[5]);
    let first = lane.drain().requests[0].lane_request_id;
    let refusal = |id| {
        LaneEvent::Error(
            id,
            ErrorMsg {
                code: error_codes::VALIDATION_FAILED,
                message: "bad scene".to_owned(),
                request_id: Some(id),
            },
        )
    };
    rig.event(&key, refusal(first));
    let again = lane.drain().requests;
    assert_eq!(again.len(), 1, "requeued once and placed again");
    assert_eq!(item_ids(&again[0]), [5]);
    assert_ne!(again[0].lane_request_id, first);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    assert!(rig.state.has_lane(&key), "the lane stays");
    rig.event(&key, refusal(again[0].lane_request_id));
    let events = viewer.events();
    assert_eq!(events.len(), 2);
    let StreamEvent::BatchItemFailed(failed) = &events[0] else {
        panic!("expected a failure, got {:?}", events[0]);
    };
    assert_eq!(failed.reason, "bad scene");
    assert!(matches!(events[1], StreamEvent::BatchDone(_)));
    assert_eq!(lane.drain().requests.len(), 0);
    assert!(rig.state.has_lane(&key));
}

#[test]
fn items_wait_while_a_busy_machine_exists_and_fail_after_the_grace_without_any() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    // The grace counts from the start of the outage, so a batch older than 30 s still gets it all.
    rig.submit(&viewer, 1, &[0]);
    rig.tick(10, false);
    rig.tick(31, true);
    assert_eq!(
        rig.state.queued(),
        1,
        "a machine that can batch is worth the wait"
    );
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    rig.tick(35, false);
    rig.tick(64, false);
    assert_eq!(rig.state.queued(), 1, "29 s without a machine: not yet");
    rig.tick(65, false);
    assert_eq!(rig.state.queued(), 0);
    let events = viewer.events();
    assert_eq!(events.len(), 2);
    let StreamEvent::BatchItemFailed(failed) = &events[0] else {
        panic!("expected a failure, got {:?}", events[0]);
    };
    assert!(
        failed.reason.contains("no render computer"),
        "{}",
        failed.reason
    );
    assert!(matches!(events[1], StreamEvent::BatchDone(_)));
}

#[test]
fn a_batch_that_arrives_during_an_outage_gets_the_whole_grace() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    rig.tick(0, false);
    rig.tick(100, false);
    rig.submit_at(&viewer, 1, &[0], 100);
    rig.tick(129, false);
    assert_eq!(rig.state.queued(), 1, "the batch waited only 29 s");
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    rig.tick(130, false);
    assert_eq!(rig.state.queued(), 0);
    let events = viewer.events();
    assert_eq!(events.len(), 2);
    assert!(matches!(events[0], StreamEvent::BatchItemFailed(_)));
    assert!(matches!(events[1], StreamEvent::BatchDone(_)));
}

/// An HDR-lit item, a mismatched one and one without samples fail at once and never
/// reach a lane (the name once claimed the HDR case without having it).
#[test]
fn an_hdr_or_mismatched_item_fails_without_using_a_lane() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 8);
    let wrong_size = BatchItem {
        width: 5,
        ..item(1)
    };
    let no_samples = BatchItem {
        samples: 0,
        ..item(2)
    };
    let hdr = BatchItem {
        scene: hdr_scene(&unique_hdr(8, 4), (8, 4), (4, 4)),
        ..item(4)
    };
    rig.submit_items(
        &viewer,
        1,
        vec![wrong_size.clone(), item(3), no_samples, hdr],
    );
    let sent = lane.drain();
    assert_eq!(sent.requests.len(), 1);
    assert_eq!(item_ids(&sent.requests[0]), [3]);
    let events = viewer.events();
    let failed: Vec<(u32, String)> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::BatchItemFailed(f) => Some((f.item_id, f.reason.clone())),
            _ => None,
        })
        .collect();
    let failed_ids: Vec<u32> = failed.iter().map(|(id, _)| *id).collect();
    assert_eq!(failed_ids, [1, 2, 4]);
    assert!(failed[2].1.contains("HDR"), "{}", failed[2].1);
    assert_eq!(count_batch_done(&events), 0, "item 3 is still out");
    rig.submit_items(&viewer, 2, vec![wrong_size]);
    assert_eq!(lane.drain().requests.len(), 0);
    let events = viewer.events();
    assert_eq!(events.len(), 2);
    assert!(matches!(events[1], StreamEvent::BatchDone(_)));
}

#[test]
fn the_heartbeat_total_grows_with_any_lane_and_never_falls() {
    let mut rig = Rig::new();
    let (a, b) = (worker("a"), worker("b"));
    let _lane_a = rig.lane(&a, LaneKind::Remote, 2);
    let _lane_b = rig.lane(&b, LaneKind::Remote, 2);
    let mut totals = vec![rig.state.traced_total()];
    rig.event(&a, heartbeat(100, 0));
    totals.push(rig.state.traced_total());
    rig.event(&a, heartbeat(130, 0));
    totals.push(rig.state.traced_total());
    rig.event(&b, heartbeat(50, 0));
    totals.push(rig.state.traced_total());
    rig.event(&b, heartbeat(80, 0));
    totals.push(rig.state.traced_total());
    rig.event(&a, LaneEvent::Lost("gone".to_owned()));
    totals.push(rig.state.traced_total());
    rig.event(&b, heartbeat(100, 0));
    totals.push(rig.state.traced_total());
    rig.event(&b, LaneEvent::Released);
    totals.push(rig.state.traced_total());
    let _again = rig.lane(&a, LaneKind::Remote, 2);
    rig.event(&a, heartbeat(20, 0));
    totals.push(rig.state.traced_total());
    rig.event(&a, heartbeat(45, 0));
    totals.push(rig.state.traced_total());
    assert_eq!(totals, [0, 0, 30, 30, 60, 60, 80, 80, 80, 105]);
}

#[test]
fn the_router_adds_up_the_rows_of_its_lanes_and_never_falls() {
    let mut rig = Rig::new();
    let (a, b) = (worker("a"), worker("b"));
    let _lane_a = rig.lane(&a, LaneKind::Remote, 2);
    let _lane_b = rig.lane(&b, LaneKind::Remote, 2);
    let mut totals = vec![rig.state.traced_rows()];
    rig.event(&a, heartbeat(1, 1000));
    totals.push(rig.state.traced_rows());
    rig.event(&a, heartbeat(1, 1300));
    totals.push(rig.state.traced_rows());
    rig.event(&b, heartbeat(1, 500));
    totals.push(rig.state.traced_rows());
    rig.event(&b, heartbeat(1, 800));
    totals.push(rig.state.traced_rows());
    rig.event(&a, LaneEvent::Lost("gone".to_owned()));
    totals.push(rig.state.traced_rows());
    rig.event(&b, heartbeat(1, 1000));
    totals.push(rig.state.traced_rows());
    rig.event(&b, LaneEvent::Released);
    totals.push(rig.state.traced_rows());
    let _again = rig.lane(&a, LaneKind::Remote, 2);
    rig.event(&a, heartbeat(1, 200));
    totals.push(rig.state.traced_rows());
    rig.event(&a, heartbeat(1, 450));
    totals.push(rig.state.traced_rows());
    assert_eq!(totals, [0, 0, 300, 300, 600, 600, 800, 800, 800, 1050]);
    assert_eq!(rig.state.traced_total(), 0, "the samples never grew");
}

#[test]
fn credits_split_between_connections_with_a_floor_of_four() {
    let mut rig = Rig::new();
    assert_eq!(
        rig.state.credits_for_new_connection(0),
        10,
        "the floor of W is 10"
    );
    rig.state.add_grant();
    assert_eq!(rig.state.credits_for_new_connection(0), 5);
    rig.state.add_grant();
    assert_eq!(
        rig.state.credits_for_new_connection(0),
        4,
        "never under four"
    );
    let key = worker("a");
    let _lane = rig.lane(&key, LaneKind::Remote, 32);
    assert_eq!(rig.state.credits_for_new_connection(0), 10);
    assert_eq!(rig.state.credits_for_new_connection(40), 24);
    rig.state.add_grant();
    assert_eq!(rig.state.credits_for_new_connection(8), 10);
}

#[test]
fn an_idle_lane_is_released_after_the_linger_and_the_own_lane_stopped_much_later() {
    let mut rig = Rig::new();
    let (remote, own) = (worker("a"), LaneKey::Own);
    let remote_rx = rig.lane(&remote, LaneKind::Remote, 4);
    let own_rx = rig.lane(&own, LaneKind::Own, 4);
    rig.tick(1, true);
    assert!(!remote_rx.drain().released);
    rig.tick(2, true);
    assert!(remote_rx.drain().released);
    rig.tick(3, true);
    assert!(!remote_rx.drain().released, "released once");
    assert!(!own_rx.drain().stopped);
    rig.tick(60, true);
    assert!(own_rx.drain().stopped);
}

/// The own lane switched while batches run. The lane that is retired finishes what it
/// holds (nothing is cancelled), gets no new item, and is stopped once it is idle; the items
/// that wait are for the lane the next setting opens.
#[test]
fn a_retired_own_lane_finishes_what_it_holds_takes_nothing_new_and_is_then_stopped() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let own = LaneKey::Own;
    let lane = rig.lane(&own, LaneKind::Own, 2);
    rig.submit(&viewer, 1, &[0, 1, 2, 3]);
    let mut held: VecDeque<(u32, u32)> = VecDeque::new();
    for request in lane.drain().requests {
        held.extend(
            request
                .items
                .iter()
                .map(|i| (request.lane_request_id, i.item_id)),
        );
    }
    assert_eq!(held.len(), 2, "the window is 2");

    rig.state.retire_lane(&own);
    rig.tick(1, true);
    let sent = lane.drain();
    assert!(!sent.stopped && !sent.released, "it still holds two items");
    assert!(sent.cancels.is_empty(), "nothing it holds is cancelled");

    let (request, item_id) = held.pop_front().expect("a held item");
    rig.event(&own, done_event(request, item_id));
    assert!(
        lane.drain().requests.is_empty(),
        "the credit that came back is not used: the lane is retiring"
    );
    rig.tick(2, true);
    assert!(!lane.drain().stopped, "one item is still outstanding");

    let (request, item_id) = held.pop_front().expect("a held item");
    rig.event(&own, done_event(request, item_id));
    rig.tick(3, true);
    assert!(lane.drain().stopped, "idle and retiring: stopped");
    assert_eq!(rig.state.queued(), 2, "the rest waits for the next lane");
}

mod gaps;
mod lane_end;
