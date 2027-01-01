//! Tests for [`emit_final`] and the emission count of [`emit_tick`]: the last picture a client
//! gets, the `FINAL_IMAGE` refusal, and what counts as one emission.

use super::fixtures::{
    decode_events, decode_payload, shared_state, shared_state_with_pending_frame,
    stream_config_with_preview_at, tiny_scene,
};
use crate::stream_emit::{
    Output, StreamOutcome, StreamSpec,
    emitter::{EmitterAccum, emit_final, emit_tick, reads_running_total},
};
use glam::Vec3;
use pleochroma_net::messages::{
    ErrorMsg, PayloadEncoding, RenderRequest, RequestIntent, StreamEvent, TransferMode,
    adaptive::PeerLink, error_codes,
};
use std::{
    sync::{Arc, Mutex},
    time::Instant,
};

fn spec(request: &RenderRequest, output: Output) -> StreamSpec<'_> {
    StreamSpec {
        request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    }
}

fn supplied_spec(request: &RenderRequest, output: Output) -> StreamSpec<'_> {
    StreamSpec {
        final_total_supplied: true,
        ..spec(request, output)
    }
}

fn request(samples: u32, mode: TransferMode, preview: (u32, u32)) -> RenderRequest {
    let scene = tiny_scene();
    RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 12,
        stream: stream_config_with_preview_at(mode, preview.0, preview.1),
        scene,
        first_sample: 0,
        samples,
    }
}

/// One cadence tick is one emission, however many events it writes: a tick that carries a `FRAME`
/// delta and a `PROGRESS` counts once, so `effective_cadence_ms` stays the tick interval.
#[test]
fn a_tick_with_a_frame_counts_as_one_emission() {
    let request = request(8, TransferMode::LiveProgressive, (2, 2));
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        4,
        &vec![Vec3::ONE; pixels],
    )));
    let mut emitter = EmitterAccum::new(pixels);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_tick(
        &mut out,
        &request,
        &state,
        &mut emitter,
        &mut emission_count,
    )
    .unwrap();

    let events = decode_events(&out);
    assert!(events.iter().any(|e| matches!(e, StreamEvent::Frame(_))));
    assert_eq!(emission_count, 1, "{events:?}");
}

/// Under `LiveProgressive` the client rebuilds the full-scale picture from the `FRAME` deltas it
/// has, on a tick with a delta or without one: a full-scale `PREVIEW` is never sent.
#[test]
fn a_full_scale_preview_is_skipped_on_a_live_tick_without_a_delta() {
    let scene = tiny_scene();
    let request = request(
        8,
        TransferMode::LiveProgressive,
        (scene.width, scene.height),
    );
    let pixels = request.scene.width as usize * request.scene.height as usize;
    // Samples have landed, but nothing is pending this tick.
    let state = Arc::new(Mutex::new(shared_state(pixels, 4)));
    let mut emitter = EmitterAccum::from_running_total(vec![Vec3::ONE; pixels]);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_tick(
        &mut out,
        &request,
        &state,
        &mut emitter,
        &mut emission_count,
    )
    .unwrap();

    let events = decode_events(&out);
    assert!(
        !events.iter().any(|e| matches!(e, StreamEvent::Preview(_))),
        "{events:?}"
    );
    // Validation still accepts the configuration; the emitter skips the preview itself.
    let mut stream = request.stream;
    assert!(crate::validate::validate_stream_config(&mut stream, &request.scene).is_ok());
}

/// The final preview shows the finished state whenever the last one sent does not, even when the
/// samples since then are below the one-percent step a cadence tick needs.
#[test]
fn the_final_preview_is_sent_when_the_last_one_is_stale() {
    let request = request(1000, TransferMode::FinalOnly, (2, 2));
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        8,
        &vec![Vec3::ONE; pixels],
    )));
    // A preview of 4 samples went out; 8 are done; the step is 10.
    let mut emitter = EmitterAccum::new(pixels);
    emitter.record_preview_sent(4);
    let mut emission_count = 0;
    let mut out = Vec::new();

    let outcome = emit_final(
        &mut out,
        &spec(&request, Output::Radiance),
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    assert_eq!(outcome, StreamOutcome::Completed);
    let events = decode_events(&out);
    let previews: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Preview(header) => Some(header.samples_done),
            _ => None,
        })
        .collect();
    assert_eq!(previews, vec![8], "{events:?}");
}

