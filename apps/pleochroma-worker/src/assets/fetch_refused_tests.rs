//! The decode thread of a fetched HDR map when the system refuses it: the request fails with a
//! sentence, and nothing is decoded, registered or written.

use super::{
    decoded,
    fetch::{Fetched, Pending, decode_with_heartbeats_using},
    tests::Scripted,
};
use crate::{blocks::thread_start::RefusingThreads, test_support::unique_hdr};
use pleochroma_net::{
    messages::{content_hash, error_codes},
    scene::HdrEnvironment,
};
use std::sync::Arc;

/// A refused decode thread answers the request with `ASSET_FAILED` naming the request and the
/// map, returns at once (no wait loop for a result that never comes), writes nothing to the
/// client (no heartbeat), and leaves the map unregistered so a later request decodes it afresh.
#[test]
fn a_refused_decode_thread_fails_the_request_and_registers_nothing() {
    let bytes = unique_hdr(16, 8);
    let hdr = HdrEnvironment {
        content_hash: content_hash(&bytes),
        width: 16,
        height: 8,
    };
    let pending = Pending {
        request_id: 7,
        cadence_ms: 100,
        hdr: &hdr,
    };
    let mut written = Scripted::default();
    let fetched = decode_with_heartbeats_using(
        &RefusingThreads::always(),
        &mut written,
        pending,
        Arc::new(bytes),
        std::time::Duration::from_secs(10),
    );
    let Ok(Fetched::Failed(error)) = fetched else {
        panic!("a refused thread must fail the request");
    };
    assert_eq!(error.code, error_codes::ASSET_FAILED);
    assert_eq!(error.request_id, Some(7));
    assert!(
        error
            .message
            .contains("could not start a thread to decode it"),
        "{}",
        error.message
    );
    assert!(written.out.is_empty(), "nothing was written to the client");
    assert!(
        decoded::lookup(&hdr.content_hash).is_none(),
        "no map was registered"
    );
}
