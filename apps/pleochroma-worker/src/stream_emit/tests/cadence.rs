//! Tests for [`effective_cadence_ms`]'s interval averaging, and for what the loop counts as an
//! emission.

use super::fixtures::{shared_state_with_pending_frame, stream_config_with_preview_at, tiny_scene};
use crate::stream_emit::emitter::{EmitterAccum, effective_cadence_ms, emit_tick};
use glam::Vec3;
use pleochroma_net::messages::{RenderRequest, RequestIntent, TransferMode};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

#[test]
fn effective_cadence_ms_is_zero_for_fewer_than_two_emissions() {
    assert_eq!(effective_cadence_ms(Duration::from_secs(1), 0), 0);
    assert_eq!(effective_cadence_ms(Duration::from_secs(1), 1), 0);
}

#[test]
fn effective_cadence_ms_averages_the_interval() {
    // 3 emissions over 2 seconds -> 2 intervals -> 1000ms average.
    assert_eq!(effective_cadence_ms(Duration::from_secs(2), 3), 1000);
}

/// The loop's count is ticks: three cadence ticks that each carry a `FRAME` delta count three,
/// whatever the events per tick, so the `Stats` of a request over two seconds report 1000 ms
/// and not 400 (five intervals over six events).
#[test]
fn three_ticks_with_frames_report_the_tick_interval() {
    let scene = tiny_scene();
    let pixels = scene.width as usize * scene.height as usize;
    let request = RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 1,
        stream: stream_config_with_preview_at(TransferMode::LiveProgressive, 2, 2),
        scene,
        first_sample: 0,
        samples: 8,
    };
    let mut emitter = EmitterAccum::new(pixels);
    let mut emission_count = 0;
    let mut out = Vec::new();
    for first_sample in 0..3 {
        let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
            pixels,
            first_sample + 1,
            &vec![Vec3::ONE; pixels],
        )));
        emit_tick(
            &mut out,
            &request,
            &state,
            &mut emitter,
            &mut emission_count,
        )
        .unwrap();
    }
    assert_eq!(emission_count, 3);
    assert_eq!(
        effective_cadence_ms(Duration::from_secs(2), emission_count),
        1000
    );
}
