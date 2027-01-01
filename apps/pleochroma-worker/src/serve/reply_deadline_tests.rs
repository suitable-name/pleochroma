//! The one reply of a tilt-curves, RI-range or pattern-score request is bound by one deadline for
//! the whole reply, not by a write timeout that restarts with every write.

use super::{ConnectionTimeouts, pattern_score, ri_range, tests::fixtures::tiny_scene, tilt};
use crate::{
    blocks::clock::Clock,
    test_support::{clock::ManualClock, trickle::TricklePeer},
};
use pleochroma::color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION, PatternRequest};
use pleochroma_editor::ri_range::THRESHOLD_VERSION;
use pleochroma_net::messages::{NetError, PatternScoreRequest, RiRangeRequest, TiltCurvesRequest};
use std::time::Duration;

/// Runs `handle` against a peer that takes one byte per second under a reply bound of 5 s, and
/// checks what a reply written under one deadline for the whole reply looks like: the write ends
/// `TimedOut` at the deadline, after the bytes it allows, and the standing bound is put back.
fn assert_ends_at_the_deadline_of_the_whole_reply(
    handle: impl FnOnce(&mut TricklePeer<'_>, &ConnectionTimeouts, &ManualClock) -> Result<(), NetError>,
) {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

    let Err(error) = handle(&mut peer, &ConnectionTimeouts::all(bound), &clock) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 5, "one byte per second until the deadline");
    assert_eq!(
        peer.write_timeout,
        Some(bound),
        "the standing bound is back"
    );
}

/// The refusal of a tilt-curves request (a scene without facets), written to a peer that takes
/// one byte per second. Fails when `analysis::refuse` writes under a write timeout that restarts
/// with every write.
#[test]
fn a_tilt_refusal_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let mut scene = tiny_scene();
    scene.planes.clear();
    let request = TiltCurvesRequest {
        request_id: 1,
        scene,
        model_version: FIGURE_MODEL_VERSION,
    };
    assert_ends_at_the_deadline_of_the_whole_reply(|peer, timeouts, clock| {
        tilt::handle_tilt_curves_request_inner(peer, &request, None, (timeouts, clock))
    });
}

/// The refusal of an RI-range request of another thresholds version, written to a peer that takes
/// one byte per second. Fails like the tilt test.
#[test]
fn an_ri_range_refusal_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let request = RiRangeRequest {
        request_id: 1,
        scene: tiny_scene(),
        threshold_version: THRESHOLD_VERSION.wrapping_add(1),
    };
    assert_ends_at_the_deadline_of_the_whole_reply(|peer, timeouts, clock| {
        ri_range::handle_inner(peer, &request, None, (timeouts, clock))
    });
}

/// The refusal of a pattern-score request of another model version, written to a peer that takes
/// one byte per second. Fails like the tilt test.
#[test]
fn a_pattern_refusal_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let request = PatternScoreRequest {
        request_id: 1,
        scene: tiny_scene(),
        model_version: PATTERN_MODEL_VERSION.wrapping_add(1),
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        rock: PatternRequest::rock(),
        second: PatternRequest::second_grid(),
        dark_pocket_min_poses: 10,
    };
    assert_ends_at_the_deadline_of_the_whole_reply(|peer, timeouts, clock| {
        pattern_score::handle_inner(peer, &request, None, (timeouts, clock))
    });
}
