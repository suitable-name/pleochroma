//! The scene's environment and lighting: HDR maps, surface glare, the lit backdrop and the
//! turn of the viewer lightings about the camera.

use super::*;
use crate::{
    protocol::{FromWorker, PROTOCOL_VERSION, ToWorker, WorkerRole},
    render::handle_trace_chunk,
    worker::WorkerHandler,
};
use glam::Vec3;
use pleochroma::{
    color::metrics::metric_sky,
    optics::fluorescence::Fluorescence,
    renderer::{
        engine::{EngineSpec, RayOptions, RenderEngine},
        frame_scene::SampleRange,
        whitted::{WhittedPrep, whitted_pixels_interleaved_geom},
    },
};
// The GPU modules are in this crate's native dev-dependency only.
#[cfg(not(target_arch = "wasm32"))]
use pleochroma::renderer::{
    gpu::event_wavefront::compare::compare_frames,
    gpu_backend::{GpuAccumulate, whitted::WhittedGpuBackend},
};

#[test]
fn an_hdr_scene_shares_the_map_and_needs_it() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let map = Arc::new(EnvironmentMap::uniform(8, 4, [0.5, 0.4, 0.3]));
    let mut spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 4,
        width: 4,
        height: 4,
        hdr_id: Some(7),
    };
    assert_eq!(
        OwnedScene::build(&spec, None).err(),
        Some(SceneError::MissingHdr { id: 7 })
    );
    let scene = OwnedScene::build(&spec, Some(Arc::clone(&map))).expect("builds with its map");
    assert_environment_eq(
        scene.frame_scene().environment,
        EnvironmentSource::hdr(&map),
    );

    // The map is lit at the spec's plain exposure (a map is its own light: never metered).
    spec.lighting.exposure = 2.5;
    let exposed = OwnedScene::build(&spec, Some(Arc::clone(&map))).expect("builds");
    assert_environment_eq(
        exposed.frame_scene().environment,
        EnvironmentSource::hdr_at(&map, 2.5),
    );

    // A map handed to a studio scene is ignored.
    spec.hdr_id = None;
    let studio = OwnedScene::build(&spec, Some(map)).expect("builds");
    assert_environment_eq(
        studio.frame_scene().environment,
        spec.lighting.studio_environment(),
    );
}

/// At the default surface glare (`1.0`) the environment is the unscaled one, and a traced
/// frame matches it bit for bit.
#[test]
fn the_default_surface_glare_is_the_old_scene_bit_for_bit() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let spec = SceneSpec {
        planes: planes_to_data(&planes),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: 0.6,
            pitch: 0.35,
            distance: 4.2,
        },
        lighting: LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        ),
        max_bounces: 6,
        width: 12,
        height: 8,
        hdr_id: None,
    };
    assert_eq!(spec.lighting.surface_glare.to_bits(), 1.0f32.to_bits());
    let new = OwnedScene::build(&spec, None).expect("builds");
    // The unscaled environment, at the metered exposure the spec renders with.
    let old_env = LightingPreset::LightTent
        .studio(spec.lighting.metered_exposure(), 0.4, 0.35)
        .with_backdrop(Backdrop::Grey.resolve(LightingPreset::LightTent, 0.4, 0.35))
        .with_head_shadow(16.0);
    assert_eq!(new.frame_scene().environment.surface_glare(), 1.0);
    let old_frame = FrameScene {
        environment: old_env,
        ..new.frame_scene()
    };
    assert_eq!(trace_bits(&new.frame_scene()), trace_bits(&old_frame));
}

/// A dialled-in glare reaches the built environment, clamped; 0 % differs from the
/// default; an HDR scene ignores it.
#[test]
fn the_surface_glare_reaches_the_environment() {
    let spec = |glare: f32| {
        LightingSpec::new(
            LightingPreset::LightTent,
            1.0,
            0.4,
            0.35,
            Backdrop::Grey,
            16.0,
        )
        .with_surface_glare(glare)
    };
    assert_eq!(spec(0.0).studio_environment().surface_glare(), 0.0);
    assert_eq!(spec(0.35).studio_environment().surface_glare(), 0.35);
    assert_eq!(spec(-4.0).studio_environment().surface_glare(), 0.0);
    assert_eq!(spec(9.0).studio_environment().surface_glare(), 1.0);
    assert_ne!(
        spec(0.0).studio_environment().surface_glare(),
        spec(1.0).studio_environment().surface_glare()
    );
    // The head shadow survives the glare call (the desktop's call order).
    let EnvironmentSource::Studio {
        surface_glare,
        head_shadow_deg,
        ..
    } = spec(0.5).studio_environment()
    else {
        panic!("a studio spec builds a studio environment");
    };
    assert_eq!(surface_glare, 0.5);
    assert_eq!(head_shadow_deg, 16.0);
}

