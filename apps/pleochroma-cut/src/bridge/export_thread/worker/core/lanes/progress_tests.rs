//! Tests of `LaneProgress`: what a progress tick reads from the remote lane and when.

use super::{
    super::{CtxBase, with_export_ctx},
    *,
};
use crate::bridge::render_thread::RenderContext;
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::{
    cell::Cell,
    rc::Rc,
    sync::Mutex,
    time::{Duration, Instant},
};

/// Calibration samples the render under test already holds.
const CALIBRATION: u32 = 2;

/// A clock the test sets, in milliseconds since the first tick.
struct SetClock {
    start: Instant,
    millis: Rc<Cell<u64>>,
}

impl Clock for SetClock {
    fn now(&mut self) -> Instant {
        self.start + Duration::from_millis(self.millis.get())
    }
}

/// Whether every pixel of `preview` has `holds` (red, green, blue).
fn every_pixel(
    preview: &slint::SharedPixelBuffer<slint::Rgba8Pixel>,
    holds: impl Fn(u8, u8, u8) -> bool,
) -> bool {
    preview.as_slice().iter().all(|px| holds(px.r, px.g, px.b))
}

/// Runs `ticks` against the `tick` of an export over 4 x 4 black local buffers with a remote
/// lane, on the clock the closure is handed.
fn with_ticking_progress(
    ticks: impl FnOnce(&mut dyn FnMut(u32) -> TracingTick, &RemoteProgress, &Cell<u64>),
) {
    with_lane_progress(|progress, _, remote, millis| {
        let black = vec![Vec3::ZERO; 16];
        let mut tick = |local_done| progress.tick(local_done, (&black, Some(&black)));
        ticks(&mut tick, remote, millis);
    });
}

/// Runs `body` on the progress of such an export, its context and its remote lane.
fn with_lane_progress(
    body: impl FnOnce(&mut LaneProgress<'_, SetClock>, &ExportCtx<'_>, &RemoteProgress, &Cell<u64>),
) {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the default scene resolves");
    let (gpu, cancel) = (GpuBackend::disabled(), AtomicBool::new(false));
    with_export_ctx(
        CtxBase {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            size: (4, 4),
            gpu: &gpu,
            ray_gpu: None,
            cancel: &cancel,
        },
        |ctx| {
            let ctx = ctx.expect("the context is built");
            let remote = RemoteProgress::new(16);
            let taps = RenderTaps::default();
            let millis = Rc::new(Cell::new(0));
            let mut progress = LaneProgress {
                dimensions: (4, 4),
                budget: 1000,
                calibration: CALIBRATION,
                local_done: 0,
                reported: 0,
                remote: Some(&remote),
                pending_note: None,
                taps: &taps,
                preview: PreviewThrottle::with_clock(SetClock {
                    start: Instant::now(),
                    millis: Rc::clone(&millis),
                }),
                snapshots: SnapshotSchedule::new(),
            };
            body(&mut progress, ctx, &remote, &millis);
        },
    );
}

#[test]
fn the_bar_follows_the_heartbeats_and_never_goes_back() {
    // With the clock still, only the first tick makes a picture; else every tick does.
    for step in [0_u64, 500] {
        with_ticking_progress(|tick, remote, millis| {
            let mut shown = || {
                millis.set(millis.get() + step);
                tick(0).samples_done
            };
            remote.note_running(100);
            assert_eq!(shown(), 102, "step {step}");
            remote.land_test_chunk((4, 4), &[Vec3::ONE; 16], 200);
            assert_eq!(shown(), 202, "step {step}");
            remote.note_running(50);
            assert_eq!(shown(), 252, "step {step}");
            remote.drop_test_chunk();
            assert_eq!(shown(), 252, "step {step}");
            remote.note_running(5000);
            assert_eq!(shown(), 1000, "step {step}");
        });
    }
    with_lane_progress(|progress, _, _, _| {
        progress.remote = None;
        let black = vec![Vec3::ZERO; 16];
        assert_eq!(progress.tick(5, (&black, Some(&black))).samples_done, 7);
    });
}

#[test]
fn the_picture_is_divided_by_verified_samples_only() {
    with_ticking_progress(|tick, remote, millis| {
        let red = Vec3::new(0.4124, 0.2126, 0.0193) * 24.0;
        remote.land_test_chunk((4, 4), &[red; 16], 4);
        let before = tick(0);
        remote.note_running(990);
        millis.set(500);
        let after = tick(0);
        assert_eq!((before.samples_done, after.samples_done), (6, 996));
        let before = before.preview.expect("the first tick makes a picture");
        let after = after.preview.expect("a due tick makes a picture");
        assert_eq!(before.as_slice(), after.as_slice());
    });
}

#[test]
fn a_note_of_the_remote_lane_reaches_the_report_as_a_sentence() {
    with_lane_progress(|progress, ctx, remote, _| {
        let _ = ctx.take_cache_note();
        remote.post_test_note("The remote lane paused");
        let black = vec![Vec3::ZERO; 16];
        let notes = [1_u32, 2].map(|done| {
            let mut said = None;
            progress.report_tick(ctx, done, (&black, Some(&black)), &mut |report| {
                if let Some(note) = report.into_note() {
                    said = Some(note);
                }
            });
            said
        });
        assert_eq!(notes, [Some("The remote lane paused.".to_owned()), None]);
    });
}

/// Through the export's own `tick`, one due refresh and 99 ticks
/// inside the preview interval take one remote pixel snapshot and report scalars only; a chunk
/// that lands then shows in the count at once and in the picture at the next deadline, with a
/// second snapshot. Fails when `tick` takes a remote snapshot of its own (more than one), when
/// a skipped tick builds a picture, or when the deadline reads nothing new.
#[test]
fn a_hundred_export_ticks_read_the_remote_pixels_once_per_interval() {
    with_ticking_progress(|tick, remote, millis| {
        for done in 1..=100_u32 {
            millis.set(u64::from(done - 1));
            let report = tick(done);
            assert_eq!(report.preview.is_some(), done == 1, "tick {done}");
            assert_eq!(report.samples_done, CALIBRATION + done, "tick {done}");
            assert_eq!(report.samples_total, 1000);
            if let Some(preview) = report.preview {
                assert!(
                    every_pixel(&preview, |r, g, b| (r, g, b) == (0, 0, 0)),
                    "nothing has landed yet"
                );
            }
        }
        assert_eq!(remote.snapshot_count(), 1, "99 ticks read the count only");

        // Four remote samples of the sRGB red primary (as XYZ), strong enough to stay visible
        // once divided by all the samples of the picture.
        let red = Vec3::new(0.4124, 0.2126, 0.0193) * 8.0 * 108.0;
        remote.land_test_chunk((4, 4), &[red; 16], 4);
        millis.set(499);
        let before = tick(101);
        assert!(
            before.preview.is_none(),
            "one millisecond before the deadline"
        );
        assert_eq!(before.samples_done, CALIBRATION + 101 + 4);
        assert_eq!(remote.snapshot_count(), 1);

        millis.set(500);
        let due = tick(102);
        assert_eq!(due.samples_done, CALIBRATION + 102 + 4);
        assert_eq!(remote.snapshot_count(), 2, "the second read");
        let preview = due.preview.expect("the deadline refreshes the picture");
        assert!(
            every_pixel(&preview, |r, g, b| r > g && r > b),
            "the second read shows the chunk that landed"
        );
    });
}
