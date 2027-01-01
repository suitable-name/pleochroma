//! Both phone backends draw the turned sky of the built scene: the pixels each of them gives
//! under a tilted camera are those of the sky with its zenith at the viewer.

use super::{BackendManager, TraceBackend};
use crate::settings::RenderBackend;
use glam::Vec3;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence,
        raytracer::{EnvironmentSource, LightingPreset},
    },
    render_setup::Backdrop,
    renderer::{
        cpu_frame::trace_pixels_interleaved,
        engine::{EngineSpec, RayOptions, RenderEngine},
        frame_scene::{FrameScene, SampleRange},
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
use pleochroma_web_core::{
    render::ChunkRange,
    scene::{
        CameraSpec, FinishSpec, LightingSpec, MaterialSpec, OwnedScene, SceneSpec, planes_to_data,
    },
};
use std::sync::atomic::AtomicBool;

const YAW: f32 = 0.6;

/// The camera pitch `degrees` away from table up.
fn pitch(degrees: f32) -> f32 {
    std::f32::consts::FRAC_PI_2 - degrees.to_radians()
}

/// The unit direction from the stone to the eye, written from the orbit's definition.
fn to_the_eye(degrees: f32) -> Vec3 {
    let pitch = pitch(degrees);
    Vec3::new(
        pitch.cos() * YAW.sin(),
        pitch.sin(),
        pitch.cos() * YAW.cos(),
    )
}

/// A diamond in the Contrast view, whose colored zones move far with the zenith.
fn spec(degrees: f32) -> SceneSpec {
    SceneSpec {
        planes: planes_to_data(&pleochroma::geometry::StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: YAW,
            pitch: pitch(degrees),
            distance: 4.2,
        },
        lighting: LightingSpec::new(LightingPreset::Aset, 1.0, 0.4, 0.35, Backdrop::AsLit, 16.0),
        max_bounces: 6,
        width: 32,
        height: 24,
        hdr_id: None,
    }
}

fn scene(degrees: f32, ray: bool) -> OwnedScene {
    let mut scene = OwnedScene::build(&spec(degrees), None).expect("builds");
    if ray {
        scene
            .set_engine(EngineSpec {
                engine: RenderEngine::RayTraced,
                ray: RayOptions {
                    aa_taps: 4,
                    fire: false,
                },
            })
            .expect("a supported engine");
    }
    scene
}

const fn range(ray: bool) -> ChunkRange {
    ChunkRange {
        first_pixel: 0,
        stride: 1,
        sample_offset: 0,
        spp: if ray { 4 } else { 16 },
    }
}

/// The frame of `scene` traced on the CPU with its zenith written to `axis`, from the
/// description fixed to the stone and not from the built scene's light.
fn reference(scene: &OwnedScene, axis: Vec3) -> Vec<Vec3> {
    // The lighting settings are the same for every camera of these tests.
    let mut environment = spec(0.0).lighting.studio_environment();
    if let EnvironmentSource::Studio {
        ref mut sky_axis, ..
    } = environment
    {
        *sky_axis = axis;
    }
    let frame = FrameScene {
        environment,
        ..scene.frame_scene()
    };
    let engine = scene.engine();
    let range = range(engine.is_ray());
    if engine.is_ray() {
        let prep =
            WhittedPrep::new(&frame, Fluorescence::none(), engine.ray).expect("a supported scene");
        let taps = SampleRange::new(range.sample_offset, range.spp);
        return whitted_pixels_interleaved_geom(&frame, &[], scene.plane_soa(), &prep, 0, 1, taps);
    }
    trace_pixels_interleaved(
        &frame,
        scene.plane_soa(),
        0,
        1,
        range.sample_offset,
        range.spp,
    )
    .expect("a valid frame")
}

fn distance(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a - *b).abs().element_sum())
        .sum()
}

/// `drawn` is closer to the turned sky than to the fixed one by at least four to one.
fn assert_draws_the_turned_sky(scene: &OwnedScene, degrees: f32, drawn: &[Vec3], what: &str) {
    let turned = reference(scene, to_the_eye(degrees));
    let fixed = reference(scene, Vec3::Y);
    let total: f32 = turned.iter().copied().map(Vec3::element_sum).sum();
    let apart = distance(&turned, &fixed);
    assert!(
        total > 0.0 && apart > 0.05 * total,
        "{what}: premise: {apart} of {total}"
    );
    let off = distance(drawn, &turned);
    assert!(off < 0.25 * apart, "{what}: {off} against {apart}");
}

fn draw(
    manager: &BackendManager,
    backend: &TraceBackend,
    scene: &OwnedScene,
    epoch: u64,
) -> Vec<Vec3> {
    manager
        .trace(
            backend,
            scene,
            range(scene.engine().is_ray()),
            &AtomicBool::new(false),
            &|| false,
            epoch,
        )
        .traced()
        .expect("a traced frame")
}

/// The CPU backend of the phone, both engines. Fails if it traces the light fixed to
/// the stone.
#[test]
fn the_phones_cpu_backend_draws_the_turned_sky() {
    for (epoch, ray) in [(1, false), (2, true)] {
        let scene = scene(40.0, ray);
        let manager = BackendManager::new();
        manager.select(RenderBackend::DeviceCpu);
        manager.begin(epoch);
        let backend = manager.prepare(&scene, epoch).expect("prepares");
        assert!(matches!(backend, TraceBackend::Cpu));
        let drawn = draw(&manager, &backend, &scene, epoch);
        assert_draws_the_turned_sky(&scene, 40.0, &drawn, &format!("CPU, ray {ray}"));
    }
}

/// The two device GPU backends of the phone, the event wavefront and the Ray-Traced
/// kernel, at what they upload and dispatch themselves. Fails if one of them submits the
/// light fixed to the stone, or if a device that has drawn one camera keeps its sky for the
/// next.
#[cfg(feature = "device-gpu")]
#[test]
fn the_phones_gpu_backends_draw_the_turned_sky() {
    for ray in [false, true] {
        // One manager for three cameras: the second and third find the device warmed.
        let manager = BackendManager::new();
        for (epoch, degrees) in [(1, 40.0), (2, 50.0), (3, 40.0)] {
            let scene = scene(degrees, ray);
            manager.begin(epoch);
            let backend = manager.prepare(&scene, epoch).expect("prepares");
            if !backend.is_gpu() {
                let reason = manager.report();
                let required =
                    std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1");
                assert!(!required, "PLEOCHROMA_REQUIRE_GPU=1 but {reason}");
                pleochroma_vault::test_designs::report_skip(&format!(
                    "the_phones_gpu_backends_draw_the_turned_sky: {reason}"
                ));
                break;
            }
            let drawn = draw(&manager, &backend, &scene, epoch);
            let report = manager.report();
            assert!(report.starts_with("Device GPU"), "{report}");
            assert_draws_the_turned_sky(&scene, degrees, &drawn, &report);
        }
    }
}
