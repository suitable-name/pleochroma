//! The events written while a map is fetched are bound by one deadline for the whole event, not
//! by a write timeout that restarts with every write.

use super::{
    AssetCache,
    fetch::{Pending, Waits, request_within},
};
use crate::{
    blocks::clock::Clock,
    test_support::{TempDir, clock::ManualClock, trickle::TricklePeer},
};
use pleochroma_net::scene::HdrEnvironment;
use std::time::Duration;

/// A viewer that takes one byte per second: the `NEED_ASSET` that opens the wait is not slow in
/// any one write (each is inside the request write bound of 10 s), but the whole event is. The
/// wait ends `TimedOut` after the bound of the event, with as many bytes taken as it allows, and
/// the request write bound is put back on the stream. Fails when the event is written under a
/// write timeout that restarts with every write (`write_within` in `write_event` replaced by a
/// plain `set_write_timeout`).
#[test]
fn a_need_asset_written_to_a_peer_that_trickles_ends_at_the_deadline_of_the_whole_event() {
    let dir = TempDir::new("fetch-deadline");
    let cache = AssetCache::open(dir.path(), 1 << 24).expect("a cache");
    let environment = HdrEnvironment {
        content_hash: [3; 32],
        width: 16,
        height: 8,
    };
    let clock = ManualClock::new();
    let started = clock.now();
    let write = Duration::from_secs(10);
    let waits = Waits {
        asset: Duration::from_secs(3600),
        heartbeat: Duration::from_secs(3600),
        idle: Duration::from_secs(300),
        write,
        replies: crate::serve::ConnectionTimeouts::default().replies(write),
    };
    let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());

    let Err(error) = request_within(
        &mut peer,
        &cache,
        Pending {
            request_id: 5,
            cadence_ms: 100,
            hdr: &environment,
        },
        &waits,
        &clock,
    ) else {
        panic!("the deadline of the event ends the wait");
    };
    assert!(error.to_string().contains("deadline exceeded"), "{error}");
    assert_eq!(
        clock.now() - started,
        write,
        "ended at the deadline, no later"
    );
    assert_eq!(peer.taken, 10, "one byte per second until the deadline");
    assert_eq!(peer.write_timeout, Some(write), "the request bound is back");
}
