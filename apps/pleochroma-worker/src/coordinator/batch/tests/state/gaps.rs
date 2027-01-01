//! Tests of the router state that pin the paths the main tests do not reach: a viewer that
//! leaves, a cancel while a lane is lost, refused items, an oversize picture, a stop
//! and the manager's wake-up requests.

use super::{
    BatchDone, BatchItem, BatchItemDoneHeader, LaneEvent, LaneKind, Outgoing, Rig, StreamEvent,
    count_batch_done, done_event, failed_event, heartbeat, item, item_ids, request_done, worker,
};
use std::time::Duration;

fn cancelled_done(request_id: u32) -> StreamEvent {
    StreamEvent::BatchDone(BatchDone {
        request_id,
        cancelled: true,
    })
}

/// A viewer that leaves with items queued and in flight: its queue goes, the lane gets
/// a cancel, and a late answer reaches nobody.
#[test]
fn a_viewer_that_leaves_cancels_its_work_and_late_answers_are_dropped() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1, 2, 3]);
    let request = lane.drain().requests[0].lane_request_id;
    assert_eq!(rig.state.queued(), 2);
    rig.state.close_session(viewer.conn, rig.start);
    assert_eq!(lane.drain().cancels, [request]);
    assert_eq!(rig.state.queued(), 0);
    rig.event(&key, done_event(request, 0));
    rig.event(&key, request_done(request));
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    assert!(
        lane.drain().requests.is_empty(),
        "nothing is placed for a viewer that left"
    );
}

/// A cancel that arrives while the batch's items wait again after a lost lane ends the
/// batch at once, cancelled.
#[test]
fn a_cancel_after_the_lane_was_lost_ends_the_batch_cancelled() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(lane.drain().requests.len(), 1);
    rig.event(&key, LaneEvent::Lost("gone".to_owned()));
    assert_eq!(rig.state.queued(), 2);
    rig.state.cancel(viewer.conn, 1, rig.start);
    assert_eq!(rig.state.queued(), 0);
    assert_eq!(viewer.events(), [cancelled_done(1)]);
}

/// Of two batches of one connection on one lane only the cancelled one is cancelled.
#[test]
fn a_cancel_touches_only_its_own_batch() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 8);
    rig.submit(&viewer, 1, &[0]);
    rig.submit(&viewer, 2, &[10]);
    let sent = lane.drain();
    assert_eq!(sent.requests.len(), 2);
    let first = sent.requests[0].lane_request_id;
    let second = sent.requests[1].lane_request_id;
    rig.state.cancel(viewer.conn, 1, rig.start);
    assert_eq!(lane.drain().cancels, [first]);
    rig.event(&key, done_event(second, 10));
    rig.event(&key, request_done(second));
    let events = viewer.events();
    assert_eq!(count_batch_done(&events), 1);
    assert_eq!(
        events.last(),
        Some(&StreamEvent::BatchDone(BatchDone {
            request_id: 2,
            cancelled: false
        }))
    );
}

/// A `BATCH_DONE` that leaves items unanswered is a refusal: the items are sent once
/// more, and fail the second time.
#[test]
fn an_unanswered_item_at_the_request_end_is_resent_once_then_fails() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[7]);
    let first = lane.drain().requests[0].lane_request_id;
    rig.event(&key, request_done(first));
    let again = lane.drain().requests;
    assert_eq!(again.len(), 1, "sent once more");
    assert_eq!(item_ids(&again[0]), [7]);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    rig.event(&key, request_done(again[0].lane_request_id));
    let events = viewer.events();
    assert!(
        matches!(&events[0], StreamEvent::BatchItemFailed(f) if f.item_id == 7),
        "{events:?}"
    );
    assert_eq!(count_batch_done(&events), 1);
    assert!(lane.drain().requests.is_empty());
}

