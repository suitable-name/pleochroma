//! The pacing's share rules and its workload identity.

use super::*;
use crate::bridge::render_thread::test_materials::{broken, hazy};
use pleochroma::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset, surface::SurfaceScene,
        },
    },
};

#[test]
fn interactive_single_sample_never_splits() {
    let mut pacing = HybridPacing::new();
    pacing.gpu_rate = Some(10.0);
    pacing.cpu_rate = Some(10.0);
    assert_eq!(pacing.gpu_share(1), None);
}

#[test]
fn one_sample_can_choose_cpu_with_hysteresis() {
    let mut pacing = HybridPacing::new();
    pacing.gpu_rate = Some(1.0);
    pacing.cpu_rate = Some(2.0);
    assert!(pacing.prefer_cpu());
    pacing.cpu_rate = Some(0.95);
    assert!(
        pacing.prefer_cpu(),
        "small fluctuations retain the previous lane"
    );
    pacing.cpu_rate = Some(0.5);
    assert!(!pacing.prefer_cpu());
    assert_eq!(pacing.gpu_share(1), None);
}

#[test]
fn slow_gpu_does_not_force_unhelpful_sharing() {
    let mut pacing = HybridPacing::new();
    pacing.gpu_rate = Some(1.0);
    pacing.cpu_rate = Some(20.0);
    assert_eq!(pacing.gpu_share(2), None);
    assert!(pacing.prefer_cpu());
}

#[test]
fn a_slow_cpu_probe_does_not_force_a_full_cpu_pass() {
    let mut pacing = HybridPacing::new();
    pacing.gpu_rate = Some(20.0);
    pacing.cpu_rate = Some(1.0);
    assert_eq!(pacing.gpu_share(8), None);
    pacing.cpu_rate = Some(20.0);
    assert_eq!(pacing.gpu_share(8), Some(4));
}

#[test]
fn a_gpu_doing_seventy_percent_of_the_work_runs_alone() {
    let mut pacing = HybridPacing::new();
    pacing.gpu_rate = Some(3.0);
    pacing.cpu_rate = Some(1.0);
    assert_eq!(pacing.gpu_share(8), None, "share 0.75: the GPU alone");
    assert!(!pacing.prefer_cpu());
    pacing.gpu_rate = Some(2.0);
    assert_eq!(pacing.gpu_share(9), Some(6), "share 0.67: still shared");
}

/// The workload identity leaves the sky axis out. Fails if `workload_key` hashes the
/// axis (the two turned frames then differ) or stops hashing the exposure (the control).
#[test]
fn the_workload_key_ignores_the_sky_axis() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    // Two orbit angles at one distance and field of view.
    let first = Camera::new(0.35, 0.28, 5.0, DEFAULT_FOV_DEG).expect("a valid camera");
    let second = Camera::new(1.4, 0.9, 5.0, DEFAULT_FOV_DEG).expect("a valid camera");
    let key = |camera: &Camera, environment: EnvironmentSource<'_>| {
        workload_key(&BackendFrame {
            width: 8,
            height: 8,
            yaw: 0.0,
            pitch: 0.0,
            distance: 5.0,
            camera,
            planes: &planes,
            tools: &[],
            fluorescence: Fluorescence::none(),
            facet_finishes: &[],
            surface: SurfaceScene::IDEAL,
            ray_surface_words: &[],
            material: &material,
            max_bounces: 4,
            environment,
            spp: 1,
            sample_offset: 0,
            scene_generation: None,
        })
    };
    let tray = |exposure: f32, camera: &Camera| {
        LightingPreset::IsoHemisphere
            .studio(exposure, 0.4, 0.35)
            .for_viewer(camera.forward)
    };
    assert_ne!(
        tray(1.0, &first).sky_axis(),
        tray(1.0, &second).sky_axis(),
        "premise: the two descriptions are turned differently"
    );
    let turned_first = key(&first, tray(1.0, &first));
    assert_eq!(turned_first, key(&second, tray(1.0, &second)));
    assert_ne!(turned_first, key(&first, tray(2.0, &first)));
}

/// A frame of `material` that the pacing can key.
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
        environment: LightingPreset::IsoHemisphere.studio(1.0, 0.4, 0.35),
        spp: 1,
        sample_offset: 0,
        scene_generation: None,
    }
}

#[test]
fn a_scene_the_card_never_gets_has_no_workload() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let camera = Camera::new(0.35, 0.28, 5.0, DEFAULT_FOV_DEG).expect("a valid camera");
    let diamond = GemMaterial::diamond();
    let hazy = hazy();
    let mut pacing = HybridPacing::new();
    pacing.prepare_frame(&frame_of(&diamond, &planes, &camera));
    assert!(pacing.cost_key.is_some());
    pacing.gpu_rate = Some(20.0);
    pacing.cpu_rate = Some(10.0);

    pacing.prepare_frame(&frame_of(&hazy, &planes, &camera));
    assert_eq!(pacing.cost_key, None);
    assert_eq!(pacing.gpu_rate, None);
    assert_eq!(pacing.cpu_rate, None);
    assert!(!pacing.gpu_dead);

    pacing.cpu_rate = Some(3.0);
    pacing.prepare_frame(&frame_of(&hazy, &planes, &camera));
    assert_eq!(pacing.cpu_rate, Some(3.0), "the same scene resets nothing");

    pacing.prepare_frame(&frame_of(&diamond, &planes, &camera));
    assert_eq!(pacing.gpu_rate, Some(20.0));
    assert_eq!(pacing.cpu_rate, Some(10.0));

    let mut fresh = HybridPacing::new();
    let broken = broken();
    fresh.prepare_frame(&frame_of(&broken, &planes, &camera));
    assert_eq!(fresh.cost_key, None);
}
