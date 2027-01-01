//! The device upload refuses a preparation of another sky axis.

use crate::{
    geometry::StandardGemCuts,
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        engine::RayOptions,
        frame_scene::FrameScene,
        gpu::{test_support::require_gpu, whitted::WhittedGpuRenderer},
        whitted::WhittedPrep,
    },
};

/// A preparation built for one camera of a viewer lighting is declined for a turned one, in
/// every build and before anything is uploaded; the scene it was built for uploads. Fails if
/// the upload takes the prepared sky for the scene's.
#[test]
fn a_preparation_of_another_sky_is_refused_on_the_device() {
    let Some(context) = require_gpu() else {
        return;
    };
    let renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let still = Camera::new(0.35, 0.9, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let turned = Camera::new(0.35, 0.5, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let scene = |camera| {
        FrameScene {
            camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 4,
            environment: LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95),
        }
        .lit_for_viewer()
    };
    let options = RayOptions {
        aa_taps: 1,
        fire: false,
    };
    let prep = WhittedPrep::new(&scene(&still), Fluorescence::none(), options).expect("prep");
    assert!(renderer.prepare(&scene(&still), &[], &prep).is_ok());
    assert!(renderer.prepare(&scene(&turned), &[], &prep).is_err());
}
