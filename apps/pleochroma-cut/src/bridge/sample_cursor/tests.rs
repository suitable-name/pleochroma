//! Tests for [`LiveEpoch`], and helpers other `bridge` tests reuse. `SampleCursor`'s own
//! tests live in `pleochroma-dispatch`.

use super::*;
use glam::Vec3;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::{
    client::Accumulator,
    messages::{
        DisplayEncoding, DisplayFrameHeader, FrameHeader, LostLight, PreviewHeader, StreamEvent,
    },
    radiance,
};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Asserts `sorted` (sorted by start) tiles `[start, end)` exactly: adjacent, non-empty,
/// no overlap, no gap, and every index seen exactly once.
pub(in crate::bridge) fn assert_partition(sorted: &[(u32, u32)], start: u32, end: u32) {
    let mut pos = start;
    for (s, c) in sorted {
        assert_eq!(*s, pos, "gap or overlap at {s} (expected {pos})");
        assert!(*c > 0, "a claimed range must never be empty");
        pos += *c;
    }
    assert_eq!(
        pos, end,
        "the ranges must cover the whole budget exactly once"
    );
    let mut seen = HashSet::new();
    for (s, c) in sorted {
        for idx in *s..(*s + *c) {
            assert!(seen.insert(idx), "sample index {idx} was claimed twice");
        }
    }
}

// ---- LiveEpoch ----------------------------------------------------------------------

/// Applies one synthetic FRAME delta of `value` per pixel covering `[first, first +
/// samples)` to `acc` (as the connection thread would).
pub(in crate::bridge) fn apply_frame(
    acc: &Mutex<Accumulator>,
    request_id: u32,
    first: u32,
    samples: u32,
    value: f32,
) {
    let mut acc = acc.lock().unwrap();
    let (w, h) = acc.dimensions();
    let buf = vec![Vec3::splat(value); (w * h) as usize];
    let bytes = radiance::encode(&buf);
    let header = FrameHeader::for_payload_sized(request_id, first, samples, (w, h), &bytes);
    acc.apply(&StreamEvent::Frame(header), Some(&bytes))
        .expect("well-formed frame");
}

#[test]
fn a_live_epoch_merges_finished_chunks_and_counts_the_in_flight_one() {
    let epoch = LiveEpoch::new(2, 1, 64);
    let range = epoch.claim_remote(8).unwrap();
    let (start, count) = (range.first_sample(), range.samples());
    let chunk = Arc::new(Mutex::new(Accumulator::new(2, 1)));
    chunk
        .lock()
        .unwrap()
        .begin_request_for_range(1, start, count);
    epoch.begin_chunk(range, Arc::clone(&chunk));

    apply_frame(&chunk, 1, start, 3, 1.0);
    assert_eq!(epoch.remote_done(), 3, "in-flight progress counts");
    let (buf, n) = epoch.remote_snapshot();
    assert_eq!(n, 3);
    assert_eq!(buf, vec![Vec3::ONE; 2]);

    apply_frame(&chunk, 1, start + 3, 5, 2.0);
    let end = epoch.finish_chunk().unwrap();
    assert_eq!(end, ChunkEnd { range, done: 8 });
    assert!(end.is_complete());
    assert_eq!(end.remainder(), range.after_prefix(8));
    assert!(end.remainder().is_empty());
    assert_eq!(end.remainder().first_sample(), start + 8);
    assert_eq!(epoch.remote_done(), 8);
    let mut dst = vec![Vec3::splat(10.0); 2];
    assert_eq!(epoch.add_remote_into(&mut dst), 8);
    assert_eq!(dst, vec![Vec3::splat(13.0); 2]);
}

#[test]
fn a_failed_chunk_merges_only_its_prefix_and_reports_the_remainder() {
    let epoch = LiveEpoch::new(1, 1, 64);
    let range = epoch.claim_remote(10).unwrap();
    let (start, count) = (range.first_sample(), range.samples());
    let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    chunk
        .lock()
        .unwrap()
        .begin_request_for_range(9, start, count);
    epoch.begin_chunk(range, Arc::clone(&chunk));
    apply_frame(&chunk, 9, start, 4, 1.0);
    let end = epoch.finish_chunk().unwrap();
    assert_eq!(end.done, 4);
    assert!(!end.is_complete());
    let tail = end.remainder();
    assert_eq!((tail.first_sample(), tail.samples()), (start + 4, 6));
    assert_eq!(epoch.remote_done(), 4);
}

