//! Shared test fixtures for `stream_emit`'s tests: `SharedState`/`RenderRequest`
//! builders, and the `StreamEvent` decoding helpers every topic file in this folder uses.
//! The scenes come from [`crate::test_support`].

use crate::stream_emit::{emitter::PendingDelta, tracer::SharedState};
use glam::Vec3;
use pleochroma_net::{
    SceneState,
    messages::{
        PreviewConfig, RenderRequest, StreamConfig, StreamEvent, TransferMode, read_stream_event,
    },
};

pub(super) use crate::test_support::tiny_scene;

/// Reads every `StreamEvent` `emit_tick` wrote into `out`, in order.
pub(super) fn decode_events(out: &[u8]) -> Vec<StreamEvent> {
    let mut cursor = out;
    let mut events = Vec::new();
    while !cursor.is_empty() {
        let (event, _payload) = read_stream_event(&mut cursor).expect("well-formed StreamEvent");
        events.push(event);
    }
    events
}

pub(super) fn stream_config_with_preview() -> StreamConfig {
    StreamConfig {
        transfer_mode: TransferMode::FinalOnly,
        cadence_ms: 250,
        preview: Some(PreviewConfig {
            width: 2,
            height: 2,
        }),
    }
}

pub(super) fn render_request_with_preview(scene: SceneState) -> RenderRequest {
    RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 1,
        scene,
        first_sample: 0,
        samples: 8,
        stream: stream_config_with_preview(),
    }
}

pub(super) fn shared_state(pixel_count: usize, samples_done: u32) -> SharedState {
    SharedState {
        samples_done,
        ..SharedState::new(pixel_count)
    }
}

/// Builds a `SharedState` whose `pending_delta` already has `contribution` folded in --
/// [`shared_state`] always starts empty, which can't exercise `emit_tick`'s `FRAME`-delta
/// path. Pair with a fresh `EmitterAccum::new` so `emit_tick`'s own `swap_and_fold` folds
/// `contribution` in for the first time, producing `emitter.running_total() ==
/// contribution` the same way production code does.
pub(super) fn shared_state_with_pending_frame(
    pixel_count: usize,
    samples_done: u32,
    contribution: &[Vec3],
) -> SharedState {
    let mut pending_delta = PendingDelta::new(pixel_count);
    pending_delta.add(0, samples_done, contribution);
    SharedState {
        pending_delta,
        samples_done,
        ..SharedState::new(0)
    }
}

pub(super) fn stream_config_with_preview_at(
    transfer_mode: TransferMode,
    width: u32,
    height: u32,
) -> StreamConfig {
    StreamConfig {
        transfer_mode,
        cadence_ms: 250,
        preview: Some(PreviewConfig { width, height }),
    }
}

/// Decodes the payload of the first event in `out` matching `pred`, at `width x height`.
/// Panics if no matching event is found or it carries no payload -- every caller here
/// only ever looks for `Frame`/`Preview`, both of which always do.
pub(super) fn decode_payload(
    out: &[u8],
    width: u32,
    height: u32,
    pred: impl Fn(&StreamEvent) -> bool,
) -> Vec<Vec3> {
    let mut cursor = out;
    while !cursor.is_empty() {
        let (event, payload) = read_stream_event(&mut cursor).expect("well-formed StreamEvent");
        if pred(&event) {
            let bytes = payload.expect("FRAME/PREVIEW must carry a payload");
            return pleochroma_net::radiance::decode(&bytes, width, height)
                .expect("well-formed radiance payload");
        }
    }
    panic!("no event matched the given predicate");
}

/// Builds a minimal `RenderRequest` for the heartbeat tests -- `wait_for_tracer_to_stop`
/// only ever reads `request_id` off it.
pub(super) fn heartbeat_test_request() -> RenderRequest {
    render_request_with_preview(tiny_scene())
}
