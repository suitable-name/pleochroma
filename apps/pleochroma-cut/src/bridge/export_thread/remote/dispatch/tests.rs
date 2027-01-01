//! Unit tests for the retry backoff, the progress span a request's rate is measured from,
//! and `scene_state_from_snapshot`'s pose/bounce-cap handling.

use super::{
    super::rate::remote_request_rate,
    lane::{
        MAX_CONSECUTIVE_REMOTE_FAILURES, REMOTE_RETRY_BACKOFF_INITIAL, REMOTE_RETRY_BACKOFF_MAX,
        pause_is_worth_it, pause_remote_lane, remote_retry_backoff,
    },
    run_batch::ProgressSpan,
    scene_state::scene_state_from_snapshot,
};
use crate::bridge::{
    export_thread::{
        batch::LaneStop,
        sample_cursor::SampleCursor,
        scene_snapshot::{SceneSnapshot, TrayOptions},
    },
    render_thread::RenderContext,
};
use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};
use std::{
    sync::{Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

/// The snapshot of a default render context.
fn snapshot() -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default material resolves")
}

/// The export's own bounce cap must reach the remote `RenderRequest`, so local and remote
/// trace with the same cap. The value is deliberately not the viewport default.
#[test]
fn scene_state_from_snapshot_carries_the_snapshots_own_bounce_cap_not_a_viewport_default() {
    // Deliberately NOT `RenderContext::default().max_bounces` (12).
    let snapshot = SceneSnapshot {
        max_bounces: 64,
        ..snapshot()
    };

    let state = scene_state_from_snapshot(&snapshot, 1920, 1080, snapshot.yaw, snapshot.pitch);

    assert_eq!(
        state.max_bounces, 64,
        "the remote RenderRequest's scene must carry the export's OWN bounce cap"
    );
}

/// The surface glare must reach the remote scene, so local and remote trace the same value.
#[test]
fn scene_state_from_snapshot_carries_the_snapshots_surface_glare() {
    let snapshot = SceneSnapshot {
        surface_glare: 0.25,
        ..snapshot()
    };

    let state = scene_state_from_snapshot(&snapshot, 64, 64, snapshot.yaw, snapshot.pitch);

    assert_eq!(state.surface_glare.to_bits(), 0.25f32.to_bits());
}

/// A pose passed in by the caller (one frame of a tilt video over a shared snapshot) must
/// reach the remote `SceneState` instead of the snapshot's own `yaw`/`pitch`, so the remote
/// frame matches the local one. The test uses a different pose to prove the override wins.
#[test]
fn scene_state_from_snapshot_uses_the_explicit_pose_override_not_the_snapshots_own_yaw_pitch() {
    let snapshot = SceneSnapshot {
        yaw: 0.6,
        pitch: 0.45,
        ..snapshot()
    };

    let state = scene_state_from_snapshot(&snapshot, 1920, 1080, 1.23, -0.45);

    assert_eq!(
        state.yaw, 1.23,
        "the override's yaw must win over the snapshot's own"
    );
    assert_eq!(
        state.pitch, -0.45,
        "the override's pitch must win over the snapshot's own"
    );
    assert_eq!(
        state.distance, snapshot.distance,
        "distance is not swept per frame, so it still comes from the snapshot"
    );
}

/// The Stone Shadow bit reaches the remote scene only when it can apply: on with a studio
/// light and a backdrop, off for an As Lit backdrop even though the toggle is set.
#[test]
fn scene_state_from_snapshot_carries_the_effective_stone_shadow() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut snapshot = SceneSnapshot {
        backdrop: 1.0,
        lighting_preset: LightingPreset::RingLights,
        tray: TrayOptions::of(true, 0.04, &planes, &[]),
        active_planes: planes,
        ..snapshot()
    };

    let on = scene_state_from_snapshot(&snapshot, 64, 64, snapshot.yaw, snapshot.pitch);
    assert!(on.stone_shadow);
    assert_eq!(on.tray_reflection.to_bits(), 0.04f32.to_bits());

    snapshot.backdrop = 0.0;
    let declined = scene_state_from_snapshot(&snapshot, 64, 64, snapshot.yaw, snapshot.pitch);
    assert!(!declined.stone_shadow, "As Lit cannot carry the shadow");
    assert_eq!(
        declined.tray_reflection.to_bits(),
        0,
        "As Lit cannot carry the tray reflection"
    );

    // Under the Grading tray the choice stays in the snapshot and the scene carries
    // neither option, so the worker accepts it.
    snapshot.backdrop = 1.0;
    snapshot.lighting_preset = LightingPreset::IsoHemisphere;
    let tray = scene_state_from_snapshot(&snapshot, 64, 64, snapshot.yaw, snapshot.pitch);
    assert!(snapshot.tray.stone_shadow() && snapshot.tray.reflection() > 0.0);
    assert!(!tray.stone_shadow);
    assert_eq!(tray.tray_reflection.to_bits(), 0);
    assert_eq!(tray.validate(), Ok(()));
}

