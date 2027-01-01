use super::{WhittedGpuError, WhittedGpuRenderer};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        engine::RayOptions,
        frame_scene::FrameScene,
        gpu::{context::DECLINED_PREFIX, test_support::context_or_skip},
        whitted::WhittedPrep,
    },
};

#[test]
fn whitted_renders_again_after_acknowledging_a_device_decline() {
    let name = "whitted_renders_again_after_acknowledging_a_device_decline";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(ctx))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("fixed camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let prep = WhittedPrep::new(
        &scene,
        Fluorescence::none(),
        RayOptions {
            aa_taps: 1,
            fire: false,
        },
    )
    .expect("prepare Ray-Traced scene");
    let uploaded = renderer
        .prepare(&scene, &[], &prep)
        .expect("upload Ray-Traced scene");

    let baseline = renderer
        .trace_chunk(&uploaded, 0, 16, 0, 1)
        .expect("baseline frame");
    assert!(baseline.iter().any(|xyz| xyz.max_element() > 0.0));
    renderer
        .ctx
        .record_test_failure(format!("{DECLINED_PREFIX}injected validation"));
    assert!(matches!(
        renderer.trace_chunk(&uploaded, 0, 16, 0, 1),
        Err(WhittedGpuError::Declined(detail)) if detail == "injected validation"
    ));
    assert_eq!(renderer.ctx.failure(), None);
    let retry = renderer
        .trace_chunk(&uploaded, 0, 16, 0, 1)
        .expect("retry on the same renderer");
    assert_eq!(retry, baseline);
}
