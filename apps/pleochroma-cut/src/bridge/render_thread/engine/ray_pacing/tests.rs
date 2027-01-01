//! Which frames keep the measured Ray-Traced rates and which forget them.

use super::{super::ray_scene, BackendFrame, RayPacing, WhittedPrep, ray_finishes};
use crate::bridge::render_thread::test_materials::hazy;
use pleochroma::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{Camera, DEFAULT_FOV_DEG, LightingPreset, surface::SurfaceScene},
    },
    renderer::engine::EngineSpec,
};
use std::time::Duration;

/// A stone with more absorption bands than the card's path tracer takes.
fn many_bands() -> GemMaterial {
    let mut material = GemMaterial::diamond();
    let band = AbsorptionBand::new(550.0, 40.0, 0.1);
    material.absorption = AbsorptionTensor::uniaxial(vec![band; 9], Vec::new());
    material
}

fn camera(yaw: f32) -> Camera {
    Camera::new(yaw, 0.28, 5.0, DEFAULT_FOV_DEG).expect("a valid camera")
}

fn frame_of<'a>(
    material: &'a GemMaterial,
    planes: &'a [GpuFacetPlane],
    camera: &'a Camera,
) -> BackendFrame<'a> {
    BackendFrame {
        width: 8,
        height: 8,
        yaw: 0.0,
        pitch: 0.0,
        distance: 5.0,
        camera,
        planes,
        tools: &[],
        fluorescence: Fluorescence::none(),
        facet_finishes: &[],
        surface: SurfaceScene::IDEAL,
        ray_surface_words: &[],
        material,
        max_bounces: 4,
        environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    }
}

/// Prepares `pacing` as the Ray-Traced pass does.
fn prepare(pacing: &mut RayPacing, frame: &BackendFrame<'_>) {
    let finishes = ray_finishes(frame);
    let prep = WhittedPrep::new(
        &ray_scene(frame, &finishes),
        frame.fluorescence,
        EngineSpec::default().ray,
    )
    .expect("the Ray-Traced tracer draws the scene");
    pacing.prepare(frame, &prep);
}

/// A pacing that measured `frame`, with the card ten times as fast as the processor.
fn measured(frame: &BackendFrame<'_>) -> RayPacing {
    let mut pacing = RayPacing::default();
    prepare(&mut pacing, frame);
    pacing.observe_cpu(1, Duration::from_secs(1));
    pacing.observe_gpu(1, Duration::from_millis(100));
    assert!(!pacing.cpu_wanted(), "premise: the card's lane is chosen");
    pacing
}

#[test]
fn a_changed_scene_the_path_tracer_refuses_forgets_the_ray_rates() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = camera(0.35);
    let (banded, hazy) = (many_bands(), hazy());
    let base = frame_of(&banded, &planes, &camera);
    let changed = [
        (
            "another size",
            BackendFrame { width: 16, ..base },
        ),
        ("another stone", frame_of(&banded, &planes[1..], &camera)),
        ("another material", frame_of(&hazy, &planes, &camera)),
    ];
    assert!(!base.routes_to_gpu());
    for (what, frame) in changed {
        assert!(!frame.routes_to_gpu(), "{what}");
        let mut pacing = measured(&base);
        prepare(&mut pacing, &frame);
        assert!(pacing.cpu_wanted(), "{what}: the new scene is measured");
    }
}

#[test]
fn an_unchanged_refused_scene_keeps_the_ray_rates_over_a_camera_turn() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let (first, turned) = (camera(0.35), camera(1.4));
    let banded = many_bands();
    let frame = |camera, generation| BackendFrame {
        scene_generation: Some(generation),
        ..frame_of(&banded, &planes, camera)
    };
    let mut pacing = measured(&frame(&first, 1));
    prepare(&mut pacing, &frame(&first, 1));
    assert!(!pacing.cpu_wanted(), "the same frame");
    prepare(&mut pacing, &frame(&turned, 2));
    assert!(!pacing.cpu_wanted(), "a turned camera");
}

#[test]
fn a_scene_the_card_takes_keeps_and_finds_its_ray_rates() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = camera(0.35);
    let diamond = GemMaterial::diamond();
    let base = frame_of(&diamond, &planes, &camera);
    assert!(base.routes_to_gpu());
    let mut pacing = measured(&base);
    prepare(&mut pacing, &base);
    assert!(!pacing.cpu_wanted(), "the same scene");
    prepare(&mut pacing, &BackendFrame { width: 16, ..base });
    assert!(pacing.cpu_wanted(), "another size");
    prepare(&mut pacing, &base);
    assert!(!pacing.cpu_wanted(), "back on the measured scene");
}