// `ProgressSpan` + `remote_request_rate`: what `run_remote_batch` reports at `DONE`.

#[test]
fn progress_span_has_no_advance_before_two_distinct_reports() {
    let t0 = Instant::now();
    let mut span = ProgressSpan::default();
    assert_eq!(span.advance(), None);
    span.note(t0, 0); // nothing traced yet: not a report of progress
    assert_eq!(span.advance(), None);
    span.note(t0 + Duration::from_secs(1), 100);
    assert_eq!(span.advance(), None, "one report is a point, not a span");
    span.note(t0 + Duration::from_secs(2), 100); // a repeat advances nothing
    assert_eq!(span.advance(), None);
}

#[test]
fn progress_span_measures_from_the_first_to_the_latest_advancing_report() {
    let t0 = Instant::now();
    let mut span = ProgressSpan::default();
    span.note(t0 + Duration::from_secs(1), 100);
    span.note(t0 + Duration::from_secs(3), 300);
    span.note(t0 + Duration::from_secs(4), 300); // a heartbeat: the span must not stretch to it
    span.note(t0 + Duration::from_secs(5), 500);
    span.note(t0 + Duration::from_secs(6), 400); // never moves backwards
    assert_eq!(span.advance(), Some((400, Duration::from_secs(4))));
}

/// A single progress report leaves no span, so the rate is the whole request's. The window
/// from that report to `DONE` would read 200/s instead of 40/s.
#[test]
fn a_single_coarse_progress_jump_yields_the_whole_request_rate() {
    let t0 = Instant::now();
    let mut span = ProgressSpan::default();
    span.note(t0 + Duration::from_secs(20), 1000);
    let whole = Some(40.0);
    for coordinator in [false, true] {
        assert_eq!(
            remote_request_rate(coordinator, 1000, Duration::from_secs(25), span.advance()),
            whole
        );
    }
}

#[test]
fn a_worker_with_two_progress_reports_is_measured_between_them_not_to_done() {
    let t0 = Instant::now();
    let mut span = ProgressSpan::default();
    span.note(t0 + Duration::from_secs(2), 100);
    span.note(t0 + Duration::from_secs(12), 1100);
    // 1000 samples in 10 s of rendering; DONE came 13 s later, after a slow upload.
    assert_eq!(
        remote_request_rate(false, 1100, Duration::from_secs(25), span.advance()),
        Some(100.0)
    );
    // A coordinator is measured over the whole request whatever its progress did.
    assert_eq!(
        remote_request_rate(true, 1100, Duration::from_secs(25), span.advance()),
        Some(44.0)
    );
}

#[test]
fn remote_retry_backoff_doubles_from_the_threshold_and_caps() {
    assert_eq!(
        remote_retry_backoff(MAX_CONSECUTIVE_REMOTE_FAILURES),
        REMOTE_RETRY_BACKOFF_INITIAL
    );
    assert_eq!(
        remote_retry_backoff(MAX_CONSECUTIVE_REMOTE_FAILURES + 1),
        REMOTE_RETRY_BACKOFF_INITIAL * 2
    );
    assert_eq!(remote_retry_backoff(50), REMOTE_RETRY_BACKOFF_MAX);
}

/// Beside a local lane a pause has no point once the pool is dry, so it ends at once. A lane
/// alone keeps the rest itself and waits it out.
#[test]
fn pause_remote_lane_returns_early_once_the_shared_pool_is_dry() {
    let cursor = SampleCursor::new(0, 4);
    assert!(pause_is_worth_it(true, &cursor), "the pool still has work");
    assert!(cursor.claim(4).is_some());
    assert!(pause_is_worth_it(false, &cursor), "a lane alone");
    let (cancel, abandoned) = (AtomicBool::new(false), AtomicBool::new(false));
    let stop = LaneStop {
        cancel: &cancel,
        abandoned: &abandoned,
    };
    let started = Instant::now();
    let waited = pause_remote_lane(
        || pause_is_worth_it(true, &cursor),
        stop,
        Duration::from_secs(30),
    );
    assert!(!waited);
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_pause_ends_when_it_has_no_point_or_the_render_stops() {
    let long = Duration::from_secs(30);
    for (worth_it, cancelled, abandoned, total, elapsed) in [
        (false, false, false, long, false),
        (true, true, false, long, false),
        (true, false, true, long, false),
        (true, false, false, Duration::ZERO, true),
    ] {
        let (cancel, abandon) = (AtomicBool::new(cancelled), AtomicBool::new(abandoned));
        let stop = LaneStop {
            cancel: &cancel,
            abandoned: &abandon,
        };
        let started = Instant::now();
        assert_eq!(pause_remote_lane(|| worth_it, stop, total), elapsed);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
