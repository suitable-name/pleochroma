//! Every Path-Traced way through the worker draws a tilted frame about its own camera: the
//! whole-frame trace over the request's kept threads, the sub-batch split between processor and
//! graphics card, and the live pass. The reference writes the sky axis from the orbit's
//! definition (`test_support::trace::sky_reference`).

use super::{
    SampleSpan,
    hybrid::{HybridBuffers, HybridInput, hybrid_trace_into},
};
use crate::{
    assets::TrayRef,
    test_support::{
        tilted_scene,
        trace::{assert_lit_about_the_viewer, trace_samples_with_gpu},
    },
};
use pleochroma::{optics::raytracer::LightingPreset, renderer::gpu_backend::GpuBackend};
use pleochroma_net::SceneState;
use std::sync::atomic::AtomicBool;

/// The two lightings whose zenith points to the viewer.
const VIEWER_LIGHTINGS: [LightingPreset; 2] = [LightingPreset::IsoHemisphere, LightingPreset::Aset];

/// The samples every test traces.
const SAMPLES: (u32, u32) = (0, 4);

/// Each viewer lighting seen at two tilts, ten degrees apart, as two requests of one process.
fn scenes() -> Vec<SceneState> {
    VIEWER_LIGHTINGS
        .into_iter()
        .flat_map(|preset| {
            [0.9, 0.9 - 10.0_f32.to_radians()].map(|pitch| SceneState {
                pitch,
                ..tilted_scene(preset)
            })
        })
        .collect()
}

/// Fails if the request's kit, its kept threads or the dispatch over it lights the
/// frame as fixed to the stone, or keeps the light of the earlier camera.
#[test]
fn a_whole_frame_request_is_lit_about_its_camera() {
    for scene in scenes() {
        let drawn =
            trace_samples_with_gpu(&GpuBackend::disabled(), &scene, SAMPLES.0, SAMPLES.1, 2);
        let what = format!("{:?} at {}", scene.lighting_preset, scene.pitch);
        assert_lit_about_the_viewer(&drawn, &scene, SAMPLES, &what);
    }
}

/// The sub-batch of the hybrid split, on the processor alone and split with a
/// stand-in for the graphics card. Fails if either share gets the light fixed to the stone.
#[test]
fn a_split_sub_batch_is_lit_about_its_camera() {
    let gpu = GpuBackend::disabled();
    let cancel = AtomicBool::new(false);
    for scene in scenes() {
        for share in [None, Some(0.5)] {
            let mut bufs = HybridBuffers::default();
            bufs.host_double = share.is_some();
            let mut frac = share;
            let input = HybridInput {
                scene: &scene,
                range: SampleSpan::new(SAMPLES.0, SAMPLES.1),
                threads: 2,
                cancel: &cancel,
                tray: TrayRef::default(),
                prepared: None,
                rows: None,
            };
            assert!(hybrid_trace_into(&gpu, input, &mut frac, &mut bufs).expect("a valid scene"));
            let what = format!(
                "{:?} at {}, GPU share {share:?}",
                scene.lighting_preset, scene.pitch
            );
            assert_lit_about_the_viewer(&bufs.sum, &scene, SAMPLES, &what);
        }
    }
}

/// The same request on the graphics card: its pixels are far nearer to the turned light
/// than to the light fixed to the stone. Fails if the card's upload keeps the axis over the
/// table.
#[cfg(feature = "gpu")]
#[test]
fn a_request_on_the_card_is_lit_about_its_camera() {
    use crate::test_support::{
        adapter::require_gpu,
        to_the_eye,
        trace::{picture_distance, sky_reference},
    };
    use glam::Vec3;

    let gpu = GpuBackend::acquire();
    if !require_gpu(
        gpu.adapter_label().is_some(),
        "a_request_on_the_card_is_lit_about_its_camera",
    ) {
        return;
    }
    for scene in scenes() {
        let drawn = trace_samples_with_gpu(&gpu, &scene, 0, 64, 2);
        let turned = sky_reference(&scene, to_the_eye(scene.yaw, scene.pitch), (0, 64));
        let fixed = sky_reference(&scene, Vec3::Y, (0, 64));
        let near = picture_distance(&drawn, &turned);
        let far = picture_distance(&drawn, &fixed);
        assert!(
            near < 0.5 * far,
            "{:?} at {}: {near} against {far}",
            scene.lighting_preset,
            scene.pitch
        );
        #[cfg(feature = "adaptive-sampling")]
        {
            use pleochroma::renderer::adaptive::LiveTiles;
            use pleochroma_net::messages::gather_live;

            let live = LiveTiles::all(scene.width, scene.height, 8);
            let zeros = vec![Vec3::ZERO; turned.len()];
            let in_tile_order = |frame: &[Vec3]| -> Vec<Vec3> {
                gather_live(&live, frame, &zeros)
                    .into_iter()
                    .map(|(sum, _)| sum)
                    .collect()
            };
            let never = AtomicBool::new(false);
            let tray = TrayRef::default();
            let pass: Vec<Vec3> =
                super::live::trace_live_pass(&gpu, &scene, &live, (0, 64), 2, &never, tray)
                    .expect("not cancelled")
                    .into_iter()
                    .map(|(sum, _)| sum)
                    .collect();
            let near = picture_distance(&pass, &in_tile_order(&turned));
            let far = picture_distance(&pass, &in_tile_order(&fixed));
            assert!(near < 0.5 * far, "live pass: {near} against {far}");
        }
    }
}

/// The live pass over its tiles. Fails if it lights a tile as fixed to the stone.
#[cfg(feature = "adaptive-sampling")]
#[test]
fn a_live_pass_is_lit_about_its_camera() {
    use crate::test_support::{
        to_the_eye,
        trace::{picture_distance, sky_reference},
    };
    use glam::Vec3;
    use pleochroma::renderer::adaptive::LiveTiles;
    use pleochroma_net::messages::gather_live;

    let never = AtomicBool::new(false);
    for scene in scenes() {
        let live = LiveTiles::all(scene.width, scene.height, 8);
        let zeros = vec![Vec3::ZERO; (scene.width * scene.height) as usize];
        let in_tile_order = |axis| -> Vec<Vec3> {
            let frame = sky_reference(&scene, axis, SAMPLES);
            gather_live(&live, &frame, &zeros)
                .into_iter()
                .map(|(sum, _)| sum)
                .collect()
        };
        let want = in_tile_order(to_the_eye(scene.yaw, scene.pitch));
        let fixed = in_tile_order(Vec3::Y);
        let drawn: Vec<Vec3> = super::live::trace_live_pass(
            &GpuBackend::disabled(),
            &scene,
            &live,
            SAMPLES,
            2,
            &never,
            TrayRef::default(),
        )
        .expect("not cancelled")
        .into_iter()
        .map(|(sum, _)| sum)
        .collect();
        let total: f32 = want.iter().copied().map(Vec3::element_sum).sum();
        assert!(picture_distance(&drawn, &want) <= 1e-3 * total);
        assert!(
            picture_distance(&want, &fixed) > 1e-2 * total,
            "premise: the light shows the turn"
        );
    }
}