/// The producer's own `final_total` replaces the emitter's
/// arrival-order running total as the final `FinalOnly` picture, whatever the order its chunks
/// arrived in.
#[test]
fn the_producers_final_total_replaces_the_running_total_in_the_final_frame() {
    let request = request(8, TransferMode::FinalOnly, (2, 2));
    let (w, h) = (request.scene.width, request.scene.height);
    let pixels = w as usize * h as usize;
    let mut shared = shared_state_with_pending_frame(pixels, 8, &vec![Vec3::ONE; pixels]);
    let merged = vec![Vec3::splat(5.0); pixels];
    shared.final_total = Some(merged.clone());
    let state = Arc::new(Mutex::new(shared));
    let mut emitter = EmitterAccum::new(pixels);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_final(
        &mut out,
        &spec(&request, Output::Radiance),
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    assert_eq!(
        emitter.running_total(),
        vec![Vec3::ONE; pixels],
        "the arrival-order sum differs"
    );
    let frame = decode_payload(&out, w, h, |e| matches!(e, StreamEvent::Frame(_)));
    assert_eq!(frame, merged);
}

/// Counterpart: a last preview that already shows the finished state is not sent again.
#[test]
fn the_final_preview_is_skipped_when_the_last_one_is_current() {
    let request = request(1000, TransferMode::FinalOnly, (2, 2));
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        8,
        &vec![Vec3::ONE; pixels],
    )));
    let mut emitter = EmitterAccum::new(pixels);
    emitter.record_preview_sent(8);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_final(
        &mut out,
        &spec(&request, Output::Radiance),
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    let events = decode_events(&out);
    assert!(
        !events.iter().any(|e| matches!(e, StreamEvent::Preview(_))),
        "{events:?}"
    );
    assert!(events.iter().any(|e| matches!(e, StreamEvent::Frame(_))));
    assert!(events.iter().any(|e| matches!(e, StreamEvent::Done(_))));
}

/// Only a request something reads the running total of keeps folding into it: a live stream
/// without a preview, whose output is its own deltas, does not.
#[test]
fn only_a_request_that_reads_the_total_folds_it() {
    let live = request(8, TransferMode::LiveProgressive, (2, 2));
    let mut live_no_preview = live.clone();
    live_no_preview.stream.preview = None;
    let mut final_only_no_preview = live_no_preview.clone();
    final_only_no_preview.stream.transfer_mode = TransferMode::FinalOnly;
    let srgb = pleochroma::color::ColorSpace::Srgb;

    assert!(reads_running_total(&spec(&live, Output::Radiance)));
    assert!(!reads_running_total(&spec(
        &live_no_preview,
        Output::Radiance
    )));
    assert!(reads_running_total(&spec(
        &live_no_preview,
        Output::FinalImage(srgb)
    )));
    assert!(reads_running_total(&spec(
        &final_only_no_preview,
        Output::Radiance
    )));
}

/// An accumulator without a total holds no frame for it and folds nothing, yet still
/// swaps the delta out and reports its range (so it is sent); a keeping accumulator adds it.
#[test]
fn a_skipped_fold_still_hands_out_the_delta() {
    let pixels = 6;
    let contribution = vec![Vec3::ONE; pixels];
    for keeps_total in [false, true] {
        let state = Mutex::new(shared_state_with_pending_frame(pixels, 3, &contribution));
        let link = Arc::new(PeerLink::fixed(PayloadEncoding::Raw));
        let mut emitter = EmitterAccum::with_link(pixels, link, keeps_total);
        let (range, samples_done) = emitter.swap_and_fold(&state);
        assert_eq!(range, Some((0, 3)));
        assert_eq!(samples_done, 3);
        if keeps_total {
            assert_eq!(emitter.running_total(), vec![Vec3::ONE; pixels]);
        } else {
            assert!(emitter.running_total().is_empty(), "no frame is held");
        }
    }
}

