//! What of a worker's reply is usable, what a worker may ask and which of its
//! errors fail the job at once.
//!
//! The replies are replayed from bytes over a connection that never waits, so the tests neither
//! sleep nor read the clock.

use super::*;
use crate::coordinator::lanes::reader::LaneTimeouts;
use pleochroma_net::messages::{Done, ErrorMsg, Stats, error_codes, write_stream_event};
use std::{
    io::{Cursor, Read},
    time::Duration,
};

/// The chunk of these tests: samples 10 to 13 of a 2x2 picture, as request 1.
const FIRST: u32 = 10;
const SAMPLES: u32 = 4;

/// A worker connection that replays prepared bytes, then reports EOF.
struct Replay(Cursor<Vec<u8>>);

impl Read for Replay {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Replay {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl WorkerConn for Replay {
    fn set_timeouts(&mut self, _: Option<Duration>, _: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

fn request() -> RenderRequest {
    let mut scene = crate::serve::tests::fixtures::tiny_scene();
    scene.width = 2;
    scene.height = 2;
    worker_request(1, &scene, (FIRST, SAMPLES), RequestIntent::Batch)
}

/// The bytes of a raw `FRAME` of two samples from `first`: a 2x2 picture of no radiance.
fn frame(bytes: &mut Vec<u8>, first: u32) {
    let payload = [0_u8; 48];
    let header = FrameHeader::for_payload_sized(1, first, 2, (2, 2), &payload);
    write_stream_event(bytes, &StreamEvent::Frame(header), Some(&payload))
        .expect("a frame encodes");
}

fn done(bytes: &mut Vec<u8>) {
    let done = Done {
        request_id: 1,
        cancelled: false,
        stats: Stats {
            samples_done: SAMPLES,
            requested_cadence_ms: 0,
            effective_cadence_ms: 0,
            reclaimed_samples: 0,
        },
    };
    write_stream_event(bytes, &StreamEvent::Done(done), None).expect("a DONE encodes");
}

fn error(bytes: &mut Vec<u8>, code: u32) {
    let error = ErrorMsg {
        code,
        message: "the scene has no facets".to_string(),
        request_id: Some(1),
    };
    write_stream_event(bytes, &StreamEvent::Error(error), None).expect("an ERROR encodes");
}

/// Runs `request()` against a worker that sent `bytes`.
fn replayed(bytes: Vec<u8>) -> Reply {
    replayed_into(bytes, &RemotePreparing::default())
}

/// [`replayed`], with the worker's `PREPARING` counts going to `preparing`.
fn replayed_into(bytes: Vec<u8>, preparing: &RemotePreparing) -> Reply {
    replayed_holding(bytes, preparing, None)
}

/// [`replayed_into`], with the HDR map the job holds.
fn replayed_holding(
    bytes: Vec<u8>,
    preparing: &RemotePreparing,
    asset: Option<&HeldAsset>,
) -> Reply {
    let request = request();
    let mut conn = Replay(Cursor::new(bytes));
    let cancel = CancelToken::new();
    let mut reader = PatientReader::new(&mut conn, 1, LaneTimeouts::default(), || false);
    let exchange = Exchange {
        worker_id: 7,
        cancel: &cancel,
        timeouts: LaneTimeouts::default(),
        asset,
        preparing,
    };
    let reply = Reply::new(4);
    read_reply(
        &mut reader,
        exchange,
        &request,
        &mut PayloadDecoder::new(),
        reply,
    )
}

/// A worker's `PREPARING` lands in the counts of the exchange it was read on (the
/// coordinator's own), not in a process-wide book, and another set of counts stays empty.
#[test]
fn a_workers_preparing_count_goes_to_the_exchanges_own_counts() {
    use pleochroma_net::messages::Preparing;
    let mut bytes = Vec::new();
    write_stream_event(
        &mut bytes,
        &StreamEvent::Preparing(Preparing {
            request_id: 1,
            done: 3,
            total: 9,
        }),
        None,
    )
    .expect("a PREPARING encodes");
    let mine = RemotePreparing::default();
    let other = RemotePreparing::default();
    let _ = replayed_into(bytes, &mine);
    let tracker = crate::serve::warmup::Tracker::with_remote(std::sync::Arc::new(mine));
    assert_eq!(tracker.preparing(), Some((3, 9)));
    let alone = crate::serve::warmup::Tracker::with_remote(std::sync::Arc::new(other));
    assert_eq!(alone.preparing(), None);
}

/// Two frames of the same two samples fill the count but do not tile the chunk. Ended by
/// `ERROR`, they are no more usable than ended by `DONE`, and the worker's error is not lost.
#[test]
fn frames_that_do_not_tile_the_chunk_are_discarded_whether_done_or_error_ends_them() {
    let mut ended_by_error = Vec::new();
    frame(&mut ended_by_error, FIRST + 2);
    frame(&mut ended_by_error, FIRST + 2);
    error(&mut ended_by_error, error_codes::NO_RENDER_CAPACITY);
    let reply = replayed(ended_by_error);
    assert_eq!(reply.done, 0, "nothing of a frame set that does not tile");
    assert!(reply.broken.is_none(), "the connection is still in sync");
    assert_eq!(reply.worker_code, Some(error_codes::NO_RENDER_CAPACITY));
    let why = reply.error.expect("the chunk failed");
    assert!(
        why.contains("worker error code"),
        "the worker's error stays: {why}"
    );

    let mut ended_by_done = Vec::new();
    frame(&mut ended_by_done, FIRST + 2);
    frame(&mut ended_by_done, FIRST + 2);
    done(&mut ended_by_done);
    let reply = replayed(ended_by_done);
    assert_eq!(reply.done, 0);
    let why = reply.error.expect("the chunk failed");
    assert!(why.contains("tile it exactly"), "{why}");

    let mut broken = Vec::new();
    frame(&mut broken, FIRST + 2);
    frame(&mut broken, FIRST + 2);
    let reply = replayed(broken);
    assert_eq!(reply.done, 0, "a stream that broke after such frames");
    assert!(reply.broken.is_some());
}

/// Frames that arrive out of order but tile the chunk are kept, with or without an
/// `ERROR` after them; a valid prefix is kept after an `ERROR` too.
#[test]
fn frames_that_tile_the_chunk_or_form_a_prefix_stay_usable() {
    let mut tiled = Vec::new();
    frame(&mut tiled, FIRST + 2);
    frame(&mut tiled, FIRST);
    error(&mut tiled, error_codes::NO_RENDER_CAPACITY);
    assert_eq!(replayed(tiled).done, SAMPLES);

    let mut prefix = Vec::new();
    frame(&mut prefix, FIRST);
    error(&mut prefix, error_codes::NO_RENDER_CAPACITY);
    assert_eq!(replayed(prefix).done, 2);

    let mut not_a_prefix = Vec::new();
    frame(&mut not_a_prefix, FIRST + 2);
    error(&mut not_a_prefix, error_codes::NO_RENDER_CAPACITY);
    assert_eq!(replayed(not_a_prefix).done, 0, "a tail alone is no prefix");
}

/// A frame past the chunk's end drops the connection, and a `DONE` after half the
/// chunk keeps the half and fails the chunk. Fails when `fold_frame` accepts a frame outside
/// the chunk or `finish_done` reports a short reply as complete.
#[test]
fn a_frame_past_the_chunk_breaks_the_reply_and_a_short_done_fails_it() {
    let mut outside = Vec::new();
    frame(&mut outside, FIRST + 3);
    done(&mut outside);
    let reply = replayed(outside);
    assert_eq!(reply.done, 0);
    let why = reply.broken.expect("the connection is discarded");
    assert!(why.contains("outside its chunk"), "{why}");

    let mut short = Vec::new();
    frame(&mut short, FIRST);
    done(&mut short);
    let reply = replayed(short);
    assert_eq!(reply.done, 2);
    assert!(reply.broken.is_none());
    let why = reply.error.expect("the chunk failed");
    assert!(why.contains("after 2 of 4 samples"), "{why}");

    let mut twice = Vec::new();
    frame(&mut twice, FIRST + 2);
    frame(&mut twice, FIRST + 2);
    done(&mut twice);
    assert_eq!(replayed(twice).done, 0, "a duplicate frame does not tile");

    let mut unordered = Vec::new();
    frame(&mut unordered, FIRST + 2);
    frame(&mut unordered, FIRST);
    error(&mut unordered, error_codes::NO_RENDER_CAPACITY);
    let reply = replayed(unordered);
    assert_eq!(
        reply.done, SAMPLES,
        "out of order, tiled, with an ERROR after"
    );
}

/// A `NEED_ASSET` with another hash than the job's map, or from a job that holds no
/// map, breaks the connection and sends nothing. Fails when the lane answers any hash.
#[test]
fn a_need_asset_for_a_map_the_job_does_not_hold_breaks_the_connection() {
    let map = vec![7_u8; 32];
    let hash = pleochroma_net::messages::content_hash(&map);
    let held = HeldAsset::new(
        pleochroma_net::scene::HdrEnvironment {
            content_hash: hash,
            width: 4,
            height: 2,
        },
        std::sync::Arc::new(map),
        None,
    );
    let other = pleochroma_net::messages::content_hash(&[1_u8; 32]);
    for (asked, holding) in [(other, Some(&held)), (hash, None)] {
        let mut bytes = Vec::new();
        write_stream_event(
            &mut bytes,
            &StreamEvent::NeedAsset {
                content_hash: asked,
            },
            None,
        )
        .expect("a NEED_ASSET encodes");
        done(&mut bytes);
        let reply = replayed_holding(bytes, &RemotePreparing::default(), holding);
        assert_eq!(reply.assets_sent, 0);
        let why = reply.broken.expect("the connection is discarded");
        assert!(why.contains("not this job's HDR map"), "{why}");
    }
}

/// The chunk's request bounds its frames: a header that declares one byte more than a
/// 2x2 picture can produce (48 bytes and 4096 of slack) is refused before its payload is read.
/// Fails when `run_request` reads under the framing layer's cap only.
#[test]
fn a_chunk_frame_over_the_requests_picture_is_refused_before_its_payload() {
    let answered = |payload_len: u32| {
        let header = FrameHeader {
            payload_len,
            ..FrameHeader::for_payload_sized(1, FIRST, 2, (2, 2), &[0_u8; 12])
        };
        let mut bytes = Vec::new();
        pleochroma_net::messages::write_control_message(&mut bytes, &StreamEvent::Frame(header))
            .expect("a header encodes");
        let mut conn = Replay(Cursor::new(bytes));
        let cancel = CancelToken::new();
        let preparing = RemotePreparing::default();
        let exchange = Exchange {
            worker_id: 7,
            cancel: &cancel,
            timeouts: LaneTimeouts::default(),
            asset: None,
            preparing: &preparing,
        };
        run_request(&mut conn, request(), &mut PayloadDecoder::new(), exchange)
            .broken
            .expect("no payload follows either header")
    };
    let over = answered(4145);
    assert!(over.contains("exceeds max"), "{over}");
    let within = answered(4144);
    assert!(!within.contains("exceeds max"), "{within}");
}

/// Settling a settled reply changes nothing.
#[test]
fn settling_twice_changes_nothing() {
    let mut reply = Reply::new(4);
    reply.done = 4;
    reply.prefix = false;
    reply.spans = vec![(FIRST + 2, 2), (FIRST + 2, 2)];
    let once = reply.settle((FIRST, SAMPLES), 7);
    let why = once.error.clone();
    let twice = once.settle((FIRST, SAMPLES), 7);
    assert_eq!((twice.done, twice.error, twice.discarded), (0, why, true));
}

/// A worker may ask for its map once per request.
#[test]
fn a_worker_asks_for_its_map_once_per_request() {
    let mut asks = AssetAsks::default();
    assert!(asks.allow(), "the first ask is answered");
    assert!(!asks.allow(), "a second ask is a worker that loops");
    assert!(!asks.allow());
    assert!(
        AssetAsks::default().allow(),
        "the next request starts afresh"
    );
}

/// Through the real read loop, a first `NEED_ASSET` for the job's map is answered and a
/// second one in the same request breaks the connection, whatever the first cost.
#[test]
fn a_worker_that_asks_for_its_map_twice_is_cut_off_by_the_read_loop() {
    let map = vec![7_u8; 32];
    let hash = pleochroma_net::messages::content_hash(&map);
    let held = HeldAsset::new(
        pleochroma_net::scene::HdrEnvironment {
            content_hash: hash,
            width: 4,
            height: 2,
        },
        std::sync::Arc::new(map),
        None,
    );
    let mut one_ask = Vec::new();
    write_stream_event(
        &mut one_ask,
        &StreamEvent::NeedAsset { content_hash: hash },
        None,
    )
    .expect("a NEED_ASSET encodes");
    done(&mut one_ask);
    let answered = replayed_holding(one_ask, &RemotePreparing::default(), Some(&held));
    assert_eq!(answered.assets_sent, 1, "the first ask is answered");
    assert!(answered.broken.is_none(), "{:?}", answered.broken);

    let mut two_asks = Vec::new();
    for _ in 0..2 {
        write_stream_event(
            &mut two_asks,
            &StreamEvent::NeedAsset { content_hash: hash },
            None,
        )
        .expect("a NEED_ASSET encodes");
    }
    done(&mut two_asks);
    let looped = replayed_holding(two_asks, &RemotePreparing::default(), Some(&held));
    assert_eq!(looped.assets_sent, 1, "the second ask is not answered");
    let why = looped.broken.expect("the connection is discarded");
    assert!(why.contains("asked for its HDR map twice"), "{why}");
}

/// An error the job itself decides ends the chunk with our own sentence naming the code as the
/// reason the job fails, after a single attempt; the worker's message is not forwarded.
#[test]
fn a_validation_failure_of_the_worker_is_final_and_names_its_code_not_its_text() {
    let mut bytes = Vec::new();
    error(&mut bytes, error_codes::VALIDATION_FAILED);
    let reply = replayed(bytes);
    let fatal = reply.fatal.expect("the job itself is refused");
    assert!(fatal.contains("VALIDATION_FAILED"), "{fatal}");
    assert!(!fatal.contains("the scene has no facets"), "{fatal}");
    assert!(fatal.contains("#7"), "{fatal}");
    assert_eq!(reply.worker_code, Some(error_codes::VALIDATION_FAILED));
}

/// A worker that is busy, or that refuses in its own way, is retried as before.
#[test]
fn a_busy_worker_is_retried_not_failed() {
    for code in [
        error_codes::NO_RENDER_CAPACITY,
        error_codes::REQUEST_IN_FLIGHT,
        error_codes::PRODUCER_STALLED,
    ] {
        let mut bytes = Vec::new();
        error(&mut bytes, code);
        let reply = replayed(bytes);
        assert_eq!(reply.fatal, None, "code {code}");
        assert_eq!(reply.worker_code, Some(code));
        assert!(reply.error.is_some(), "the chunk still fails");
    }
}
