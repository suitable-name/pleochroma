//! A new submission can arrive long after the previous capacity check. Use real
//! loopback lanes and run manager passes explicitly to control that ordering.

use super::{
    super::item, LivenessConfig, LoadBook, Registry, Router, SystemThreads, WAIT, has_lane,
    insert_batch_worker, queued, timeouts, worker,
};
use crate::serve::{Outgoing, QueuedBatch};
use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
use pleochroma_net::messages::{
    BatchDone, BatchItem, BatchItemDoneHeader, BatchRenderRequest, BatchReply, ClientMessage,
    StreamEvent, read_message, write_stream_event,
};
use std::{
    io::Cursor,
    net::TcpStream,
    sync::{Arc, atomic::AtomicBool, mpsc::Receiver},
};

fn batch(request_id: u32, picture: BatchItem) -> QueuedBatch {
    QueuedBatch {
        request: BatchRenderRequest {
            request_id,
            reply: BatchReply::FinalPng,
            items: vec![picture],
        },
        cancel: Arc::new(AtomicBool::new(false)),
    }
}

pub(super) fn large_batch() -> QueuedBatch {
    let mut picture = item(71);
    picture.width = 200;
    picture.height = 100;
    picture.scene.width = 200;
    picture.scene.height = 100;
    batch(42, picture)
}