/// Identify a picture by the work the lane actually received, even when both viewers
/// used the same request and item ids.
fn replacement_answer(request_id: u32, picture: &BatchItem) -> LaneEvent {
    let header = BatchItemDoneHeader {
        request_id,
        item_id: picture.item_id,
        samples_done: picture.samples,
        payload_len: 3,
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    let bytes = vec![
        0x89,
        u8::try_from(picture.first_sample).expect("small sample index"),
        u8::try_from(picture.item_id).expect("small item id"),
    ];
    LaneEvent::Item(StreamEvent::BatchItemDone(header), Some(bytes))
}

fn expected_picture(request_id: u32, item_id: u32, bytes: [u8; 3]) -> Outgoing {
    let header = BatchItemDoneHeader {
        request_id,
        item_id,
        samples_done: 8,
        payload_len: 3,
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    (StreamEvent::BatchItemDone(header), Some(bytes.to_vec()))
}

const fn expected_end(request_id: u32) -> Outgoing {
    let done = BatchDone {
        request_id,
        cancelled: false,
    };
    (StreamEvent::BatchDone(done), None)
}

fn check_replacement_delivery(
    second_id: u32,
    second_items: &[BatchItem],
    second_expected: &[Outgoing],
) {
    let mut rig = Rig::new();
    let (first, second) = (rig.open(), rig.open());
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 8);
    let first_items = [item(1), item(2)];
    rig.submit_items(&first, 1, first_items.to_vec());
    rig.submit_items(&second, second_id, second_items.to_vec());
    let original = lane.drain().requests;
    assert_eq!(original.len(), 2);
    assert_eq!(original[0].items, first_items);
    assert_eq!(original[1].items, second_items);
    rig.event(&key, LaneEvent::Lost("gone".to_owned()));
    assert_eq!(rig.state.queued(), first_items.len() + second_items.len());

    let next = worker("b");
    let replacement = rig.lane(&next, LaneKind::Remote, 8);
    let retries = replacement.drain().requests;
    assert_eq!(retries.len(), 2);
    assert_ne!(retries[0].lane_request_id, retries[1].lane_request_id);
    assert!(retries.iter().any(|r| r.items == first_items));
    assert!(retries.iter().any(|r| r.items == second_items));

    // Late answers from the lost lane must not consume the replacement's work.
    for request in original {
        for picture in request.items {
            rig.event(&key, done_event(request.lane_request_id, picture.item_id));
        }
        rig.event(&key, request_done(request.lane_request_id));
    }
    assert_eq!(first.outgoing(), [] as [Outgoing; 0]);
    assert_eq!(second.outgoing(), [] as [Outgoing; 0]);

    // Reverse both dispatch order and item order. Each viewer's batch must end
    // independently, immediately after its own last picture.
    for request in retries.iter().rev() {
        let id = request.lane_request_id;
        for picture in request.items.iter().rev() {
            rig.event(&next, replacement_answer(id, picture));
        }
        rig.event(&next, request_done(id));
        if request.items == first_items {
            assert_eq!(
                first.outgoing(),
                [
                    expected_picture(1, 2, [0x89, 0, 2]),
                    expected_picture(1, 1, [0x89, 0, 1]),
                    expected_end(1),
                ]
            );
            assert_eq!(second.outgoing(), [] as [Outgoing; 0]);
        } else {
            assert_eq!(second.outgoing(), second_expected);
            assert_eq!(first.outgoing(), [] as [Outgoing; 0]);
        }
        rig.event(&next, done_event(id, request.items[0].item_id));
        rig.event(&next, request_done(id));
        assert_eq!(first.outgoing(), [] as [Outgoing; 0]);
        assert_eq!(second.outgoing(), [] as [Outgoing; 0]);
    }
    assert_eq!(rig.state.queued(), 0);
    assert!(replacement.drain().requests.is_empty());
}

#[test]
fn two_viewers_on_a_lost_lane_both_get_their_items_back() {
    check_replacement_delivery(
        5,
        &[item(3)],
        &[expected_picture(5, 3, [0x89, 0, 3]), expected_end(5)],
    );
}

#[test]
fn viewers_reusing_request_and_item_ids_after_lane_loss_get_their_own_pictures() {
    let second_items = [1, 2].map(|id| BatchItem {
        first_sample: 8,
        ..item(id)
    });
    check_replacement_delivery(
        1,
        &second_items,
        &[
            expected_picture(1, 2, [0x89, 8, 2]),
            expected_picture(1, 1, [0x89, 8, 1]),
            expected_end(1),
        ],
    );
}

/// A `Send` to a lane whose thread is gone takes the lane out of the books and the
/// items wait for another.
#[test]
fn a_send_to_a_dead_lane_removes_it_and_requeues_the_items() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    drop(lane);
    rig.submit(&viewer, 1, &[0]);
    assert!(!rig.state.has_lane(&key));
    assert_eq!(rig.state.queued(), 1);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
}

/// An event of a lane that is not in the books changes nothing.
#[test]
fn an_event_of_an_unknown_lane_is_ignored() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    rig.submit(&viewer, 1, &[0]);
    rig.event(&worker("ghost"), done_event(1, 0));
    rig.event(&worker("ghost"), LaneEvent::Lost("x".to_owned()));
    assert_eq!(rig.state.queued(), 1);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    assert!(!rig.state.has_lane(&key));
}

/// A lane that arrives while items wait receives them.
#[test]
fn a_lane_added_while_items_wait_receives_them() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(rig.state.queued(), 2);
    let lane = rig.lane(&worker("a"), LaneKind::Remote, 4);
    let requests = lane.drain().requests;
    assert_eq!(requests.len(), 1);
    assert_eq!(item_ids(&requests[0]), [0, 1]);
    assert_eq!(rig.state.queued(), 0);
}

/// `stop_all` stops every lane and empties the books.
#[test]
fn stop_all_stops_the_lanes_and_clears_the_queue() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 1);
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(rig.state.queued(), 1);
    rig.state.stop_all();
    assert!(lane.drain().stopped);
    assert_eq!(rig.state.queued(), 0);
    assert!(!rig.state.has_lane(&key));
}