/// The accumulator of a request is built with a running total only when something of
/// the request reads it (the full frame is 379 MiB at 8K), through the one rule
/// [`reads_running_total`].
#[test]
fn the_accumulator_of_a_request_holds_a_total_only_when_it_is_read() {
    let live = request(8, TransferMode::LiveProgressive, (2, 2));
    let mut live_no_preview = live.clone();
    live_no_preview.stream.preview = None;
    let pixels = live.scene.width as usize * live.scene.height as usize;
    let link = || Arc::new(PeerLink::fixed(PayloadEncoding::Raw));

    let unread = EmitterAccum::for_spec(&spec(&live_no_preview, Output::Radiance), link());
    assert_eq!(unread.running_total(), [] as [Vec3; 0]);

    for (request, output) in [
        (&live, Output::Radiance),
        (
            &live_no_preview,
            Output::FinalImage(pleochroma::color::ColorSpace::Srgb),
        ),
    ] {
        let read = EmitterAccum::for_spec(&spec(request, output), link());
        assert_eq!(read.running_total().len(), pixels);
    }
}

/// A `FINAL_IMAGE` that cannot be made is a stream error naming this request, with a code that
/// does not claim the tracer panicked, and nothing else is written (no `DONE`).
#[test]
fn a_final_image_that_cannot_be_encoded_is_refused_with_the_request_id() {
    // No samples: the tone mapper refuses to divide by nothing.
    let request = request(0, TransferMode::FinalOnly, (2, 2));
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let state = Arc::new(Mutex::new(shared_state(pixels, 0)));
    let mut emitter = EmitterAccum::new(pixels);
    let mut emission_count = 0;
    let mut out = Vec::new();

    let outcome = emit_final(
        &mut out,
        &spec(
            &request,
            Output::FinalImage(pleochroma::color::ColorSpace::Srgb),
        ),
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    let StreamOutcome::Failed(ErrorMsg {
        code, request_id, ..
    }) = outcome
    else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert_eq!(request_id, Some(12));
    assert_ne!(code, error_codes::TRACE_PANIC);
    assert!(out.is_empty(), "nothing is written for a refused picture");
}

/// A request without a preview, in `mode`.
fn request_without_preview(samples: u32, mode: TransferMode) -> RenderRequest {
    let mut request = request(samples, mode, (2, 2));
    request.stream.preview = None;
    request
}

/// A producer that supplies the whole sum itself (a coordinator job) leaves nothing to
/// read the emitter's running total for, in `FinalOnly` and for a `FINAL_IMAGE`; a preview and
/// every `DisplayOnly` tick still read it, and a locally traced request keeps its total.
#[test]
fn a_supplied_final_total_leaves_the_running_total_unread() {
    let srgb = pleochroma::color::ColorSpace::Srgb;
    let final_only = request_without_preview(8, TransferMode::FinalOnly);
    let display = request_without_preview(8, TransferMode::DisplayOnly);
    let previewed = request(8, TransferMode::FinalOnly, (2, 2));

    assert!(!reads_running_total(&supplied_spec(
        &final_only,
        Output::Radiance
    )));
    assert!(!reads_running_total(&supplied_spec(
        &final_only,
        Output::FinalImage(srgb)
    )));
    assert!(reads_running_total(&supplied_spec(
        &previewed,
        Output::Radiance
    )));
    assert!(reads_running_total(&supplied_spec(
        &display,
        Output::Radiance
    )));
    assert!(reads_running_total(&spec(&final_only, Output::Radiance)));

    let link = Arc::new(PeerLink::fixed(PayloadEncoding::Raw));
    let accum = EmitterAccum::for_spec(&supplied_spec(&final_only, Output::Radiance), link);
    assert!(accum.running_total().is_empty(), "no frame is held");
}

/// The final `FinalOnly` frame of a request whose producer supplied its sum is that sum,
/// built with no running total at all.
#[test]
fn the_final_frame_of_a_supplied_total_is_built_without_a_running_total() {
    let request = request_without_preview(8, TransferMode::FinalOnly);
    let (w, h) = (request.scene.width, request.scene.height);
    let pixels = w as usize * h as usize;
    let spec = supplied_spec(&request, Output::Radiance);
    let merged = vec![Vec3::splat(5.0); pixels];
    let mut shared = shared_state_with_pending_frame(pixels, 8, &vec![Vec3::ONE; pixels]);
    shared.final_total = Some(merged.clone());
    let state = Arc::new(Mutex::new(shared));
    let mut emitter =
        EmitterAccum::for_spec(&spec, Arc::new(PeerLink::fixed(PayloadEncoding::Raw)));
    let mut out = Vec::new();

    let outcome = emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut 0),
        &mut |_| Ok(false),
    )
    .unwrap();

    assert_eq!(outcome, StreamOutcome::Completed);
    assert_eq!(emitter.running_total(), [] as [Vec3; 0]);
    let frame = decode_payload(&out, w, h, |e| matches!(e, StreamEvent::Frame(_)));
    assert_eq!(frame, merged);
}

