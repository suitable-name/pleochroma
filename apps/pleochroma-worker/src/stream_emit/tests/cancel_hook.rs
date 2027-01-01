//! The producer's cancel hook (`ProducerSink::on_cancel`) and `ProducerOutcome::Replaced`,
//! end to end through [`run_stream_with`].

use super::{
    fixtures::{decode_events, render_request_with_preview, tiny_scene},
    stall::QuietWire,
};
use crate::stream_emit::{
    Output, ProducerOutcome, ProducerSink, StreamOutcome, StreamSpec, run_stream_with,
};
use pleochroma_net::messages::{PayloadEncoding, StreamEvent};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

/// How long a test waits for something that must happen.
const LONG: Duration = Duration::from_secs(20);

fn spec(request: &pleochroma_net::messages::RenderRequest) -> StreamSpec<'_> {
    StreamSpec {
        request,
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        output: Output::Radiance,
        contribution: None,
        stall_timeout: None,
        final_total_supplied: false,
        final_encoder: None,
    }
}

/// The emitter calls the hook the producer registered when it raises the cancel flag,
/// so a producer that sleeps on something of its own wakes without polling. The producer here
/// sleeps on a channel only the hook feeds, with a limit far above any recheck: it ends
/// because the hook fired, and the flag was already up when it did (the order that matters,
/// so the woken producer reads the flag as raised).
#[test]
fn the_emitter_calls_the_producers_cancel_hook_after_it_raises_the_flag() {
    let request = render_request_with_preview(tiny_scene());
    // The peer hangs up after a few polls: that is the cancel.
    let mut wire = QuietWire::new(3);
    let (report, reported) = mpsc::channel::<(bool, bool)>();
    let (outcome, _next) =
        run_stream_with(&mut wire, &spec(&request), move |sink: ProducerSink| {
            let (fire, fired) = mpsc::channel::<()>();
            sink.on_cancel(move || {
                let _ = fire.send(());
            });
            let woken = fired.recv_timeout(LONG).is_ok();
            let flag_was_up = sink.is_cancelled();
            let _ = report.send((woken, flag_was_up));
            sink.finish(ProducerOutcome::Cancelled);
        })
        .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    assert_eq!(
        reported.recv_timeout(LONG).expect("the producer reported"),
        (true, true),
        "woken by the hook, with the flag already raised"
    );
}

/// A hook registered after the flag is up is called at once (nothing is lost between the
/// producer's last look at the flag and its registration).
#[test]
fn a_hook_registered_after_the_cancel_is_called_at_once() {
    let request = render_request_with_preview(tiny_scene());
    let mut wire = QuietWire::new(3);
    let late = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&late);
    let (outcome, _next) =
        run_stream_with(&mut wire, &spec(&request), move |sink: ProducerSink| {
            while !sink.is_cancelled() {
                std::thread::yield_now();
            }
            let flag = Arc::clone(&seen);
            sink.on_cancel(move || flag.store(true, Ordering::SeqCst));
            sink.finish(ProducerOutcome::Cancelled);
        })
        .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(late.load(Ordering::SeqCst));
}

/// A request the coordinator ended itself (`Replaced`) is answered exactly like a
/// viewer `CANCEL`: one `DONE { cancelled: true }`, no `ERROR`, no `FRAME`. The peer never
/// cancels and never hangs up here.
#[test]
fn a_replaced_request_is_answered_like_a_cancelled_one() {
    let request = render_request_with_preview(tiny_scene());
    let mut wire = QuietWire::new(u32::MAX);
    let (outcome, next) = run_stream_with(&mut wire, &spec(&request), |sink: ProducerSink| {
        sink.finish(ProducerOutcome::Replaced);
    })
    .expect("the stream ends cleanly");
    assert_eq!(outcome, StreamOutcome::Completed);
    assert!(next.is_none());
    let events = decode_events(&wire.written);
    let dones: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            StreamEvent::Done(done) => Some(done.cancelled),
            _ => None,
        })
        .collect();
    assert_eq!(dones, vec![true], "one cancelled DONE: {events:?}");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, StreamEvent::Error(_) | StreamEvent::Frame(_))),
        "no error and no frame: {events:?}"
    );
}