/// The tray the browser renders is lit by the spec's own preset and pose: the same
/// white backdrop carries a different radiance under a different rig, and As Lit
/// carries none.
#[test]
fn the_backdrop_follows_the_specs_preset_and_pose() {
    let radiance = |preset: LightingPreset, backdrop: Backdrop| {
        let EnvironmentSource::Studio { backdrop, .. } =
            LightingSpec::new(preset, 1.0, 0.4, 0.35, backdrop, 16.0).studio_environment()
        else {
            panic!("a studio environment");
        };
        backdrop
    };
    let tent = radiance(LightingPreset::LightTent, Backdrop::White);
    assert_eq!(
        tent.to_bits(),
        Backdrop::White
            .resolve(LightingPreset::LightTent, 0.4, 0.35)
            .to_bits()
    );
    assert!(tent > 0.0);
    assert_ne!(
        tent.to_bits(),
        radiance(LightingPreset::DaylightDome, Backdrop::White).to_bits()
    );
    assert_eq!(radiance(LightingPreset::LightTent, Backdrop::AsLit), 0.0);
}

/// The two lightings whose zenith points to the viewer.
const VIEWER_LIGHTINGS: [LightingPreset; 2] = [LightingPreset::IsoHemisphere, LightingPreset::Aset];

/// The camera yaw of the tilted scenes.
const YAW: f32 = 0.6;

/// The camera pitch `degrees` away from table up.
fn tilted_by(degrees: f32) -> f32 {
    std::f32::consts::FRAC_PI_2 - degrees.to_radians()
}

/// The unit direction from the stone to the eye of the orbit camera at `yaw` and `pitch`,
/// written from the orbit's definition. It is the camera's `-forward`.
fn to_the_eye(yaw: f32, pitch: f32) -> Vec3 {
    Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    )
}

/// A small diamond frame under `preset`, seen at [`YAW`] and `pitch`.
fn seen_at(preset: LightingPreset, pitch: f32) -> SceneSpec {
    SceneSpec {
        planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
        finishes: FinishSpec::AllPolished,
        material: MaterialSpec::catalogue("Diamond"),
        camera: CameraSpec {
            yaw: YAW,
            pitch,
            distance: 4.2,
        },
        lighting: LightingSpec::new(preset, 1.0, 0.4, 0.35, Backdrop::AsLit, 16.0),
        max_bounces: 6,
        width: 16,
        height: 16,
        hdr_id: None,
    }
}

fn built(spec: &SceneSpec) -> OwnedScene {
    OwnedScene::build(spec, None).expect("builds")
}

fn assert_axis(scene: &OwnedScene, expected: Vec3, what: &str) {
    for frame in [scene.frame_scene(), scene.ray_frame_scene()] {
        let axis = frame.environment.sky_axis();
        assert!(
            (axis - expected).length() < 1e-6,
            "{what}: {axis} against {expected}"
        );
    }
}

/// The built scene's light has its zenith at the viewer under the Grading tray
/// and in the Contrast view, at two tilts and a table-down pose, and over the table under
/// every other preset tried and with an HDR map. Fails if `build` stores the unturned light,
/// turns it about another direction or turns a light that describes a room.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    for preset in VIEWER_LIGHTINGS {
        for pitch in [tilted_by(40.0), tilted_by(10.0), -0.9] {
            let expected = to_the_eye(YAW, pitch);
            assert!((expected - Vec3::Y).length() > 0.1, "premise: tilted");
            assert_axis(
                &built(&seen_at(preset, pitch)),
                expected,
                &format!("{preset:?} at {pitch}"),
            );
        }
    }
    for preset in [LightingPreset::LightTent, LightingPreset::Daylight] {
        assert_axis(
            &built(&seen_at(preset, tilted_by(40.0))),
            Vec3::Y,
            &format!("{preset:?}"),
        );
    }
    let map = Arc::new(EnvironmentMap::uniform(8, 4, [0.5, 0.4, 0.3]));
    let mut spec = seen_at(LightingPreset::IsoHemisphere, tilted_by(40.0));
    spec.hdr_id = Some(7);
    let panorama = OwnedScene::build(&spec, Some(map)).expect("builds with its map");
    assert_axis(&panorama, Vec3::Y, "HDR map");
}