/// A producer that promised its sum and ended without it fails the request; the emitter
/// has no total to send instead, and an empty frame must never go out as the picture.
#[test]
fn a_promised_total_that_never_comes_fails_the_request() {
    let request = request_without_preview(8, TransferMode::FinalOnly);
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let spec = supplied_spec(&request, Output::Radiance);
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        8,
        &vec![Vec3::ONE; pixels],
    )));
    let mut emitter =
        EmitterAccum::for_spec(&spec, Arc::new(PeerLink::fixed(PayloadEncoding::Raw)));
    let mut out = Vec::new();

    let outcome = emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut 0),
        &mut |_| Ok(false),
    )
    .unwrap();

    let StreamOutcome::Failed(error) = outcome else {
        panic!("expected a failure, got {outcome:?}");
    };
    assert_eq!(error.code, error_codes::TRACE_PANIC);
    assert_eq!(error.request_id, Some(12));
    assert!(
        out.is_empty(),
        "no frame and no DONE: {:?}",
        decode_events(&out)
    );
}

/// The end of a stream sends the delta still owed, a final preview of the
/// finished state and `DONE`. Fails when `emit_final` drops one of them.
#[test]
fn the_end_of_a_stream_sends_the_last_delta_the_preview_and_done() {
    let request = request(5, TransferMode::LiveProgressive, (2, 2));
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let spec = spec(&request, Output::Radiance);
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        2,
        &vec![Vec3::ONE; pixels],
    )));
    let link = Arc::new(PeerLink::fixed(PayloadEncoding::Raw));
    let mut emitter = EmitterAccum::for_spec(&spec, link);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_tick(
        &mut out,
        &request,
        &state,
        &mut emitter,
        &mut emission_count,
    )
    .unwrap();
    {
        let mut guard = state.lock().unwrap();
        guard.pending_delta.add(2, 3, &vec![Vec3::ONE; pixels]);
        guard.samples_done = 5;
    }
    emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    let events = decode_events(&out);
    let (mut sent, mut preview) = (0, None);
    for event in &events {
        match event {
            StreamEvent::Frame(header) => sent += header.samples,
            StreamEvent::Preview(header) => preview = Some(header.samples_done),
            _ => {}
        }
    }
    assert_eq!(sent, request.samples, "{events:?}");
    assert_eq!(preview, Some(5), "{events:?}");
    assert!(matches!(events.last(), Some(StreamEvent::Done(_))));
}

/// Under `LiveProgressive` the samples a tick already sent and the delta `emit_final`
/// still owes add up to the request's samples, and the last `FRAME` is that remaining delta.
#[test]
fn the_live_frames_sum_to_the_requests_samples_with_the_leftover_last() {
    let request = request_without_preview(5, TransferMode::LiveProgressive);
    let pixels = request.scene.width as usize * request.scene.height as usize;
    let spec = spec(&request, Output::Radiance);
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixels,
        2,
        &vec![Vec3::ONE; pixels],
    )));
    let link = Arc::new(PeerLink::fixed(PayloadEncoding::Raw));
    let mut emitter = EmitterAccum::for_spec(&spec, link);
    let mut emission_count = 0;
    let mut out = Vec::new();

    emit_tick(
        &mut out,
        &request,
        &state,
        &mut emitter,
        &mut emission_count,
    )
    .unwrap();
    {
        // Three more samples land after that tick.
        let mut guard = state.lock().unwrap();
        guard.pending_delta.add(2, 3, &vec![Vec3::ONE; pixels]);
        guard.samples_done = 5;
    }
    let outcome = emit_final(
        &mut out,
        &spec,
        &state,
        &mut emitter,
        (Instant::now(), &mut emission_count),
        &mut |_| Ok(false),
    )
    .unwrap();

    assert_eq!(outcome, StreamOutcome::Completed);
    let events = decode_events(&out);
    let frames: Vec<(u32, u32)> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::Frame(header) => Some((header.first_sample, header.samples)),
            _ => None,
        })
        .collect();
    assert_eq!(frames, vec![(0, 2), (2, 3)], "{events:?}");
    assert_eq!(frames.iter().map(|(_, n)| n).sum::<u32>(), request.samples);
    assert!(matches!(events.last(), Some(StreamEvent::Done(_))));
}
