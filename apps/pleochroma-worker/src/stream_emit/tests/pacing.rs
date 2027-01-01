//! The two clocks of `run_stream`'s main loop: the cadence tick clock and the
//! heartbeat clock, driven with injected instants, so no test waits for real time.

use super::fixtures::{decode_events, shared_state_with_pending_frame, tiny_scene};
use crate::stream_emit::{
    HEARTBEAT_INTERVAL,
    emitter::{Due, EmitterAccum, Pacing, emit_tick_or_heartbeat},
    tracer::SharedState,
};
use glam::Vec3;
use pleochroma_net::messages::{
    MAX_STREAM_CADENCE_MS, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
};
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

fn live_request(cadence_ms: u32) -> RenderRequest {
    RenderRequest {
        intent: RequestIntent::Batch,
        request_id: 1,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 8,
        stream: StreamConfig {
            transfer_mode: TransferMode::LiveProgressive,
            cadence_ms,
            preview: None,
        },
    }
}

/// Lets the tracer land `count` samples starting at `first`.
fn land(state: &Arc<Mutex<SharedState>>, pixel_count: usize, (first, count): (u32, u32)) {
    let mut guard = state.lock().unwrap();
    guard
        .pending_delta
        .add(first, count, &vec![Vec3::ONE; pixel_count]);
    guard.samples_done = first + count;
}

/// The loop's own decisions over ten cadences, polled every 100 ms: a tick at the start and then
/// every `cadence`, and no gap between two events longer than the heartbeat interval. With one
/// shared clock the heartbeat at 2 s restarted the cadence and no tick ever came again.
fn assert_ticks_every_cadence(cadence: Duration) {
    let t0 = Instant::now();
    let mut pacing = Pacing::new(t0, cadence);
    let (mut ticks, mut last_event, mut longest_gap) = (Vec::new(), t0, Duration::ZERO);
    let poll = Duration::from_millis(100);
    let steps = u32::try_from(cadence.as_millis() * 10 / poll.as_millis()).unwrap();
    for step in 0..=steps {
        let now = t0 + Duration::from_millis(100) * step;
        match pacing.due(now) {
            Due::Tick => {
                ticks.push(now - t0);
                pacing.last_tick = now;
                pacing.last_event = now;
            }
            Due::Heartbeat => pacing.last_event = now,
            Due::Nothing => continue,
        }
        longest_gap = longest_gap.max(now - last_event);
        last_event = now;
    }
    let expected: Vec<Duration> = (0..=10).map(|n| cadence * n).collect();
    assert_eq!(
        ticks, expected,
        "a tick at the start and then every cadence"
    );
    assert!(
        longest_gap <= HEARTBEAT_INTERVAL,
        "silent for {longest_gap:?} between two events"
    );
}

/// A 3 s cadence (above the 2 s heartbeat interval) still ticks every 3 s.
#[test]
fn a_cadence_above_the_heartbeat_interval_still_ticks_every_cadence() {
    assert_ticks_every_cadence(Duration::from_secs(3));
}

/// The largest cadence the desktop dialog offers (`MAX_STREAM_CADENCE_MS`, the one constant both
/// read) ticks every cadence too: no value the dialog offers is one that never ticks.
#[test]
fn the_largest_cadence_the_dialog_offers_still_ticks_every_cadence() {
    assert_ticks_every_cadence(Duration::from_millis(u64::from(MAX_STREAM_CADENCE_MS)));
}

/// A cadence at or under the heartbeat interval never needs the heartbeat: its ticks are the
/// events.
#[test]
fn a_short_cadence_ticks_and_never_heartbeats() {
    let t0 = Instant::now();
    let mut pacing = Pacing::new(t0, Duration::from_millis(250));
    assert_eq!(pacing.due(t0), Due::Tick, "the first tick is due at once");
    pacing.last_tick = t0;
    pacing.last_event = t0;
    assert_eq!(pacing.due(t0 + Duration::from_millis(249)), Due::Nothing);
    assert_eq!(pacing.due(t0 + Duration::from_millis(250)), Due::Tick);
}

/// Through the real emission: at a 3 s cadence the `FRAME` of the second tick goes out at 3 s,
/// the heartbeat at 2 s is a bare `PROGRESS`, and nothing is written in between.
#[test]
fn a_heartbeat_does_not_push_the_next_frame_tick_out() {
    let scene = tiny_scene();
    let pixel_count = scene.width as usize * scene.height as usize;
    let request = live_request(3000);
    let state = Arc::new(Mutex::new(shared_state_with_pending_frame(
        pixel_count,
        4,
        &vec![Vec3::ONE; pixel_count],
    )));
    let mut accum = EmitterAccum::new(pixel_count);
    let t0 = Instant::now();
    let clock = Cell::new(t0);
    let mut pacing = Pacing::new(t0, Duration::from_secs(3));
    let mut count: u32 = 0;
    let mut written = |at: Duration, accum: &mut EmitterAccum, pacing: &mut Pacing| {
        clock.set(t0 + at);
        let mut out = Vec::new();
        emit_tick_or_heartbeat(
            &mut out,
            &request,
            &state,
            accum,
            pacing,
            || clock.get(),
            &mut count,
        )
        .unwrap();
        decode_events(&out)
    };
    let frames = |events: &[StreamEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, StreamEvent::Frame(_)))
            .count()
    };
    let progress = |events: &[StreamEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, StreamEvent::Progress(_)))
            .count()
    };

    let first = written(Duration::ZERO, &mut accum, &mut pacing);
    assert_eq!((frames(&first), progress(&first)), (1, 1), "{first:?}");

    land(&state, pixel_count, (4, 4));
    let beat = written(Duration::from_secs(2), &mut accum, &mut pacing);
    assert_eq!(
        (frames(&beat), progress(&beat)),
        (0, 1),
        "a bare heartbeat: {beat:?}"
    );

    let quiet = written(Duration::from_millis(2900), &mut accum, &mut pacing);
    assert!(quiet.is_empty(), "nothing is due at 2.9 s: {quiet:?}");

    let second = written(Duration::from_secs(3), &mut accum, &mut pacing);
    assert_eq!(
        (frames(&second), progress(&second)),
        (1, 1),
        "the second tick is on time, after the heartbeat: {second:?}"
    );
}
