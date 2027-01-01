//! Every kind of final output (`FINAL_IMAGE`, the final `FRAME` of `FinalOnly` and of
//! `LiveProgressive`, the final `DISPLAY_FRAME`) is converted first and written only after the
//! emitter has asked once whether the request ended meanwhile (`emit_final`'s `ended`). A request
//! that ended gets nothing written, not even a `DONE`.

use super::fixtures::{
    decode_events, shared_state, shared_state_with_pending_frame, stream_config_with_preview_at,
    tiny_scene,
};
use crate::stream_emit::{
    FinalEncoder, Output, StreamOutcome, StreamSpec, Tonemap,
    emitter::{EmitterAccum, emit_final},
};
use glam::Vec3;
use pleochroma::color::ColorSpace;
use pleochroma_net::messages::{
    PayloadEncoding, RenderRequest, RequestIntent, StreamEvent, TransferMode,
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::Instant,
};

/// The program's conversion that counts how often the emitter reports one as done.
#[derive(Debug, Default)]
struct Counting {
    converted: AtomicU32,
}

impl FinalEncoder for Counting {
    fn rgba8(
        &self,
        size: (u32, u32),
        samples: u32,
        sum: &[Vec3],
        color_space: ColorSpace,
    ) -> Vec<u8> {
        Tonemap.rgba8(size, samples, sum, color_space)
    }

    fn converted(&self) {
        self.converted.fetch_add(1, Ordering::SeqCst);
    }
}

/// What `emit_final` did for a request of `mode` ending in `output`, when `ended` answered the
/// question it is asked: its outcome, what it wrote and how often it reported a conversion.
fn finish(
    mode: TransferMode,
    output: Output,
    ended: bool,
) -> (StreamOutcome, Vec<StreamEvent>, u32) {
    let mut stream = stream_config_with_preview_at(mode, 2, 2);
    stream.preview = None;
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 12,
        stream,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 8,
    };
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let counting = Counting::default();
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: Some(&counting),
    };
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        8,
        &vec![Vec3::ONE; pixels],
    )));
    let mut emitter = EmitterAccum::new(pixels);
    let mut out = Vec::new();
    let mut asked = 0;
    let mut emission_count = 1;
    let outcome = emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |wire| {
            assert_eq!(counting.converted.load(Ordering::SeqCst), 1);
            if mode != TransferMode::DisplayOnly {
                assert!(wire.is_empty(), "the gate precedes every final write");
            }
            asked += 1;
            Ok(ended)
        },
    )
    .unwrap();
    assert_eq!(asked, 1, "the question is asked once");
    if mode != TransferMode::DisplayOnly {
        assert_eq!(emission_count, if ended { 1 } else { 2 });
    }
    (
        outcome,
        decode_events(&out),
        counting.converted.load(Ordering::SeqCst),
    )
}

/// Checks `mode`/`output` both ways: with a request that ended nothing is written; with one that
/// did not, the picture (`is_picture`) and the `DONE` are.
fn check(mode: TransferMode, output: Output, is_picture: fn(&StreamEvent) -> bool) {
    let (outcome, events, converted) = finish(mode, output, true);
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(events.is_empty(), "nothing is written: {events:?}");
    assert_eq!(converted, 1);

    let (outcome, events, converted) = finish(mode, output, false);
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(events.iter().any(is_picture), "{events:?}");
    assert!(
        matches!(events.last(), Some(StreamEvent::Done(_))),
        "{events:?}"
    );
    assert_eq!(converted, 1);
}

/// Fails when `emitter/final_image.rs::emit_final_image` stops asking `gate.may_write` between
/// the conversion and the write.
#[test]
fn a_final_image_of_an_ended_request_is_not_written() {
    check(
        TransferMode::FinalOnly,
        Output::FinalImage(ColorSpace::Srgb),
        |e| matches!(e, StreamEvent::FinalImage(_)),
    );
}

/// The final whole-request frame observes the same gate as the last live delta.
#[test]
fn a_final_only_frame_of_an_ended_request_is_not_written() {
    check(TransferMode::FinalOnly, Output::Radiance, |e| {
        matches!(e, StreamEvent::Frame(_))
    });
}

/// The final live delta observes the same gate as the whole-request frame.
#[test]
fn a_live_progressive_last_frame_of_an_ended_request_is_not_written() {
    check(TransferMode::LiveProgressive, Output::Radiance, |e| {
        matches!(e, StreamEvent::Frame(_))
    });
}

/// Fails when `emit.rs::emit_final_display` stops asking `gate.may_write` after the denoise.
#[test]
fn a_display_only_frame_of_an_ended_request_is_not_written() {
    check(TransferMode::DisplayOnly, Output::Radiance, |e| {
        matches!(e, StreamEvent::DisplayFrame(_))
    });
}

/// A `LiveProgressive` request with nothing left un-sent writes no final payload, and is asked
/// all the same before its `DONE`: it ends without one when the request ended.
///
/// Fails when `emit_final` stops asking `gate.may_write` before `write_done`.
#[test]
fn a_request_with_no_final_payload_that_ended_gets_no_done() {
    let mut stream = stream_config_with_preview_at(TransferMode::LiveProgressive, 2, 2);
    stream.preview = None;
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 12,
        stream,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 8,
    };
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let spec = StreamSpec {
        request: &request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    };
    // Samples are done but no delta is pending.
    let state = Arc::new(Mutex::new(shared_state(pixels, 8)));
    let mut emitter = EmitterAccum::new(pixels);
    let mut out = Vec::new();

    let outcome = emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut 0),
        &mut |_| Ok(true),
    )
    .unwrap();

    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(out.is_empty(), "{:?}", decode_events(&out));
}
