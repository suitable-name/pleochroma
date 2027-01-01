//! The reply a coordinator relays to its viewer is bound by one deadline for the whole reply, not
//! by a write timeout that restarts with every write.

use super::forward::reply_on;
use crate::{
    blocks::clock::Clock,
    serve::ConnectionTimeouts,
    test_support::{clock::ManualClock, trickle::TricklePeer},
};
use pleochroma_net::messages::{ErrorMsg, TiltCurvesResponse, error_codes};
use std::time::Duration;

/// A viewer that takes one byte per second and a bound of 5 s: no single write of the relayed
/// reply is slow, but the whole reply is. The write ends `TimedOut` at the one deadline of the
/// reply, after the bytes the deadline allows, and the standing bound is put back. Fails when
/// `forward::reply_on` writes under a write timeout that restarts with every write.
#[test]
fn a_relayed_reply_written_to_a_viewer_that_trickles_ends_at_the_deadline_of_the_whole_reply() {
    let clock = ManualClock::new();
    let started = clock.now();
    let bound = Duration::from_secs(5);
    let mut viewer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
    let response = TiltCurvesResponse::Error(ErrorMsg {
        code: error_codes::ALL_WORKERS_LOST,
        message: "the joined worker computing the tilt curves was lost".to_string(),
        request_id: Some(3),
    });

    let Err(error) = reply_on(
        &mut viewer,
        &response,
        &ConnectionTimeouts::all(bound),
        &clock,
    ) else {
        panic!("the deadline of the reply ends the write");
    };

    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        bound,
        "ended at the deadline, no later"
    );
    assert_eq!(viewer.taken, 5, "one byte per second until the deadline");
    assert_eq!(
        viewer.write_timeout,
        Some(bound),
        "the standing bound is back"
    );
}
