//! The reason a declined request carries: every entry answers with the reason of its own
//! request, and an earlier decline leaves nothing behind for a later one to report.

use std::sync::atomic::AtomicBool;

use glam::Vec3;

use super::{
    CacheTier, GpuAccumulate, GpuBackend, GpuPass, GpuPathCache, GpuSceneDecline, GpuSceneRef,
    GpuWarmFamilies, GpuWarmUp, GpuWorkLimits,
    backend::{
        DECLINE_CACHE_CONCAVE, DECLINE_DEVICE_LOST, DECLINE_FRAME_SIZE, DECLINE_NO_ADAPTER,
        DECLINE_REJECTED,
    },
    tests::{acquire_or_skip, spinel_scene},
    warm_plan::{StandInScene, WarmStep},
};
use crate::{
    geometry::{
        cuts::StandardGemCuts,
        tool::{GPU_MAX_TOOL_PRIMITIVES, ToolPrimitive},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, LightingPreset, build_plane_soa, surface::SurfaceScene},
    },
    renderer::{
        adaptive::LiveTiles,
        frame_scene::StoneExtras,
        gpu::frame::{
            DECLINE_INVALID, DECLINE_TOO_MANY_TOOLS, DECLINE_UNSUPPORTED, GpuFrameError,
            nothing_to_build,
        },
        path_cache::{BuildSettings, CacheOptions, PathCacheFrame},
    },
};

const SIDE: u32 = 8;

const fn pixels() -> usize {
    (SIDE * SIDE) as usize
}

/// Each entry returns the reason of its own request, also right after a different decline
/// of the same backend, and no decline touches the buffers.
#[test]
fn each_decline_returns_its_own_reason_after_a_different_earlier_decline() {
    let backend = GpuBackend::disabled();
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = spinel_scene(&camera, &planes, &material, SIDE, SIDE);
    let never_cancel = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; pixels()];
    let mut half_b = vec![Vec3::ZERO; pixels()];

    let no_adapter = backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
    assert_eq!(no_adapter, GpuAccumulate::Declined(DECLINE_NO_ADAPTER));

    backend.set_work_limits(GpuWorkLimits::WHITTED);
    let over_budget = backend.try_accumulate_cancellable(&scene, 0, 17, &mut accum, &never_cancel);
    let budget_reason = over_budget
        .decline_reason()
        .expect("the batch is over the budget");
    assert!(budget_reason.contains("dispatch budget"), "{budget_reason}");

    let live_for = |side: u32| LiveTiles::all(side, side, SIDE);
    let mut live_pass = |side: u32, tools: &[ToolPrimitive]| {
        backend.try_accumulate_geom_surface_live_cancellable(
            GpuPass {
                scene: &scene,
                tools,
                surface: &SurfaceScene::IDEAL,
                sample_offset: 0,
                spp: 1,
            },
            &live_for(side),
            &mut accum,
            &mut half_b,
            &never_cancel,
            &mut crate::optics::raytracer::FrameSolveReport::default(),
        )
    };
    let frame_size = live_pass(2 * SIDE, &[]);
    assert_eq!(frame_size, GpuAccumulate::Declined(DECLINE_FRAME_SIZE));
    let tools =
        vec![ToolPrimitive::ball(Vec3::new(0.2, 0.32, 0.1), 0.25); GPU_MAX_TOOL_PRIMITIVES + 1];
    let too_many_tools = live_pass(SIDE, &tools);
    assert_eq!(
        too_many_tools,
        GpuAccumulate::Declined(DECLINE_TOO_MANY_TOOLS)
    );

    let reasons = [
        DECLINE_NO_ADAPTER,
        budget_reason,
        DECLINE_FRAME_SIZE,
        DECLINE_TOO_MANY_TOOLS,
        DECLINE_DEVICE_LOST,
        DECLINE_REJECTED,
        DECLINE_UNSUPPORTED,
    ];
    for (index, reason) in reasons.iter().enumerate() {
        assert!(!reason.is_empty() && !reason.ends_with('.'), "{reason}");
        for other in &reasons[index + 1..] {
            assert_ne!(reason, other, "two causes share one reason");
        }
    }
    assert!(accum.iter().chain(&half_b).all(|p| *p == Vec3::ZERO));
}

