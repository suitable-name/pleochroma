//! What a graphics-card pass of the worker loses to failed crystal boundary solves reaches the
//! report its reply is built from, as a processor pass's losses do.
//!
//! The fault is the seam `GpuBackend::count_channel_three_as_failed`; the processor side has
//! `InjectedFieldSolveFailure`. The test needs an adapter (`test_support::adapter`).

use super::*;
use crate::test_support::{adapter::require_gpu, scene};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{materials::GemMaterial, raytracer::InjectedFieldSolveFailure},
};

/// The pixel the camera axis goes through.
const CENTRE: u32 = 8 * 16 + 8;

/// A zircon with one bounce: a sample that hits the stone solves exactly one crystal boundary.
fn zircon_scene() -> SceneState {
    let mut stone = scene(16, 16);
    stone.material = GemMaterial::by_name("Zircon").expect("built-in material");
    stone.planes = StandardGemCuts::standard_round_brilliant();
    (stone.yaw, stone.pitch, stone.distance) = (0.35, 0.28, 5.0);
    stone.max_bounces = 1;
    stone
}

/// What a live pass over every tile of `stone` loses on `engine`.
#[cfg(feature = "adaptive-sampling")]
fn live_loss(engine: &GpuBackend, stone: &SceneState) -> FrameSolveReport {
    let tiles = pleochroma::renderer::adaptive::LiveTiles::all(16, 16, 8);
    let frames = live::ConnectionFrames::default();
    let mut lost = FrameSolveReport::default();
    live::trace_live_pass_on(
        (engine, &frames),
        stone,
        &tiles,
        (0, 2),
        1,
        &AtomicBool::new(false),
        (TrayRef::default(), &mut lost),
    )
    .expect("not cancelled");
    lost
}

/// Fails when the whole-frame or the live graphics-card pass of the worker hands no
/// report to its caller, or another pass's.
#[test]
fn a_graphics_card_pass_reports_its_losses_like_a_processor_pass() {
    let gpu = GpuBackend::acquire();
    let test = "a_graphics_card_pass_reports_its_losses_like_a_processor_pass";
    if !require_gpu(gpu.adapter_label().is_some(), test) {
        return;
    }
    let stone = zircon_scene();
    let never = AtomicBool::new(false);
    let frame_pass = |engine: &GpuBackend| {
        let mut lost = FrameSolveReport::default();
        trace_samples_with_gpu_cancellable(
            engine,
            &stone,
            (0, 2),
            1,
            &never,
            (TrayRef::default(), &mut lost),
        )
        .expect("not cancelled");
        lost
    };
    let processor = {
        let _injected = InjectedFieldSolveFailure::channel(3);
        frame_pass(&GpuBackend::disabled())
    };
    assert!(processor.pixel(CENTRE).is_some(), "the stone pixel");
    assert!(frame_pass(&gpu).is_clean(), "control: nothing fails yet");

    assert!(gpu.count_channel_three_as_failed());
    assert_eq!(
        frame_pass(&gpu).pixel(CENTRE),
        processor.pixel(CENTRE),
        "frame"
    );
    #[cfg(feature = "adaptive-sampling")]
    assert_eq!(
        live_loss(&gpu, &stone).pixel(CENTRE),
        processor.pixel(CENTRE),
        "live"
    );
}
