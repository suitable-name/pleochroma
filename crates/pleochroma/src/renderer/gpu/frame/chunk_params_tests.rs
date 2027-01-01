//! Test of the transport parameters the megakernel path uploads for a chunk.

use glam::Vec3;

use super::{
    ChunkFrameState, GpuFrameScene,
    dispatch::{build_chunk_params, environment_params},
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, Estimator, LightingPreset, MAX_TRACER_BOUNCES},
    },
};

/// A megakernel chunk's uniform carries the sky axis of the description it is handed,
/// at offset 128, for the turned and for the unturned lighting. Fails if the production fill
/// leaves the default or turns the description itself.
#[test]
fn megakernel_chunk_params_carry_the_sky_axis() {
    // The axis of a camera looking along -(2, 3, 6)/7 is (2, 3, 6)/7: 4 + 9 + 36 = 49.
    let forward = -Vec3::new(2.0, 3.0, 6.0) / 7.0;
    let tray = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    for (environment, expected) in [
        (
            tray.for_viewer(forward),
            [2.0_f32 / 7.0, 3.0 / 7.0, 6.0 / 7.0, 0.0],
        ),
        (tray, [0.0, 1.0, 0.0, 0.0]),
    ] {
        let inputs = super::dispatch::FrameParamInputs::for_check(environment, Vec3::ONE, 8, 0);
        let params = super::dispatch::frame_params(&inputs, 0, 64);
        let bytes = bytemuck::bytes_of(&params);
        for (lane, want) in expected.into_iter().enumerate() {
            let at = 128 + 4 * lane;
            let got = f32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"));
            assert!(
                (got - want).abs() < 1e-6,
                "lane {lane}: {got} against {want}"
            );
        }
    }
}

/// The transport parameters of a megakernel chunk limit the bounce count to
/// the tracer maximum, whatever the scene asks for; a count under the limit is kept. The builder
/// is the production `build_chunk_params`, so a literal fill of the struct or a write of the
/// field after `GpuTransportParams::new` fails here.
#[test]
fn megakernel_chunk_params_limit_the_bounce_count() {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    const { assert!(MAX_TRACER_BOUNCES > 7, "7 bounces are under the limit") };
    for (asked, expected) in [
        (u32::MAX, MAX_TRACER_BOUNCES),
        (MAX_TRACER_BOUNCES + 1, MAX_TRACER_BOUNCES),
        (MAX_TRACER_BOUNCES, MAX_TRACER_BOUNCES),
        (7, 7),
    ] {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: asked,
            environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        };
        let (
            env_mode,
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            use_d65,
            model,
            backdrop,
        ) = environment_params(scene.environment);
        let state = ChunkFrameState {
            scene,
            packed_len: planes.len(),
            tool_count: 0,
            pipeline_class: 1,
            sample_offset: 0,
            spp: 1,
            env_mode,
            temp_k,
            spot_mult,
            exposure,
            light_yaw,
            light_pitch,
            white_balance: Vec3::ONE,
            use_d65,
            studio_model: model,
            backdrop,
            estimator: Estimator::Branching,
            ideal_surface: true,
        };
        let params = build_chunk_params(&state, 0, 64);
        assert_eq!(params.max_bounces, expected, "asked for {asked}");
    }
}