#[test]
fn an_abandoned_chunk_contributes_nothing() {
    let epoch = LiveEpoch::new(1, 1, 64);
    let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    chunk.lock().unwrap().begin_request_for_range(2, 0, 8);
    epoch.begin_chunk(SampleRange::new(0, 8).unwrap(), Arc::clone(&chunk));
    apply_frame(&chunk, 2, 0, 5, 1.0);
    assert_eq!(epoch.abandon_chunk(), SampleRange::new(0, 8));
    assert_eq!(epoch.remote_done(), 0);
    assert_eq!(epoch.remote_snapshot(), (vec![Vec3::ZERO], 0));
    assert!(epoch.finish_chunk().is_none());

    // The abandoned chunk is not merged late, and lent its decoder.
    epoch.merge_chunk(&chunk);
    assert_eq!(epoch.remote_snapshot(), (vec![Vec3::ZERO], 0));
    assert!(epoch.take_lent().is_some());

    let next = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    next.lock().unwrap().begin_request_for_range(3, 0, 8);
    epoch.begin_chunk(SampleRange::new(0, 8).unwrap(), Arc::clone(&next));
    apply_frame(&next, 3, 0, 4, 1.0);
    epoch.merge_chunk(&chunk);
    assert_eq!(epoch.remote_done(), 4, "another chunk's end changes nothing");
    assert!(epoch.has_chunk_in_flight());
    assert!(epoch.sum_is_empty());

    let held = next.lock().unwrap();
    assert_eq!(
        epoch.abandon_chunk(),
        SampleRange::new(0, 8),
        "it does not wait for the accumulator"
    );
    drop(held);
    assert!(epoch.take_lent().is_none(), "the busy decoder is left behind");
}

#[test]
fn the_count_is_read_while_a_pass_holds_the_sums_and_the_chunk() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    chunk.lock().unwrap().begin_request_for_range(1, 0, 8);
    epoch.begin_chunk(SampleRange::new(0, 8).unwrap(), Arc::clone(&chunk));
    apply_frame(&chunk, 1, 0, 3, 1.0);

    let (send, receive) = std::sync::mpsc::channel();
    let (answer, other_thread) = epoch.while_sums_are_held(|| {
        let held = chunk.lock().unwrap();
        let asked = Arc::clone(&epoch);
        let other_thread = std::thread::spawn(move || {
            let answer = (
                asked.remote_done(),
                asked.has_chunk_in_flight(),
                asked.take_lent().is_none(),
            );
            let _ = send.send(answer);
        });
        let answer = receive.recv_timeout(Duration::from_secs(30));
        drop(held);
        (answer, other_thread)
    });
    other_thread.join().expect("the asking thread");
    assert_eq!(answer, Ok((3, true, true)));
}

#[test]
fn a_merged_chunk_is_taken_note_of_without_the_sums() {
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let range = epoch.claim_remote(8).unwrap();
    let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    chunk
        .lock()
        .unwrap()
        .begin_request_for_range(1, range.first_sample(), range.samples());
    epoch.begin_chunk(range, Arc::clone(&chunk));
    apply_frame(&chunk, 1, range.first_sample(), 5, 1.0);

    assert_eq!(epoch.remote_done(), 5);
    epoch.merge_chunk(&chunk);
    assert_eq!(epoch.remote_done(), 5);
    assert!(epoch.has_chunk_in_flight());

    let (send, receive) = std::sync::mpsc::channel();
    let (answer, other_thread) = epoch.while_sums_are_held(|| {
        let asked = Arc::clone(&epoch);
        let other_thread = std::thread::spawn(move || {
            let _ = send.send(asked.finish_chunk());
        });
        (receive.recv_timeout(Duration::from_secs(30)), other_thread)
    });
    other_thread.join().expect("the thread that takes note");
    assert_eq!(answer, Ok(Some(ChunkEnd { range, done: 5 })));
    assert_eq!(epoch.remote_done(), 5);
    assert!(!epoch.has_chunk_in_flight());
    assert_eq!(epoch.finish_chunk(), None);
    assert!(epoch.take_lent().is_some());
}

#[test]
fn the_first_chunk_becomes_the_sum_without_a_copy() {
    let epoch = LiveEpoch::new(2, 1, 64);
    let merge = |request_id, value| {
        let range = epoch.claim_remote(8).unwrap();
        let chunk = Arc::new(Mutex::new(Accumulator::new(2, 1)));
        chunk.lock().unwrap().begin_request_for_range(
            request_id,
            range.first_sample(),
            range.samples(),
        );
        epoch.begin_chunk(range, Arc::clone(&chunk));
        apply_frame(&chunk, request_id, range.first_sample(), 8, value);
        let buffer = chunk.lock().unwrap().buffer().as_ptr();
        epoch.merge_chunk(&chunk);
        epoch.finish_chunk().unwrap();
        (chunk, buffer)
    };
    let (first, buffer) = merge(1, 1.0);
    assert_eq!(epoch.sum_address(), buffer);
    merge(2, 2.0);
    assert_eq!(epoch.sum_address(), buffer);
    assert_eq!(epoch.remote_snapshot(), (vec![Vec3::splat(3.0); 2], 16));
    assert_eq!(first.lock().unwrap().buffer(), [] as [Vec3; 0]);
}