/// A picture no lane can take waits for the manager to check every eligible machine.
/// A later submission must not inherit an earlier check, even during the same tick.
#[test]
fn an_oversize_item_waits_only_while_a_larger_machine_exists() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("small");
    let _lane = rig.lane_sized(&key, LaneKind::Remote, 4, 8);
    rig.submit(&viewer, 1, &[0]);
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    let first = rig
        .state
        .waiting_generation()
        .expect("waiting for a size check");
    rig.state.tick(rig.start, true, Some((first, 8)));
    let events = viewer.events();
    assert!(
        matches!(events.first(), Some(StreamEvent::BatchItemFailed(_))),
        "no larger machine is known: {events:?}"
    );
    assert_eq!(rig.state.queued(), 0);

    rig.submit(&viewer, 2, &[1]);
    rig.state.tick(rig.start, true, Some((first, 8)));
    assert_eq!(
        rig.state.queued(),
        1,
        "the old check missed this submission"
    );
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);
    let second = rig.state.waiting_generation().expect("the new submission");
    rig.state.tick(rig.start, true, Some((second, 1_000_000)));
    assert_eq!(rig.state.queued(), 1, "a larger machine may come");
    assert_eq!(viewer.events(), [] as [StreamEvent; 0]);

    rig.state.tick(rig.start, true, Some((second, 15)));
    assert_eq!(rig.state.queued(), 0, "the largest machine is too small");
    let events = viewer.events();
    assert!(matches!(
        events.first(),
        Some(StreamEvent::BatchItemFailed(_))
    ));
}

/// Only connections that hold a credit grant divide the credits; a viewer without a
/// batch session does not, and a dropped grant gives its share back.
#[test]
fn connections_without_a_grant_do_not_divide_the_credits() {
    let mut rig = Rig::new();
    let _no_batches = (rig.open(), rig.open(), rig.open());
    assert_eq!(rig.state.credits_for_new_connection(0), 10);
    rig.state.add_grant();
    assert_eq!(rig.state.credits_for_new_connection(0), 5);
    rig.state.release_grant();
    assert_eq!(rig.state.credits_for_new_connection(0), 10);
    rig.state.release_grant();
    assert_eq!(
        rig.state.credits_for_new_connection(0),
        10,
        "releasing more than was added stays at none"
    );
}

/// Placement follows the measured rates. Two unmeasured lanes take one picture each;
/// the one that answers in 10 s measures ten times the rate of the one that needs 100 s. The
/// next picture goes to the fast lane, and the one after that waits for the fast lane rather
/// than go to the slow lane that is free.
#[test]
fn placement_follows_the_rates_the_lanes_measured() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let (slow, fast) = (worker("a"), worker("b"));
    let slow_rx = rig.lane(&slow, LaneKind::Remote, 1);
    let fast_rx = rig.lane(&fast, LaneKind::Remote, 1);
    rig.submit(&viewer, 1, &[0, 1]);
    let slow_request = slow_rx.drain().requests[0].lane_request_id;
    let fast_request = fast_rx.drain().requests[0].lane_request_id;
    rig.event_at(&fast, done_event(fast_request, 1), 10);
    rig.event_at(&slow, done_event(slow_request, 0), 100);
    let _ = viewer.events();

    rig.submit_at(&viewer, 2, &[2], 100);
    assert!(
        slow_rx.drain().requests.is_empty(),
        "the slow lane is free but slower"
    );
    assert_eq!(item_ids(&fast_rx.drain().requests[0]), [2]);

    rig.submit_at(&viewer, 3, &[3], 100);
    assert!(
        slow_rx.drain().requests.is_empty(),
        "the picture waits for the fast lane"
    );
    assert!(
        fast_rx.drain().requests.is_empty(),
        "the fast lane's window is full"
    );
    assert_eq!(rig.state.queued(), 1);
}

/// The manager sleeps long when the router has nothing and short when it has pictures
/// or lanes.
#[test]
fn the_pass_interval_follows_the_work() {
    let mut rig = Rig::new();
    let idle = rig.state.pass_interval();
    assert_eq!(idle, Duration::from_secs(1));
    let viewer = rig.open();
    rig.submit(&viewer, 1, &[0]);
    let busy = rig.state.pass_interval();
    assert_eq!(busy, Duration::from_millis(100));
    assert!(busy < idle);
}

/// What creates work asks for a pass; an answered picture or a heartbeat does not,
/// a lost lane does.
#[test]
fn work_requests_a_pass_and_ordinary_answers_do_not() {
    let mut rig = Rig::new();
    assert!(!rig.state.pass_requested());
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    assert!(rig.state.pass_requested(), "a new lane");
    rig.state.clear_pass_request();
    rig.submit(&viewer, 1, &[0, 1]);
    assert!(rig.state.pass_requested(), "a submit");
    rig.state.clear_pass_request();
    let request = lane.drain().requests[0].lane_request_id;
    rig.event(&key, heartbeat(10, 0));
    rig.event(&key, failed_event(request, 0, "bad"));
    rig.event(&key, done_event(request, 1));
    assert!(!rig.state.pass_requested(), "ordinary answers");
    rig.event(&key, LaneEvent::Lost("gone".to_owned()));
    assert!(rig.state.pass_requested(), "a lost lane");
    rig.state.clear_pass_request();
    assert!(!rig.state.pass_requested());
    rig.state.request_pass();
    assert!(rig.state.pass_requested());
}