/// A lost backend answers every entry with the lost reason, also right after a decline of
/// another cause.
#[test]
fn a_lost_backend_declines_with_the_lost_reason_on_every_entry() {
    let backend = GpuBackend::disabled();
    backend.mark_lost_for_test();
    assert!(backend.is_lost());
    assert!(!backend.try_recover());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = spinel_scene(&camera, &planes, &material, SIDE, SIDE);
    let never_cancel = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; pixels()];
    let mut half_b = vec![Vec3::ZERO; pixels()];
    let pass = || GpuPass {
        scene: &scene,
        tools: &[],
        surface: &SurfaceScene::IDEAL,
        sample_offset: 0,
        spp: 1,
    };

    let wrong_frame = backend.try_accumulate_geom_surface_live_cancellable(
        pass(),
        &LiveTiles::all(2 * SIDE, 2 * SIDE, SIDE),
        &mut accum,
        &mut half_b,
        &never_cancel,
        &mut crate::optics::raytracer::FrameSolveReport::default(),
    );
    assert_eq!(wrong_frame, GpuAccumulate::Declined(DECLINE_FRAME_SIZE));

    let plain = backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
    assert_eq!(plain, GpuAccumulate::Declined(DECLINE_DEVICE_LOST));
    let live = backend.try_accumulate_geom_surface_live_cancellable(
        pass(),
        &LiveTiles::all(SIDE, SIDE, SIDE),
        &mut accum,
        &mut half_b,
        &never_cancel,
        &mut crate::optics::raytracer::FrameSolveReport::default(),
    );
    assert_eq!(live, GpuAccumulate::Declined(DECLINE_DEVICE_LOST));
    assert!(accum.iter().chain(&half_b).all(|p| *p == Vec3::ZERO));
}

/// Which errors leave nothing to build. `Acquire` needs a real refusal of the driver; the match
/// without a wildcard arm holds it, and `false` is written there.
#[test]
fn an_error_that_leaves_a_kernel_missing_is_a_failure() {
    for (error, expected) in [
        (GpuFrameError::DeviceLost("x".into()), false),
        (GpuFrameError::Declined("x".into()), false),
        (GpuFrameError::InvalidRequest("x".into()), false),
        (
            GpuFrameError::SceneDeclined(GpuSceneDecline::BraggDensity),
            true,
        ),
        (GpuFrameError::TrayVariant, true),
        (GpuFrameError::LegacyWavefrontCollect, true),
        (GpuFrameError::UnsupportedEnvironment, true),
        (GpuFrameError::UnsupportedMaterial("x".into()), true),
        (GpuFrameError::LivePassUnavailable("x".into()), true),
        (
            GpuFrameError::DeviceLimits {
                needed: 9,
                available: 8,
            },
            true,
        ),
    ] {
        assert_eq!(nothing_to_build(&error), expected, "{error:?}");
    }
}

/// The ends of a warm-up step before the renderer is asked say whether a kernel is missing.
#[test]
fn a_warm_up_says_whether_a_kernel_is_missing() {
    let step = WarmStep {
        material: GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material"),
        tray: false,
    };
    let scene = StandInScene::new(&step);
    let warm = |backend: &GpuBackend, cancelled: bool| {
        scene.warm(
            backend,
            GpuWarmFamilies::default(),
            &AtomicBool::new(cancelled),
        )
    };
    let backend = GpuBackend::disabled();
    assert_eq!(
        warm(&backend, false),
        GpuWarmUp::Failed(DECLINE_NO_ADAPTER)
    );
    assert_eq!(warm(&backend, true), GpuWarmUp::Cancelled);
    backend.mark_lost_for_test();
    assert_eq!(
        warm(&backend, false),
        GpuWarmUp::Failed(DECLINE_DEVICE_LOST)
    );

    let bounded = GpuBackend::disabled();
    bounded.set_work_limits(GpuWorkLimits {
        max_frame_pixels: 16,
        ..GpuWorkLimits::WHITTED
    });
    assert_eq!(
        warm(&bounded, false),
        GpuWarmUp::NotNeeded("Frame exceeds the configured GPU memory budget")
    );

    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let empty = spinel_scene(&camera, &planes, &step.material, 0, SIDE);
    assert_eq!(
        GpuBackend::disabled().warm_pipelines_cancellable(
            &empty,
            &[],
            &SurfaceScene::IDEAL,
            GpuWarmFamilies::default(),
            &AtomicBool::new(false),
        ),
        GpuWarmUp::Failed(DECLINE_INVALID)
    );
}

