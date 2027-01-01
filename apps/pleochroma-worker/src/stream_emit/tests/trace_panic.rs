//! A producer that panics ends its request as `TracePanicked`, never as a completed one and never
//! with a `DONE`, and the emitter that observed it returns normally (so a connection keeps
//! serving).

use super::{
    fixtures::{decode_events, render_request_with_preview, tiny_scene},
    stall::QuietWire,
};
use crate::stream_emit::{Output, ProducerSink, StreamOutcome, StreamSpec, run_stream_with};
use pleochroma_net::messages::{PayloadEncoding, StreamEvent};

/// The producer closure panics before it adds or finishes anything: the sink it owned is dropped
/// by the unwind, which marks the request panicked. Fails when a dropped sink stops being read as
/// a panic (the request would then hang or end as `Completed`).
#[test]
fn a_panicking_producer_ends_the_request_as_trace_panicked_without_a_done() {
    let request = render_request_with_preview(tiny_scene());
    let mut wire = QuietWire::new(u32::MAX);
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

    let (outcome, next) = run_stream_with(&mut wire, &spec, |sink: ProducerSink| {
        let _owned = sink;
        panic!("scripted failure of the producer");
    })
    .expect("the emitter returns normally after a panicked producer");

    assert_eq!(outcome, StreamOutcome::TracePanicked);
    assert!(next.is_none());
    let events = decode_events(&wire.written);
    assert!(
        !events.iter().any(|e| matches!(e, StreamEvent::Done(_))),
        "a panicked request sends no DONE: {events:?}"
    );
}
