//! The write bound of an authenticated connection (`serve::connection::STANDING_WRITE_TIMEOUT`).
//!
//! Every reply re-arms a shrinking timeout until its deadline, then restores the previous
//! phase's bound. Every request ends with the standing bound restored before the next wait.

use super::fixtures::{DuplexHalf, test_db, tiny_scene};
use crate::serve::{STANDING_WRITE_TIMEOUT, handle_connection};
use pleochroma_net::{
    handshake,
    messages::{
        BatchItem, BatchRenderRequest, BatchReply, ClientMessage, write_hello_message,
        write_message,
    },
};
use std::time::Duration;

/// Every value `set_write_timeout` received while `handle_connection` served `messages` after
/// the `HELLO` (a zoning one when `zoning`), in order.
fn write_timeouts(zoning: bool, messages: &[ClientMessage]) -> Vec<Option<Duration>> {
    let mut input = Vec::new();
    let hello = if zoning {
        handshake::local_hello_zoning()
    } else {
        handshake::local_hello()
    };
    write_hello_message(&mut input, &hello).unwrap();
    for message in messages {
        write_message(&mut input, message).unwrap();
    }
    let mut duplex = DuplexHalf::new(input);
    handle_connection(&mut duplex, 2, &test_db()).unwrap();
    duplex.write_timeouts
}

/// The request bound must be armed independently of the WELCOME deadline.
fn set_a_bound_of_its_own(seen: &[Option<Duration>]) -> bool {
    seen.contains(&Some(
        crate::serve::ConnectionTimeouts::default().request_write,
    ))
}

/// The invariant every request must keep: the connection starts on the standing bound, never
/// blocks, and any other bound is followed by the standing one.
fn assert_standing_throughout(seen: &[Option<Duration>], what: &str) {
    let standing = Some(STANDING_WRITE_TIMEOUT);
    assert_eq!(seen.first(), Some(&standing), "{what}: armed after HELLO");
    assert!(
        !seen.contains(&None),
        "{what}: the connection must never go back to a blocking write: {seen:?}"
    );
    assert_eq!(
        seen.last(),
        Some(&standing),
        "{what}: ends on the standing bound"
    );
    // The reply or request restores standing, then the next read arms it again. A missing
    // restore must not be masked by that next wait.
    assert!(seen.ends_with(&[standing, standing]), "{what}: {seen:?}");
}

/// `HELLO` alone: the bound is on before the first request is read.
#[test]
fn the_standing_write_timeout_is_armed_right_after_hello() {
    let seen = write_timeouts(false, &[]);
    assert_standing_throughout(&seen, "HELLO");
}

/// A batch sets its own bound while it runs and puts the standing one back.
#[test]
fn a_batch_puts_the_standing_write_timeout_back() {
    let scene = tiny_scene();
    let batch = BatchRenderRequest {
        request_id: 1,
        reply: BatchReply::FinalPng,
        items: vec![BatchItem {
            item_id: 0,
            width: scene.width,
            height: scene.height,
            scene,
            first_sample: 0,
            samples: 2,
        }],
    };
    let seen = write_timeouts(false, &[ClientMessage::BatchRenderRequest(Box::new(batch))]);
    assert!(
        set_a_bound_of_its_own(&seen),
        "the batch sets a bound of its own: {seen:?}"
    );
    assert_standing_throughout(&seen, "batch");
}

/// A live pass sets its own bound while it runs and puts the standing one back.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_live_pass_puts_the_standing_write_timeout_back() {
    use pleochroma::renderer::adaptive::LiveTiles;
    use pleochroma_net::messages::{LivePassRequest, LiveTileSet};

    let scene = pleochroma_net::SceneState {
        width: 16,
        height: 16,
        ..tiny_scene()
    };
    let live = LiveTiles::from_indices(scene.width, scene.height, 8, vec![0]);
    let request = LivePassRequest {
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 2,
        live: LiveTileSet::from_live(&live),
    };
    let seen = write_timeouts(true, &[ClientMessage::LivePassRequest(Box::new(request))]);
    assert!(
        set_a_bound_of_its_own(&seen),
        "the live pass sets a bound of its own: {seen:?}"
    );
    assert_standing_throughout(&seen, "live pass");
}
