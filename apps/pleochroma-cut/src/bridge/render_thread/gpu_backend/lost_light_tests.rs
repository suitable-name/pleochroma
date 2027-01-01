//! What a graphics-card pass of the viewport loses to failed crystal boundary solves reaches
//! the report the render loop reads, as a processor pass's losses do.
//!
//! The fault is the seam `GpuBackend::count_channel_three_as_failed`. The test needs an
//! adapter ([`ViewportGpu::adapter_or_skip`]).

use super::*;
use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::LightingPreset};

const PIXELS: usize = 48 * 36;
/// The pixel the camera axis goes through.
const CENTRE: u32 = 18 * 48 + 24;

/// One pass of `viewport` over a fixed zircon brilliant; returns its outcome.
fn pass(viewport: &mut ViewportGpu) -> GpuAccumulate {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Zircon").expect("a built-in material");
    let camera = Camera::new(0.4, 0.3, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let frame = BackendFrame {
        width: 48,
        height: 36,
        yaw: 0.4,
        pitch: 0.3,
        distance: 5.0,
        camera: &camera,
        planes: &planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        spp: 2,
        sample_offset: 0,
        scene_generation: None,
    };
    let cancel = AtomicBool::new(false);
    assert!(
        viewport.wait_preparation(&frame, &cancel),
        "the GPU prepares"
    );
    let (mut accum, mut normal) = (vec![Vec3::ZERO; PIXELS], vec![Vec3::ZERO; PIXELS]);
    let (mut depth, mut facet) = (vec![0.0f32; PIXELS], vec![0i32; PIXELS]);
    viewport.try_accumulate_cancellable(
        &frame,
        &mut FrameOutputs {
            accum: &mut accum,
            depth: &mut depth,
            normal: &mut normal,
            facet_id: &mut facet,
        },
        &cancel,
    )
}

/// Fails when a finished graphics-card pass leaves the viewport's report clean (its
/// losses stayed in the renderer), or when a discarded pass adds to it, which would count the
/// samples its processor retry reports a second time.
#[test]
fn a_viewport_pass_reports_its_losses_and_a_discarded_one_does_not() {
    let mut viewport = ViewportGpu::acquire(std::sync::Arc::default());
    if !viewport.adapter_or_skip() {
        return;
    }
    assert_eq!(pass(&mut viewport), GpuAccumulate::Done);
    assert!(
        viewport.take_solve_report().is_clean(),
        "control: nothing fails yet"
    );

    // After the preparation, which may have replaced the backend.
    assert!(viewport.gpu.count_channel_three_as_failed());
    assert_eq!(pass(&mut viewport), GpuAccumulate::Done);
    let report = viewport.take_solve_report();
    let centre = report.pixel(CENTRE).expect("the stone pixel");
    assert!(centre.channels.channel(3) > 0);

    viewport.fail_passes_at(Some(PassStage::AfterRadiance));
    assert!(pass(&mut viewport).decline_reason().is_some());
    assert!(viewport.take_solve_report().is_clean());
}
