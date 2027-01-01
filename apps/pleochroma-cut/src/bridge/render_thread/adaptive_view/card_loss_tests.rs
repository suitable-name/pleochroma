//! What an adaptive pass on the graphics card loses to failed crystal boundary solves reaches
//! the run's report, which the viewport's note line reads.
//!
//! The fault is the seam `GpuBackend::count_channel_three_as_failed`. The test needs an
//! adapter.

use super::*;
use crate::bridge::{
    render_thread::gpu_backend::PassStage,
    solve_note::{SOLVE_NOTE, with_solve_note},
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, FieldSolveFailures, LightingPreset, PixelSolveFailures, surface::SurfaceScene,
        },
    },
};

const SIZE: (u32, u32) = (48, 48);
/// The pixel the camera axis goes through; the first pass traces every tile.
const CENTRE: u32 = 24 * 48 + 24;

/// Runs `run` on the frame of the brilliant in `material`. With one bounce a sample that hits
/// the stone solves exactly one crystal boundary.
fn with_card_frame<R>(material: &str, run: impl FnOnce(&BackendFrame<'_>) -> R) -> R {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name(material).expect("a built-in material");
    let camera = Camera::new(0.3, 0.4, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let frame = BackendFrame {
        width: SIZE.0,
        height: SIZE.1,
        yaw: 0.3,
        pitch: 0.4,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material: &material,
        max_bounces: 1,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    };
    run(&frame)
}

/// What [`AdaptiveView::sync`] is told for a run that starts with this frame.
const fn new_run() -> Wanted {
    Wanted {
        applies: true,
        reset: true,
        first_pass_done: true,
        size: SIZE,
        cap: 128,
    }
}

/// Traces one pass of a new run of `view` for the brilliant in `material`, on the card.
fn first_pass(view: &mut AdaptiveView, viewport: &mut ViewportGpu, material: &str) {
    assert!(view.sync(new_run()), "a new run");
    let outcome = with_card_frame(material, |frame| {
        view.trace_pass_on(Some((viewport, true)), frame, &AtomicBool::new(false))
    });
    assert_eq!(outcome, PassOutcome::Traced);
    let engaged = view.engaged.as_ref().expect("the run is engaged");
    assert!(engaged.gpu_usable, "the card traced the pass");
}

/// The note line of a viewport whose run is `view`.
fn note(view: &AdaptiveView) -> Option<String> {
    with_solve_note(None, view.has_solve_failures()).map(std::borrow::Cow::into_owned)
}

/// A card that fails after it has added its light is given up and the run is dropped.
#[test]
fn a_card_that_fails_after_the_radiance_was_written_is_given_up() {
    let mut viewport = ViewportGpu::acquire(std::sync::Arc::default());
    if !viewport.adapter_or_skip() {
        return;
    }
    let mut view = AdaptiveView::default();
    assert!(view.sync(new_run()), "a new run");
    viewport.fail_passes_at(Some(PassStage::AfterRadiance));
    let outcome = with_card_frame("Zircon", |frame| {
        view.trace_pass_on(Some((&mut viewport, true)), frame, &AtomicBool::new(false))
    });
    assert_eq!(outcome, PassOutcome::Dropped);
    assert!(!view.is_engaged());
    assert_eq!(
        viewport.status_message(),
        Some("CPU fallback (GPU render thread panicked)")
    );
}

/// Fails when a pass on the card leaves the run's report clean (the
/// old entry dropped it), books a pixel at its place in the live list instead of the frame, or
/// the report outlives its run.
#[test]
fn an_adaptive_card_pass_reports_frame_pixels_and_drops_them_with_the_run() {
    let mut viewport = ViewportGpu::acquire(std::sync::Arc::default());
    if !viewport.adapter_or_skip() {
        return;
    }
    let mut view = AdaptiveView::default();
    first_pass(&mut view, &mut viewport, "Zircon");
    assert_eq!(note(&view), None, "control: nothing fails yet");

    // After the preparation, which may have replaced the backend.
    assert!(viewport.count_channel_three_as_failed());
    first_pass(&mut view, &mut viewport, "Zircon");
    let engaged = view.engaged.as_ref().expect("the run is engaged");
    let samples = engaged.run.samples_done();
    let mut channels = FieldSolveFailures::NONE;
    for _ in 0..samples {
        channels.record(3);
    }
    assert_eq!(
        engaged.solve_report.pixel(CENTRE),
        Some(&PixelSolveFailures { samples, channels })
    );
    assert!(
        engaged.solve_report.pixel(0).is_none(),
        "the corner misses the stone"
    );
    assert_eq!(note(&view), Some(format!("{SOLVE_NOTE}.")));

    assert!(
        !view.sync(Wanted {
            applies: false,
            reset: true,
            first_pass_done: false,
            size: SIZE,
            cap: 128,
        }),
        "the run is dropped"
    );
    assert_eq!(note(&view), None);

    first_pass(&mut view, &mut viewport, "Diamond");
    assert_eq!(note(&view), None, "control: no crystal solve");
}