/// What one request answered and whether it left its sentinel buffers alone.
type Answer = (GpuAccumulate, bool);

/// Runs a live pass whose tiles describe another frame and a cached pass of a stone with one
/// concave tool on `backend`, in either order, then a cached pass that nothing but the backend
/// itself can decline. Returns the live, the concave and that last answer.
fn live_and_cached_requests(backend: &GpuBackend, cached_first: bool) -> [Answer; 3] {
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let soa = build_plane_soa(&planes);
    let material = GemMaterial::new_custom("decline order glass", 1.6, 0.0, 0.0, [0.0; 3]);
    let scene = GpuSceneRef {
        interior_extent: None,
        camera: &camera,
        width: SIDE,
        height: SIDE,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment: LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        estimator: None,
    };
    let frame_scene = scene.frame();
    let options = CacheOptions {
        settings: BuildSettings {
            tile: SIDE,
            k_max: 8,
            ..BuildSettings::default()
        },
        ..CacheOptions::default()
    };
    let frame = PathCacheFrame::new(&frame_scene, &soa, StoneExtras::plain(), options)
        .expect("the stone may use the cache");
    let cache = GpuPathCache::new(&frame, CacheTier::Vram);
    let tools = [ToolPrimitive::ball(Vec3::new(0.2, 0.32, 0.1), 0.25)];
    let never_cancel = AtomicBool::new(false);
    let sentinel = Vec3::new(1.5, -2.5, 3.5);
    let request = |cached: bool, tools: &[ToolPrimitive], side: u32| -> Answer {
        let mut accum = vec![sentinel; pixels()];
        let mut half_b = vec![sentinel; pixels()];
        let pass = GpuPass {
            scene: &scene,
            tools,
            surface: &SurfaceScene::IDEAL,
            sample_offset: 0,
            spp: 1,
        };
        let live = LiveTiles::all(side, side, SIDE);
        let outcome = if cached {
            backend.try_accumulate_cached_live_cancellable(
                pass,
                &live,
                &cache,
                &mut accum,
                &mut half_b,
                &never_cancel,
            )
        } else {
            backend.try_accumulate_geom_surface_live_cancellable(
                pass,
                &live,
                &mut accum,
                &mut half_b,
                &never_cancel,
                &mut crate::optics::raytracer::FrameSolveReport::default(),
            )
        };
        let untouched = accum.iter().chain(&half_b).all(|p| *p == sentinel);
        (outcome, untouched)
    };
    let live_mismatch = || request(false, &[], 2 * SIDE);
    let cached_concave = || request(true, &tools, SIDE);
    let (live, concave) = if cached_first {
        let concave = cached_concave();
        (live_mismatch(), concave)
    } else {
        let live = live_mismatch();
        (live, cached_concave())
    };
    let last = request(true, &[], SIDE);
    backend.release_path_cache(&cache);
    [live, concave, last]
}

/// A cached decline right after a live decline of another cause, and
/// the reverse order, each return their own reason on the same backend and write nothing; a
/// cached request without either cause then answers with the backend's own. A reason kept from
/// the request before fails one of the two orders.
#[test]
fn a_cached_and_a_live_decline_each_keep_their_own_reason_in_either_order() {
    for cached_first in [false, true] {
        let backend = GpuBackend::disabled();
        assert_eq!(
            live_and_cached_requests(&backend, cached_first),
            [
                (GpuAccumulate::Declined(DECLINE_FRAME_SIZE), true),
                (GpuAccumulate::Declined(DECLINE_CACHE_CONCAVE), true),
                (GpuAccumulate::Declined(DECLINE_NO_ADAPTER), true),
            ],
            "cached first: {cached_first}"
        );
    }
}