/// `environment` with `axis` written into its sky axis.
fn about(mut environment: EnvironmentSource<'_>, axis: Vec3) -> EnvironmentSource<'_> {
    if let EnvironmentSource::Studio {
        ref mut sky_axis, ..
    } = environment
    {
        *sky_axis = axis;
    }
    environment
}

/// `spec`'s frame traced on the CPU by `engine` with its zenith written to `axis`, from the
/// description fixed to the stone and not from the built scene's light.
fn reference(spec: &SceneSpec, axis: Vec3, engine: EngineSpec) -> Vec<Vec3> {
    let scene = built(spec);
    let frame = FrameScene {
        environment: about(spec.lighting.studio_environment(), axis),
        ..scene.frame_scene()
    };
    let soa = build_plane_soa(frame.planes);
    if engine.is_ray() {
        let prep =
            WhittedPrep::new(&frame, Fluorescence::none(), engine.ray).expect("a supported scene");
        let taps = SampleRange::new(0, u32::from(engine.ray.aa_taps));
        return whitted_pixels_interleaved_geom(&frame, &[], &soa, &prep, 0, 1, taps);
    }
    trace_pixels_interleaved(&frame, &soa, 0, 1, 0, 4).expect("a valid frame")
}

fn distance(a: &[Vec3], b: &[Vec3]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter()
        .zip(b)
        .map(|(a, b)| (*a - *b).abs().element_sum())
        .sum()
}

/// `drawn` is the frame with its zenith at `turned`, and not the one fixed to the stone.
fn assert_draws_the_turned_sky(
    drawn: &[Vec3],
    spec: &SceneSpec,
    turned: Vec3,
    engine: EngineSpec,
    what: &str,
) {
    let want = reference(spec, turned, engine);
    let fixed = reference(spec, Vec3::Y, engine);
    let total: f32 = want.iter().copied().map(Vec3::element_sum).sum();
    assert!(total > 0.0, "{what}: premise: a lit picture");
    let off = distance(drawn, &want);
    assert!(off <= 1e-3 * total, "{what}: {off} of {total}");
    let stale = distance(&want, &fixed);
    assert!(stale > 1e-2 * total, "{what}: premise: {stale} of {total}");
}

const fn ray_engine() -> EngineSpec {
    EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    }
}

/// The pixels of both CPU engines, through the chunk entry of the Workers and of the
/// phone. Fails if a backend reads the light fixed to the stone although the scene stores the
/// turned one.
#[test]
fn a_tilted_frame_draws_the_turned_sky() {
    for preset in VIEWER_LIGHTINGS {
        let spec = seen_at(preset, tilted_by(40.0));
        let eye = to_the_eye(YAW, tilted_by(40.0));
        for engine in [EngineSpec::default(), ray_engine()] {
            let mut scene = built(&spec);
            scene.set_engine(engine).expect("a supported engine");
            let samples = if engine.is_ray() {
                u32::from(engine.ray.aa_taps)
            } else {
                4
            };
            let drawn = handle_trace_chunk(&scene, scene.plane_soa(), 0, 1, 0, samples)
                .expect("a valid frame");
            assert_draws_the_turned_sky(&drawn, &spec, eye, engine, &format!("{preset:?}"));
        }
    }
}

/// A camera turned by 10 degrees gives a new scene with no preparation kept,
/// and its preparation has the turned axis. Fails if a preparation survives the turn.
#[test]
fn a_turned_camera_prepares_again() {
    let mut first = built(&seen_at(LightingPreset::IsoHemisphere, tilted_by(40.0)));
    first.set_engine(ray_engine()).expect("a supported engine");
    let first_axis = first.whitted_prep().expect("prepares").sky_axis();
    assert!((first_axis - to_the_eye(YAW, tilted_by(40.0))).length() < 1e-6);

    let mut turned = built(&seen_at(LightingPreset::IsoHemisphere, tilted_by(50.0)));
    assert!(turned.ray_prep.get().is_none(), "nothing is carried over");
    turned.set_engine(ray_engine()).expect("a supported engine");
    let prep = turned.whitted_prep().expect("prepares");
    let expected = to_the_eye(YAW, tilted_by(50.0));
    assert!((prep.sky_axis() - expected).length() < 1e-6);
    assert!(prep.is_for(&turned.ray_frame_scene().environment));
    assert!(!prep.is_for(&first.ray_frame_scene().environment));
}

fn traced_by_worker(worker: &mut WorkerHandler, scene_id: u64, samples: u32) -> Vec<Vec3> {
    let reply = worker.handle(
        ToWorker::TraceChunk {
            scene_id,
            first_pixel: 0,
            stride: 1,
            sample_offset: 0,
            spp: samples,
        },
        &|| 0.0,
    );
    let Some(FromWorker::ChunkResult { sums, .. }) = reply else {
        panic!("missing chunk: {reply:?}");
    };
    sums.into_iter().map(Vec3::from_array).collect()
}