/// A final-picture chunk sums nothing, and its preview's loss counts only with a display frame
/// on screen.
#[test]
fn a_chunk_of_pictures_only_tells_its_lost_light() {
    for with_display_frame in [true, false] {
        let epoch = LiveEpoch::new(1, 1, 64);
        let range = epoch.claim_remote(8).unwrap();
        let mut acc = Accumulator::new(1, 1);
        acc.begin_request(1);
        let bytes = radiance::encode(&[Vec3::ONE]);
        let preview = PreviewHeader::for_payload(1, 1, 1, 4, &bytes).with_lost(LostLight {
            solves: 2,
            pixels: 1,
        });
        acc.apply(&StreamEvent::Preview(preview), Some(&bytes))
            .expect("the preview applies");
        if with_display_frame {
            let png =
                pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, 1, 1, &[5_u8; 4])
                    .expect("encodes");
            let header = DisplayFrameHeader {
                request_id: 1,
                samples_done: 4,
                width: 1,
                height: 1,
                encoding: DisplayEncoding::Png,
                payload_len: u32::try_from(png.len()).expect("a test PNG fits u32"),
                lost: LostLight::NONE,
            };
            acc.apply(&StreamEvent::DisplayFrame(header), Some(&png))
                .expect("the display frame applies");
        }
        let chunk = Arc::new(Mutex::new(acc));
        epoch.begin_chunk(range, Arc::clone(&chunk));
        epoch.merge_chunk(&chunk);
        assert_eq!(epoch.finish_chunk().unwrap().done, 0);
        assert_eq!(epoch.remote_done(), 0);
        assert_eq!(epoch.remote_lost_light(), with_display_frame);
        assert_eq!(epoch.remote_snapshot().1, 0);
    }
}

/// Fails when a remote chunk's loss is not told while it is in flight or after it was
/// merged, or is kept for an abandoned chunk; a clean chunk tells none.
#[test]
fn a_remote_chunk_that_lost_light_is_told_until_the_epoch_ends() {
    let lossy_frame = |acc: &Mutex<Accumulator>, first| {
        let bytes = radiance::encode(&[Vec3::ONE]);
        let header = FrameHeader::for_payload_sized(1, first, 4, (1, 1), &bytes).with_lost(
            pleochroma_net::messages::LostLight {
                solves: 2,
                pixels: 1,
            },
        );
        acc.lock()
            .unwrap()
            .apply(&StreamEvent::Frame(header), Some(&bytes))
            .expect("a loss that fits the picture");
    };
    let chunk = |epoch: &LiveEpoch| {
        let range = epoch.claim_remote(8).unwrap();
        let acc = Arc::new(Mutex::new(Accumulator::new(1, 1)));
        acc.lock()
            .unwrap()
            .begin_request_for_range(1, range.first_sample(), range.samples());
        epoch.begin_chunk(range, Arc::clone(&acc));
        (acc, range.first_sample())
    };

    let epoch = LiveEpoch::new(1, 1, 64);
    let (clean, first) = chunk(&epoch);
    apply_frame(&clean, 1, first, 4, 1.0);
    assert!(!epoch.remote_lost_light(), "a clean chunk tells none");
    epoch.finish_chunk().unwrap();
    assert!(!epoch.remote_lost_light());

    let (lossy, first) = chunk(&epoch);
    lossy_frame(&lossy, first);
    assert!(epoch.remote_lost_light(), "in flight");
    epoch.finish_chunk().unwrap();
    let (clean, first) = chunk(&epoch);
    apply_frame(&clean, 1, first, 4, 1.0);
    assert!(
        epoch.remote_lost_light(),
        "the merged samples are still on screen"
    );

    let other = LiveEpoch::new(1, 1, 64);
    let (dropped, first) = chunk(&other);
    lossy_frame(&dropped, first);
    assert_eq!(other.abandon_chunk(), SampleRange::new(first, 8));
    assert!(!other.remote_lost_light(), "nothing of it is shown");
}

#[test]
fn add_remote_into_refuses_a_mismatched_buffer_rather_than_miscounting() {
    let epoch = LiveEpoch::new(2, 2, 16);
    let mut wrong = vec![Vec3::ZERO; 3];
    assert_eq!(epoch.add_remote_into(&mut wrong), 0);
}
