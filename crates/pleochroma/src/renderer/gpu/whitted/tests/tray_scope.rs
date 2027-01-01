//! Under a light that stays with the viewer the Ray-Traced device route gets no tray,
//! with a shadow map and a mirror attached by hand.

use glam::Vec3;

use crate::{
    geometry::{StandardGemCuts, plane::GpuFacetPlane},
    optics::{
        fluorescence::Fluorescence,
        materials::GemMaterial,
        raytracer::{
            Camera, EnvironmentSource, LightingPreset,
            environment::{TrayMirror, TrayShadowKey, TrayShadowMap},
        },
    },
    renderer::{
        buffers::whitted::GpuWhittedParams,
        engine::RayOptions,
        frame_scene::FrameScene,
        gpu::{test_support::require_gpu, whitted::WhittedGpuRenderer},
        whitted::WhittedPrep,
    },
};

const OPTIONS: RayOptions = RayOptions {
    aa_taps: 1,
    fire: false,
};

fn shadow_map() -> TrayShadowMap {
    let factors = vec![0.2; 16 * 20];
    let rgb = vec![[0.2; 3]; 16];
    TrayShadowMap::from_parts(-1.0, [0.0, 0.0], 3.0, 4, factors, rgb, TrayShadowKey(23))
}

const fn scene<'a>(
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width: 24,
        height: 16,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 16,
        environment,
    }
}

/// The uniform of a viewer lighting carries no shadow map and no mirror, and keeps the paper's
/// radiance. Fails if the preparation takes either one past the scope. The light tent, which
/// takes both, is the control. No device is needed.
#[test]
fn the_uniform_of_a_viewer_lighting_carries_no_tray() {
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let map = shadow_map();
    let mirror = TrayMirror::new(-1.0, 0.5).expect("a valid mirror");
    let uniform = |preset: LightingPreset| {
        let environment = preset
            .studio(1.0, 0.85, 0.95)
            .with_backdrop(0.81)
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(Some(mirror));
        let scene = scene(&camera, &planes, &material, environment);
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), OPTIONS).expect("prep");
        GpuWhittedParams::new(&scene, 0, &prep)
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let params = uniform(preset);
        assert_eq!(params.tray_shadow_layout, [0; 4], "{preset:?}");
        assert_eq!(params.tray_shadow.map(f32::to_bits), [0; 4], "{preset:?}");
        assert_eq!(params.tray_mirror.map(f32::to_bits), [0; 4], "{preset:?}");
        assert_eq!(params.values[2].to_bits(), 0.81_f32.to_bits(), "{preset:?}");
    }
    let tent = uniform(LightingPreset::LightTent);
    assert_eq!(tent.tray_shadow_layout, [1, 4, 1, 0]);
    assert_eq!(tent.tray_mirror[0].to_bits(), 1.0_f32.to_bits());
}

/// The device frame of a viewer lighting with both attached equals the frame without them, bit
/// for bit. Fails if the upload binds either one.
#[test]
fn a_viewer_lighting_draws_no_tray_on_the_device() {
    let Some(context) = require_gpu() else {
        return;
    };
    let mut renderer = pollster::block_on(WhittedGpuRenderer::from_context_async(context))
        .expect("compile Ray-Traced");
    let camera = Camera::new(0.6, 0.45, 3.0, 42.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let map = shadow_map();
    let mirror = TrayMirror::new(-1.0, 0.5).expect("a valid mirror");
    let mut frame = |environment: EnvironmentSource<'_>| -> Vec<[u32; 3]> {
        let scene = scene(&camera, &planes, &material, environment);
        let prep = WhittedPrep::new(&scene, Fluorescence::none(), OPTIONS).expect("prep");
        let uploaded = renderer.prepare(&scene, &[], &prep).expect("upload");
        renderer
            .trace_chunk(&uploaded, 0, 24 * 16, 0, 1)
            .expect("GPU frame")
            .iter()
            .map(|p: &Vec3| p.to_array().map(f32::to_bits))
            .collect()
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let plain = preset.studio(1.0, 0.85, 0.95).with_backdrop(0.81);
        let attached = plain
            .with_tray_shadow(Some(&map))
            .with_tray_mirror(Some(mirror));
        assert_eq!(frame(attached), frame(plain), "{preset:?}");
    }
    let tent = LightingPreset::LightTent
        .studio(1.0, 0.85, 0.95)
        .with_backdrop(0.81);
    assert_ne!(
        frame(tent.with_tray_mirror(Some(mirror))),
        frame(tent),
        "the control: the light tent draws the mirror"
    );
}