/// The camera update path of the browser. A Worker gets a scene, then the same scene
/// with the camera turned by 10 degrees and back, and draws each about its own camera, as a
/// scene built fresh does. Fails if the Worker keeps an earlier light or preparation.
#[test]
fn a_worker_draws_each_camera_under_its_own_sky() {
    for engine in [EngineSpec::default(), ray_engine()] {
        let mut worker = WorkerHandler::new();
        worker.handle(
            ToWorker::Init {
                protocol_version: PROTOCOL_VERSION,
                role: WorkerRole::Render,
                worker_index: 0,
            },
            &|| 0.0,
        );
        for (scene_id, degrees) in [(1, 40.0), (2, 50.0), (3, 40.0)] {
            let pitch = tilted_by(degrees);
            let spec = seen_at(LightingPreset::Aset, pitch);
            let set = ToWorker::SetScene {
                scene_id,
                spec: spec.clone(),
            };
            assert_eq!(worker.handle(set, &|| 0.0), None);
            let set = ToWorker::SetEngine { scene_id, engine };
            assert_eq!(worker.handle(set, &|| 0.0), None);
            let drawn = traced_by_worker(&mut worker, scene_id, 4);
            let mut fresh = built(&spec);
            fresh.set_engine(engine).expect("a supported engine");
            let direct = handle_trace_chunk(&fresh, fresh.plane_soa(), 0, 1, 0, 4);
            assert_eq!(
                direct.expect("a valid frame"),
                drawn,
                "warmed against fresh"
            );
            let eye = to_the_eye(YAW, pitch);
            assert_draws_the_turned_sky(&drawn, &spec, eye, engine, &format!("{degrees}"));
        }
    }
}

/// The calls of the browser's cached Ray-Traced upload (`ray_frame_scene`, the tools
/// and the scene's preparation), on a device. Fails if what is uploaded is the light fixed to
/// the stone.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn the_ray_upload_of_a_built_scene_draws_the_turned_sky() {
    let (gpu, decline) = WhittedGpuBackend::acquire_with_diagnostics();
    if let Some(reason) = decline {
        let required = std::env::var("PLEOCHROMA_REQUIRE_GPU").is_ok_and(|value| value == "1");
        assert!(!required, "PLEOCHROMA_REQUIRE_GPU=1 but {reason}");
        pleochroma_vault::test_designs::report_skip(&format!(
            "the_ray_upload_of_a_built_scene_draws_the_turned_sky: {reason}"
        ));
        return;
    }
    for degrees in [40.0, 50.0] {
        let pitch = tilted_by(degrees);
        let spec = seen_at(LightingPreset::Aset, pitch);
        let mut scene = built(&spec);
        scene.set_engine(ray_engine()).expect("a supported engine");
        let upload = gpu
            .prepare_cancellable(
                &scene.ray_frame_scene(),
                scene.tools(),
                scene.whitted_prep().expect("prepares"),
                &|| false,
            )
            .expect("uploads");
        let mut drawn = vec![Vec3::ZERO; 16 * 16];
        let outcome = gpu.try_accumulate_prepared_cancellable(&upload, 0, 4, &mut drawn, &|| false);
        assert_eq!(outcome, GpuAccumulate::Done);
        let turned = reference(&spec, to_the_eye(YAW, pitch), ray_engine());
        let fixed = reference(&spec, Vec3::Y, ray_engine());
        // The device and the processor are two compilations of one arithmetic (WGSL cannot
        // forbid fused products), so the rounding rule of the frame comparison holds and not
        // the golden one, which is for two kernels of the same WGSL.
        let near = compare_frames(&drawn, &turned, 4);
        assert!(near.rounding_passed(drawn.len()), "{degrees}: {near:?}");
        let far = compare_frames(&drawn, &fixed, 4);
        assert!(
            !far.rounding_passed(drawn.len()),
            "{degrees}: the fixed light would pass: {far:?}"
        );
    }
}

/// The optical image's light stays fixed to the stone, and the figures' sky does not
/// depend on the turn. Fails if `optical_environment` hands out the turned light, or if the
/// figures' sky follows the axis of the description.
#[test]
fn the_optical_image_and_the_figures_do_not_see_the_turned_light() {
    for preset in VIEWER_LIGHTINGS {
        let scene = built(&seen_at(preset, tilted_by(40.0)));
        let picture = scene.frame_scene().environment;
        let optical = scene.optical_environment(YAW);
        assert!((picture.sky_axis() - Vec3::Y).length() > 0.5, "premise");
        assert_eq!(optical.sky_axis(), Vec3::Y, "{preset:?}");
        let figures = metric_sky(&picture);
        assert!(figures.is_some(), "premise: {preset:?} has figures");
        assert_eq!(figures, metric_sky(&optical), "{preset:?}");
    }
}
