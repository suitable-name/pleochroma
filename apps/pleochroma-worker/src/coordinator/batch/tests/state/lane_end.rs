//! Tests of a lane whose thread is gone: a command to it finds the channel closed, or the
//! thread ended without reporting its end.

use super::{BatchDone, LaneKey, LaneKind, Rig, StreamEvent, worker};

/// A `Release` that finds the channel closed means no `Released` will ever come; the
/// lane must leave the books, or the machine never gets a batch lane again.
#[test]
fn a_release_to_a_lane_whose_thread_is_gone_takes_the_lane_out_of_the_books() {
    let mut rig = Rig::new();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 4);
    drop(lane);
    rig.tick(2, true);
    assert!(
        !rig.state.has_lane(&key),
        "the failed release left the lane in the books"
    );
}

/// A `Cancel` that finds the channel closed ends the lane at once, so the cancelled
/// batch ends instead of waiting for a `BATCH_DONE` that cannot come.
#[test]
fn a_cancel_to_a_lane_whose_thread_is_gone_takes_the_lane_out_and_ends_the_batch() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(lane.drain().requests.len(), 1);
    drop(lane);
    rig.state.cancel(viewer.conn, 1, rig.start);
    assert!(!rig.state.has_lane(&key));
    assert_eq!(
        viewer.events(),
        [StreamEvent::BatchDone(BatchDone {
            request_id: 1,
            cancelled: true
        })]
    );
}

/// The same when the viewer's connection closes while its lane request is in flight.
#[test]
fn closing_a_session_drops_a_lane_whose_thread_is_gone() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let lane = rig.lane(&key, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(lane.drain().requests.len(), 1);
    drop(lane);
    rig.state.close_session(viewer.conn, rig.start);
    assert!(!rig.state.has_lane(&key));
}

/// Every command that finds its lane thread gone takes the lane out of the books: the
/// `Cancel` of a request in flight, the `Release` of an idle remote lane and the `Stop` of an
/// idle own lane.
#[test]
fn every_command_that_finds_a_dead_lane_takes_it_out_of_the_books() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let (cancelled, released, stopped) = (worker("a"), worker("b"), LaneKey::Own);

    let lane = rig.lane(&cancelled, LaneKind::Remote, 2);
    rig.submit(&viewer, 1, &[0, 1]);
    assert_eq!(lane.drain().requests.len(), 1);
    drop(lane);
    rig.state.cancel(viewer.conn, 1, rig.start);
    assert!(!rig.state.has_lane(&cancelled), "after a failed Cancel");

    drop(rig.lane(&released, LaneKind::Remote, 4));
    rig.tick(2, true);
    assert!(!rig.state.has_lane(&released), "after a failed Release");

    drop(rig.lane(&stopped, LaneKind::Own, 4));
    rig.tick(60, true);
    assert!(!rig.state.has_lane(&stopped), "after a failed Stop");
}

/// A thread that ended without a last event (a panic) is ended by the generation of
/// its lane: the items go back to the queue, and a newer lane of the same machine is safe.
#[test]
fn a_lane_whose_thread_ended_unreported_is_ended_by_its_generation_only() {
    let mut rig = Rig::new();
    let viewer = rig.open();
    let key = worker("a");
    let (lane, generation) = rig.lane_generation(&key, LaneKind::Remote, 4);
    rig.submit(&viewer, 1, &[0, 1, 2]);
    assert_eq!(lane.drain().requests.len(), 1);

    assert!(
        !rig.state.end_lane(&key, generation + 1, true, rig.start),
        "another generation is not this lane"
    );
    assert!(rig.state.has_lane(&key));

    assert!(rig.state.end_lane(&key, generation, true, rig.start));
    assert!(!rig.state.has_lane(&key));
    assert_eq!(rig.state.queued(), 3, "what it held is placed again");
    assert!(!rig.state.end_lane(&key, generation, true, rig.start));

    let (_newer, newer_generation) = rig.lane_generation(&key, LaneKind::Remote, 4);
    assert_ne!(
        newer_generation, generation,
        "every start has its own generation"
    );
    assert!(
        !rig.state.end_lane(&key, generation, true, rig.start),
        "the dead lane's thread does not end its successor"
    );
    assert!(rig.state.has_lane(&key));
}