/// Read the actual lane request and reply with a PNG of the worker's own color.
fn answer(peer: &mut TcpStream, expected: &BatchRenderRequest, color: [u8; 3]) {
    peer.set_read_timeout(Some(WAIT))
        .expect("bound a failed test");
    let message: ClientMessage = read_message(peer).expect("a request on the chosen worker");
    let ClientMessage::BatchRenderRequest(request) = message else {
        panic!("expected a batch request, got {message:?}");
    };
    assert_eq!(request.reply, BatchReply::FinalPng);
    assert_eq!(request.items, expected.items);
    let picture = &request.items[0];
    let pixels = RgbImage::from_pixel(picture.width, picture.height, Rgb(color));
    let mut png = Cursor::new(Vec::new());
    DynamicImage::ImageRgb8(pixels)
        .write_to(&mut png, ImageFormat::Png)
        .expect("encode the worker's picture");
    let data = png.into_inner();
    let header = BatchItemDoneHeader {
        request_id: request.request_id,
        item_id: picture.item_id,
        samples_done: picture.samples,
        payload_len: u32::try_from(data.len()).expect("small PNG"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    write_stream_event(peer, &StreamEvent::BatchItemDone(header), Some(&data))
        .expect("send the worker's picture");
    let done = BatchDone {
        request_id: request.request_id,
        cancelled: false,
    };
    write_stream_event(peer, &StreamEvent::BatchDone(done), None).expect("end the lane request");
}

fn expect_done(events: &Receiver<Outgoing>, request_id: u32) {
    let done = BatchDone {
        request_id,
        cancelled: false,
    };
    assert_eq!(
        events.recv_timeout(WAIT).expect("viewer batch ends"),
        (StreamEvent::BatchDone(done), None)
    );
    assert!(events.try_recv().is_err(), "unexpected extra viewer event");
}

fn expect_picture(events: &Receiver<Outgoing>, request: &BatchRenderRequest, color: [u8; 3]) {
    let (event, payload) = events
        .recv_timeout(WAIT)
        .expect("viewer receives a picture");
    let StreamEvent::BatchItemDone(header) = event else {
        panic!("expected a picture, got {event:?}");
    };
    let picture = &request.items[0];
    assert_eq!(header.request_id, request.request_id);
    assert_eq!(header.item_id, picture.item_id);
    assert_eq!(header.samples_done, picture.samples);
    let bytes = payload.expect("PNG payload");
    assert_eq!(usize::try_from(header.payload_len).unwrap(), bytes.len());
    let image = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
        .expect("decodable PNG")
        .into_rgb8();
    assert_eq!(image.dimensions(), (picture.width, picture.height));
    assert!(image.pixels().all(|pixel| pixel.0 == color));
    expect_done(events, request.request_id);
}

pub(super) fn finish_large(peer: &mut TcpStream, events: &Receiver<Outgoing>) {
    let expected = large_batch().request;
    assert_eq!(
        (expected.items[0].width, expected.items[0].height),
        (200, 100)
    );
    answer(peer, &expected, [20, 90, 50]);
    expect_picture(events, &expected, [20, 90, 50]);
}

/// Finish a small batch, leaving a single open lane and no queued work.
fn with_small_lane(test: impl FnOnce(&Arc<Registry>, &Arc<Router>, u64, &Receiver<Outgoing>)) {
    let registry = Registry::new(LivenessConfig::default());
    let (_, mut small) = insert_batch_worker(&registry, Some("small"), (10_000, 4));
    let router = Router::build(
        Some(Arc::clone(&registry)),
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(SystemThreads),
    );
    let (conn, events) = router.open_session();
    let warmup = batch(41, item(70));
    let expected = warmup.request.clone();
    router.submit(conn, warmup);
    router.pass();
    answer(&mut small, &expected, [80, 10, 30]);
    expect_picture(&events, &expected, [80, 10, 30]);
    assert!(has_lane(&router, &worker("small")));
    assert_eq!(queued(&router), 0);

    test(&registry, &router, conn, &events);
    router.stop();
    assert!(events.try_recv().is_err(), "late viewer event");
}

#[test]
fn a_new_large_worker_serves_a_picture_submitted_before_the_next_pass() {
    with_small_lane(|registry, router, conn, events| {
        let (_, mut big) = insert_batch_worker(registry, Some("big"), (100_000, 4));
        router.submit(conn, large_batch());
        assert!(events.try_recv().is_err(), "premature size refusal");
        assert_eq!(queued(router), 1);
        assert!(!has_lane(router, &worker("big")));

        router.pass();
        assert!(has_lane(router, &worker("big")));
        assert_eq!(queued(router), 0);
        finish_large(&mut big, events);
    });
}

#[test]
fn only_a_small_worker_refuses_a_picture_after_the_capacity_check() {
    with_small_lane(|_, router, conn, events| {
        router.submit(conn, large_batch());
        assert_eq!(queued(router), 1);
        assert!(events.try_recv().is_err());

        router.pass();
        assert_eq!(queued(router), 0);
        expect_size_refusal(events);
    });
}

fn expect_size_refusal(events: &Receiver<Outgoing>) {
    let (event, payload) = events.try_recv().expect("definitive refusal on this pass");
    let StreamEvent::BatchItemFailed(failed) = event else {
        panic!("expected a size refusal, got {event:?}");
    };
    assert_eq!((failed.request_id, failed.item_id), (42, 71));
    assert!(payload.is_none());
    assert!(
        failed
            .reason
            .contains("200x100 picture (20000 pixels) is larger than any"),
        "{}",
        failed.reason
    );
    expect_done(events, 42);
}

#[test]
fn a_busy_small_worker_sets_the_size_limit_even_without_an_open_lane() {
    let registry = Registry::new(LivenessConfig::default());
    let (_, _ineligible) = insert_batch_worker(&registry, Some("big"), (100_000, 0));
    let router = Router::build(
        Some(Arc::clone(&registry)),
        None,
        Arc::new(LoadBook::default()),
        timeouts(),
        Arc::new(SystemThreads),
    );
    let (conn, events) = router.open_session();
    router.submit(conn, large_batch());
    router.pass();
    assert_eq!(queued(&router), 1, "no batch worker, so the grace applies");
    assert!(events.try_recv().is_err());

    let (_, _small) = insert_batch_worker(&registry, Some("small"), (10_000, 4));
    let _busy = Registry::checkout(&registry, |info| worker("small").is_worker(info))
        .expect("take the only eligible connection");
    router.pass();
    assert!(!has_lane(&router, &worker("small")));
    assert!(!has_lane(&router, &worker("big")));
    assert_eq!(queued(&router), 0);
    expect_size_refusal(&events);
    router.stop();
    assert!(events.try_recv().is_err(), "late viewer event");
}
