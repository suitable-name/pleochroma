use std::{
    task::{Context, Waker},
    time::Duration,
};

use glam::Vec3;

use super::super::{EventWavefrontRenderer, EwError, LivePassRequest};
use crate::{
    diag::{self, PrepareStep},
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::FrameScene,
        gpu::{event_wavefront::readback, test_support},
        gpu_backend::callback_watchdog as watchdog,
    },
};

#[test]
fn abandoning_real_ew_maps_retires_staging_binds_and_preparation() {
    let observation = watchdog::supervise(
        concat!(module_path!(), "::pending_ew_map_child"),
        "ew-map",
        Duration::from_secs(120),
        Duration::from_secs(90),
    );
    assert!(!observation.timed_out, "{observation:?}");
    assert!(observation.status.success(), "{observation:?}");
    if observation.events == ["adapter unavailable"] {
        test_support::skip_note(
            "abandoning_real_ew_maps_retires_staging_binds_and_preparation",
            "the child could not acquire an adapter",
        );
        return;
    }
    assert_eq!(observation.events, ["ordinary recovered", "live recovered"]);
}

#[test]
#[ignore = "spawned by the readback deadline test"]
fn pending_ew_map_child() {
    assert_eq!(watchdog::mode().as_deref(), Some("ew-map"));
    let Some(ctx) = test_support::context_or_skip("pending EW readback") else {
        watchdog::report("adapter unavailable");
        return;
    };
    let mut renderer = EventWavefrontRenderer::new(ctx);
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("fixed camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is built in");
    let scene = FrameScene {
        camera: &camera,
        width: 4,
        height: 4,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    };
    let live = LiveTiles::all(scene.width, scene.height, 4);
    let request = LivePassRequest {
        scene: &scene,
        tools: &[],
        live: &live,
        sample_offset: 1,
        spp: 2,
    };
    let mut sum = [Vec3::ZERO; 16];
    let mut half_b = [Vec3::ZERO; 16];

    abandon(
        renderer.accumulate(&scene, 1, 2, &mut sum),
        PrepareStep::FirstTrace,
    );
    assert_eq!(sum, [Vec3::ZERO; 16]);
    assert!(renderer.chunk_buffers.is_none());
    assert!(renderer.binds.is_none());
    assert_eq!(diag::prepare_progress().step, PrepareStep::Idle);
    pollster::block_on(renderer.accumulate(&scene, 1, 2, &mut sum)).expect("ordinary retry");
    assert!(sum.iter().any(|xyz| xyz.max_element() > 0.0));
    watchdog::report("ordinary recovered");

    sum.fill(Vec3::ZERO);
    abandon(
        renderer.accumulate_live_with_tools(request, &mut sum, &mut half_b),
        PrepareStep::Idle,
    );
    assert_eq!(sum, [Vec3::ZERO; 16]);
    assert_eq!(half_b, [Vec3::ZERO; 16]);
    assert_eq!(renderer.live.readback_state(), (false, false));
    assert!(renderer.chunk_buffers.is_none());
    assert!(renderer.binds.is_none());
    assert_eq!(diag::prepare_progress().step, PrepareStep::Idle);
    pollster::block_on(renderer.accumulate_live_with_tools(request, &mut sum, &mut half_b))
        .expect("live retry");
    assert!(sum.iter().any(|xyz| xyz.max_element() > 0.0));
    assert!(half_b.iter().any(|xyz| xyz.max_element() > 0.0));
    assert_eq!(renderer.live.readback_state(), (true, true));
    watchdog::report("live recovered");
}

fn abandon(pass: impl Future<Output = Result<(), EwError>>, step: PrepareStep) {
    readback::pause_next_map_for_test();
    let mut pass = Box::pin(pass);
    let mut cx = Context::from_waker(Waker::noop());
    assert!(pass.as_mut().poll(&mut cx).is_pending());
    assert!(readback::map_was_registered_for_test());
    assert_eq!(diag::prepare_progress().step, step);
    drop(pass);
}