/// On a backend with a device, the cached pass after both declines is
/// served and writes its buffers, in either order.
#[test]
fn a_cached_pass_after_a_live_and_a_cached_decline_is_served() {
    let Some(backend) =
        acquire_or_skip("a_cached_pass_after_a_live_and_a_cached_decline_is_served")
    else {
        return;
    };
    for cached_first in [false, true] {
        assert_eq!(
            live_and_cached_requests(&backend, cached_first),
            [
                (GpuAccumulate::Declined(DECLINE_FRAME_SIZE), true),
                (GpuAccumulate::Declined(DECLINE_CACHE_CONCAVE), true),
                (GpuAccumulate::Done, false),
            ],
            "cached first: {cached_first}"
        );
    }
}

/// A request the device rejects returns the rejected reason, the device stays in use, and
/// the next request is served.
#[test]
fn a_rejected_request_returns_the_rejected_reason_and_keeps_the_device() {
    let Some(backend) =
        acquire_or_skip("a_rejected_request_returns_the_rejected_reason_and_keeps_the_device")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = spinel_scene(&camera, &planes, &material, SIDE, SIDE);
    let never_cancel = AtomicBool::new(false);
    let mut accum = vec![Vec3::ZERO; pixels()];
    {
        let mutex = backend
            .renderer
            .as_ref()
            .expect("acquire_or_skip returns a backend with a renderer");
        mutex
            .lock()
            .expect("a fresh mutex")
            .context()
            .record_test_failure(format!(
                "{}injected validation error",
                crate::renderer::gpu::context::DECLINED_PREFIX
            ));
    }
    let rejected = backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
    assert_eq!(rejected, GpuAccumulate::Declined(DECLINE_REJECTED));
    assert!(!backend.is_lost());
    assert!(accum.iter().all(|p| *p == Vec3::ZERO));
    let served = backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
    assert_eq!(served, GpuAccumulate::Done);
}

/// A refusal the device records while a chunk's readback copy or map fails declines
/// the request and keeps the device; a recorded loss retires it. Reporting every failed exit as
/// a lost device switches the graphics card off for the refusals.
#[test]
fn a_failed_chunk_exit_retires_the_device_only_for_a_recorded_loss() {
    use crate::renderer::gpu::{context::DECLINED_PREFIX, frame::FaultedExit};

    let name = "a_failed_chunk_exit_retires_the_device_only_for_a_recorded_loss";
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let scene = spinel_scene(&camera, &planes, &material, SIDE, SIDE);
    let never_cancel = AtomicBool::new(false);
    let refused = format!("{DECLINED_PREFIX}injected refusal");
    let lost = "device lost (Unknown): test";
    for exit in [FaultedExit::Copy, FaultedExit::Map] {
        for (record, loses) in [(refused.as_str(), false), (lost, true)] {
            let Some(backend) = acquire_or_skip(name) else {
                return;
            };
            backend
                .renderer
                .as_ref()
                .expect("acquire_or_skip returns a backend with a renderer")
                .lock()
                .expect("a fresh mutex")
                .arm_exit_fault(exit, record);
            let mut accum = vec![Vec3::ZERO; pixels()];
            let failed =
                backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
            let reason = if loses {
                DECLINE_DEVICE_LOST
            } else {
                DECLINE_REJECTED
            };
            assert_eq!(failed, GpuAccumulate::Declined(reason), "{exit:?}");
            assert_eq!(backend.is_lost(), loses, "{exit:?}");
            assert!(accum.iter().all(|p| *p == Vec3::ZERO), "{exit:?}");
            if !loses {
                let served =
                    backend.try_accumulate_cancellable(&scene, 0, 1, &mut accum, &never_cancel);
                assert_eq!(served, GpuAccumulate::Done, "{exit:?}");
            }
        }
    }
}
