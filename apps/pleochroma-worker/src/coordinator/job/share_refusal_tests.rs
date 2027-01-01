//! The viewer's share through [`finish_complete`] on a scripted connection: the
//! merger decides first, and the viewer is shown the share as a `FRAME` only when the merger
//! took it. A share the merger refuses ends the request with the internal error and shows the
//! viewer nothing of it.

use super::{
    acquire::job_lanes,
    finish::finish_complete,
    limits::Admission,
    producer::{RunState, union_range},
    stream_tests::{Wire, events},
    waiting_tests::job_over,
};
use crate::{
    coordinator::{LivenessConfig, Registry},
    stream_emit::{ContributionSlot, Output, StreamOutcome, StreamSpec, run_stream_with},
};
use glam::Vec3;
use pleochroma_dispatch::{CancelToken, Merger, SampleRange};
use pleochroma_net::{
    messages::{
        ClientMessage, PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent,
        TransferMode, error_codes, read_message, write_contribution_message,
    },
    radiance::PayloadEncoder,
};
use std::{io::Cursor, sync::Arc, time::Duration};

/// A `Read + TimeoutRead` double over an in-memory buffer.
struct Upload(Cursor<Vec<u8>>);

impl std::io::Read for Upload {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl crate::stream_emit::TimeoutRead for Upload {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// A slot for `reserved` that already holds a valid upload of a `width x height` picture, so
/// what the merger does with it is the only thing left to decide.
fn filled_slot(reserved: SampleRange, (width, height): (u32, u32)) -> ContributionSlot {
    let slot = ContributionSlot::new(reserved, width, height);
    let sum = vec![Vec3::splat(3.0); width as usize * height as usize];
    let mut wire = Vec::new();
    write_contribution_message(
        &mut wire,
        1,
        (reserved.first_sample(), reserved.samples()),
        width,
        height,
        &sum,
        &mut PayloadEncoder::new(PayloadEncoding::Raw),
    )
    .expect("the upload is written");
    let mut cursor = Cursor::new(wire);
    let ClientMessage::Contribution(header) =
        read_message::<_, ClientMessage>(&mut cursor).expect("the header is read")
    else {
        panic!("a contribution header comes first");
    };
    slot.receive(
        &mut Upload(cursor),
        &header,
        1,
        &mut crate::stream_emit::TimeoutCache::new(),
    )
    .expect("the upload is taken");
    slot
}

/// Runs [`finish_complete`] for a job whose server share `[0, 4)` is merged already and
/// whose viewer share `[4, 6)` sits in a slot built for `slot_size` pixels; the merger is
/// built for the scene's own size. What the viewer's connection saw, and how it ended.
fn finish_with_share(slot_size: (u32, u32)) -> (StreamOutcome, Vec<StreamEvent>) {
    let registry = Registry::new(LivenessConfig::default());
    let mut job = job_over(&registry);
    let reserved = SampleRange::new(4, 2).expect("a valid range");
    job.contribution = Some(Arc::new(filled_slot(reserved, slot_size)));
    let image = job.scene.width as usize * job.scene.height as usize;
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 1,
        scene: job.scene.clone(),
        first_sample: 0,
        samples: 6,
        stream: StreamConfig {
            transfer_mode: TransferMode::LiveProgressive,
            cadence_ms: 100,
            preview: None,
        },
    };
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
    let (mut wire, _hang_up) = Wire::new(None);
    let (outcome, _next) = run_stream_with(&mut wire, &spec, move |sink| {
        let shared = job_lanes(&job);
        let merger = Merger::new(
            image,
            union_range(job.range, Some(reserved)).expect("the shares join"),
        );
        merger
            .add(0, 4, vec![Vec3::splat(2.0); image])
            .expect("the server's share merges");
        let stop = CancelToken::new();
        let state = RunState {
            shared: &shared,
            stop: &stop,
        };
        finish_complete(&job, sink, merger, (Admission::default(), &state));
    })
    .expect("the stream ends cleanly");
    (outcome, events(&wire.written))
}

/// A share the merger takes is shown to the viewer as a `FRAME`
/// (the control: this harness does show a share that joined), and a share the merger
/// refuses (a picture one column wider than the merger's) fails the request with the
/// internal error and shows the viewer neither a `FRAME` nor a `DONE`. A finish that forwarded
/// the share before the merger decided would show it here.
#[test]
fn a_viewer_share_the_merger_refuses_is_never_shown_and_fails_the_request() {
    let scene = crate::test_support::tiny_scene();
    let (width, height) = (scene.width, scene.height);

    let (_, accepted) = finish_with_share((width, height));
    assert!(
        accepted
            .iter()
            .any(|event| matches!(event, StreamEvent::Frame(_))),
        "the share that joined is shown: {accepted:?}"
    );

    let (outcome, written) = finish_with_share((width + 1, height));
    let StreamOutcome::Failed(error) = outcome else {
        panic!("a share the merger refuses fails the request: {outcome:?}");
    };
    assert_eq!(error.code, error_codes::TRACE_PANIC);
    assert_eq!(error.message, "internal error while merging this request");
    assert!(
        !written
            .iter()
            .any(|event| matches!(event, StreamEvent::Frame(_) | StreamEvent::Done(_))),
        "nothing of the refused share reached the viewer: {written:?}"
    );
}
