//! Every pass of a device uses one upload of an HDR map, from the device's
//! `HdrEnvCache`.
//!
//! Needs an adapter: each test acquires its own renderer through
//! [`renderer_or_skip`](crate::renderer::gpu::merge_tests::renderer_or_skip), which skips with a
//! note without one, or fails under `PLEOCHROMA_REQUIRE_GPU=1`.

use std::sync::Arc;

use glam::Vec3;

use super::GpuFrameScene;
use crate::{
    geometry::{GpuFacetPlane, cuts::StandardGemCuts},
    optics::{
        materials::GemMaterial,
        raytracer::{Camera, EnvironmentSource, LightingPreset},
    },
    renderer::{
        env_map::EnvironmentMap,
        env_map_gpu::hdr_env_storage_bytes,
        frame_scene::FrameScene,
        gpu::{
            event_wavefront::EventWavefrontRenderer, hdr_env_cache::HdrEnvCache,
            merge_tests::renderer_or_skip,
        },
    },
};

/// A failed initial map never enters the shared cache. Retrying either a real map
/// or a studio placeholder must report the upload error again, never a cache hit.
#[test]
fn a_destroyed_device_never_caches_a_failed_environment_upload() {
    use crate::renderer::gpu::hdr_env_cache::HdrError;

    let Some(renderer) =
        renderer_or_skip("a_destroyed_device_never_caches_a_failed_environment_upload")
    else {
        return;
    };
    let ctx = &renderer.ctx;
    let cache = &ctx.hdr_env_cache;
    let previous = EnvironmentMap::uniform(8, 4, [0.5; 3]);
    let first = cache.map(&ctx.device, &previous).expect("warm the cache");
    let held = Arc::downgrade(&first);
    drop(first);
    let map = EnvironmentMap::uniform(8, 4, [0.25; 3]);
    let studio = LightingPreset::Daylight.studio(1.0, 0.4, 0.35);
    ctx.device.destroy();
    for environment in [EnvironmentSource::hdr(&map), studio] {
        for _ in 0..2 {
            assert!(matches!(
                cache.environment(&ctx.device, environment),
                Err(HdrError::Upload(_))
            ));
        }
    }
    let original = held
        .upgrade()
        .expect("failed uploads kept the previous entry");
    let again = cache
        .map(&ctx.device, &previous)
        .expect("previous cache hit");
    assert!(Arc::ptr_eq(&original, &again));
    assert_eq!(cache.uploads(), 1, "only the warm-up upload succeeded");
}

/// A failed upload of the self-check constructors is a typed error, not
/// an `expect` panic: `HdrEnvGpuData::upload` and `dummy` return the `UploadError`, a self-check
/// turns it into a failed check, and `build_hdr_env` declines the pass.
#[test]
fn a_failed_environment_upload_is_a_typed_decline_not_a_panic() {
    use crate::renderer::{
        env_map_gpu::HdrEnvGpuData,
        gpu::{frame::scene_buffers::build_hdr_env, self_check_error::SelfCheckError},
    };

    let Some(renderer) =
        renderer_or_skip("a_failed_environment_upload_is_a_typed_decline_not_a_panic")
    else {
        return;
    };
    let device = &renderer.ctx.device;
    let map = EnvironmentMap::uniform(8, 4, [0.25; 3]);
    device.destroy();
    let upload = HdrEnvGpuData::upload(device, &map);
    assert!(upload.is_err(), "a destroyed device cannot upload the map");
    assert!(HdrEnvGpuData::dummy(device).is_err());
    let check = upload
        .err()
        .map(SelfCheckError::from)
        .expect("the typed error");
    assert!(
        check
            .message()
            .contains("initial mapping of hdr env texels failed")
    );
    for environment in [
        EnvironmentSource::hdr(&map),
        LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
    ] {
        assert!(matches!(
            build_hdr_env(device, environment),
            Err(super::GpuFrameError::Declined(_))
        ));
    }
}

/// A map and the placeholder of a studio frame are the same buffers in the megakernel's
/// scene buffers and in what a later request takes from the cache
/// (`HdrEnvCache::environment`): one buffer pair per map, not one per path.
#[test]
fn the_megakernel_scene_buffers_and_the_device_cache_share_one_upload_of_a_map() {
    let Some(mut renderer) = renderer_or_skip(
        "the_megakernel_scene_buffers_and_the_device_cache_share_one_upload_of_a_map",
    ) else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let map = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let frame = |environment| GpuFrameScene {
        camera: &camera,
        width: 8,
        height: 8,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 2,
        environment,
    };
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(&frame(EnvironmentSource::hdr(&map)), 0, 1, &mut accum)
        .expect("the HDR frame renders");
    let (cached, _) = renderer
        .ctx
        .hdr_env_cache
        .environment(&renderer.ctx.device, EnvironmentSource::hdr(&map))
        .expect("the map fits one storage binding");
    let held = renderer
        .scene_buffers
        .as_ref()
        .expect("the turn keeps its scene buffers");
    assert!(
        Arc::ptr_eq(&held.hdr_env, &cached),
        "the device cache holds another upload of the map than the megakernel binds"
    );
    // The same holds for the placeholder of a studio frame.
    renderer
        .accumulate(
            &frame(LightingPreset::Daylight.studio(1.0, 0.4, 0.35)),
            0,
            1,
            &mut accum,
        )
        .expect("the studio frame renders");
    let (placeholder, key) = renderer
        .ctx
        .hdr_env_cache
        .environment(
            &renderer.ctx.device,
            LightingPreset::Daylight.studio(1.0, 0.4, 0.35),
        )
        .expect("a studio environment always has its placeholder");
    assert!(key.is_none(), "a studio environment has no map key");
    let held = renderer
        .scene_buffers
        .as_ref()
        .expect("the turn keeps its scene buffers");
    assert!(Arc::ptr_eq(&held.hdr_env, &placeholder));
}

/// Maps A, B, A in turn on one renderer. The return to A takes A from the slot cache:
/// the scene buffers hold the very first upload of A again, and the device cache was not asked
/// to upload A a second time (two uploads in all, one per distinct map).
#[test]
fn returning_to_a_map_reuses_its_first_upload_without_refilling_the_cache() {
    let Some(mut renderer) =
        renderer_or_skip("returning_to_a_map_reuses_its_first_upload_without_refilling_the_cache")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let map_b = EnvironmentMap::uniform(32, 16, [2.0, 2.0, 2.0]);
    let mut accum = vec![Vec3::ZERO; 64];
    let mut render = |renderer: &mut super::GpuFrameRenderer, map: &EnvironmentMap| {
        let scene = GpuFrameScene {
            camera: &camera,
            width: 8,
            height: 8,
            planes: &planes,
            facet_finishes: &[],
            material: &material,
            max_bounces: 2,
            environment: EnvironmentSource::hdr(map),
        };
        renderer
            .accumulate(&scene, 0, 1, &mut accum)
            .expect("the HDR frame renders");
        Arc::clone(
            &renderer
                .scene_buffers
                .as_ref()
                .expect("the turn keeps its scene buffers")
                .hdr_env,
        )
    };
    let first_a = render(&mut renderer, &map_a);
    let uploads_after_a = renderer.ctx.hdr_env_cache.uploads();
    let held_b = render(&mut renderer, &map_b);
    assert!(!Arc::ptr_eq(&first_a, &held_b), "B is its own upload");
    let again_a = render(&mut renderer, &map_a);
    assert!(
        Arc::ptr_eq(&first_a, &again_a),
        "the return to A uploaded A again instead of taking it from the slot cache"
    );
    assert_eq!(
        renderer.ctx.hdr_env_cache.uploads(),
        uploads_after_a + 1,
        "only B was uploaded after A; the return to A did not refill the cache"
    );
}

/// The frame scene both renderers of the tests below render: a small round brilliant lit by
/// `environment`.
const fn small_scene<'a>(
    camera: &'a Camera,
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    environment: EnvironmentSource<'a>,
) -> FrameScene<'a> {
    FrameScene {
        camera,
        width: 8,
        height: 8,
        planes,
        facet_finishes: &[],
        material,
        max_bounces: 2,
        environment,
    }
}

/// A megakernel and an event wavefront renderer on clones of
/// one context render maps A, B, A, B each. The device cache holds both maps, so each map is
/// uploaded once in all, not once per switch and renderer.
#[test]
fn two_renderers_alternating_two_maps_upload_each_once() {
    let Some(mut megakernel) =
        renderer_or_skip("two_renderers_alternating_two_maps_upload_each_once")
    else {
        return;
    };
    let mut wavefront = EventWavefrontRenderer::new(megakernel.ctx.clone());
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let map_b = EnvironmentMap::uniform(32, 16, [2.0, 2.0, 2.0]);
    let mut accum = vec![Vec3::ZERO; 64];
    for map in [&map_a, &map_b, &map_a, &map_b] {
        let scene = small_scene(&camera, &planes, &material, EnvironmentSource::hdr(map));
        megakernel
            .accumulate(&scene, 0, 1, &mut accum)
            .expect("the megakernel renders the HDR frame");
        pollster::block_on(wavefront.accumulate(&scene, 0, 1, &mut accum))
            .expect("the event wavefront renders the HDR frame");
    }
    assert_eq!(
        megakernel.ctx.hdr_env_cache.uploads(),
        2,
        "two maps taking turns on two renderers of one device are uploaded once each"
    );
}

/// A map one renderer still binds is found again by the
/// cache even after four other maps pushed it out of the most recently used ones, as the very
/// same upload and without a new one.
#[test]
fn a_map_one_renderer_still_binds_is_not_uploaded_again() {
    let Some(mut renderer) =
        renderer_or_skip("a_map_one_renderer_still_binds_is_not_uploaded_again")
    else {
        return;
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Spinel").expect("Spinel is a built-in cubic material");
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let mut accum = vec![Vec3::ZERO; 64];
    renderer
        .accumulate(
            &GpuFrameScene {
                camera: &camera,
                width: 8,
                height: 8,
                planes: &planes,
                facet_finishes: &[],
                material: &material,
                max_bounces: 2,
                environment: EnvironmentSource::hdr(&map_a),
            },
            0,
            1,
            &mut accum,
        )
        .expect("the HDR frame renders");
    let bound = Arc::clone(
        &renderer
            .scene_buffers
            .as_ref()
            .expect("the turn keeps its scene buffers")
            .hdr_env,
    );
    let others: Vec<EnvironmentMap> = (1..=4)
        .map(|i| EnvironmentMap::uniform(32, 16, [0.5 + i as f32, 0.5, 0.5]))
        .collect();
    let cache = &renderer.ctx.hdr_env_cache;
    for other in &others {
        cache
            .environment(&renderer.ctx.device, EnvironmentSource::hdr(other))
            .expect("the map fits one storage binding");
    }
    let uploads = cache.uploads();
    let (again, _) = cache
        .environment(&renderer.ctx.device, EnvironmentSource::hdr(&map_a))
        .expect("the map fits one storage binding");
    assert!(
        Arc::ptr_eq(&bound, &again),
        "the cache made another upload of a map a renderer still binds"
    );
    assert_eq!(cache.uploads(), uploads, "finding A again uploaded nothing");
}

/// A cache that keeps one map of spare bytes holds the newest upload and
/// one spare. Maps A, B, C asked in turn, each `Arc` dropped at once: three uploads; B is the
/// one spare and is not uploaded again, A was dropped and is uploaded again.
#[test]
fn spare_uploads_beyond_the_byte_budget_are_dropped() {
    let Some(renderer) = renderer_or_skip("spare_uploads_beyond_the_byte_budget_are_dropped")
    else {
        return;
    };
    let one_map: u64 = hdr_env_storage_bytes(32, 16).iter().sum();
    let cache = HdrEnvCache::with_spare_bytes(one_map);
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let map_b = EnvironmentMap::uniform(32, 16, [2.0, 2.0, 2.0]);
    let map_c = EnvironmentMap::uniform(32, 16, [3.0, 3.0, 3.0]);
    let ask = |map: &EnvironmentMap| {
        let data = cache
            .map(&renderer.ctx.device, map)
            .expect("the map fits one storage binding");
        assert_eq!(data.storage_bytes(), one_map);
    };
    ask(&map_a);
    ask(&map_b);
    ask(&map_c);
    assert_eq!(cache.uploads(), 3);
    ask(&map_b);
    assert_eq!(cache.uploads(), 3, "B is the one spare and stays uploaded");
    ask(&map_a);
    assert_eq!(cache.uploads(), 4, "A went beyond the byte budget");
}

/// With no spare budget the cache still finds an upload a holder binds; the
/// bound only removes what nobody uses.
#[test]
fn a_bound_map_survives_a_zero_spare_budget() {
    let Some(renderer) = renderer_or_skip("a_bound_map_survives_a_zero_spare_budget") else {
        return;
    };
    let cache = HdrEnvCache::with_spare_bytes(0);
    let device = &renderer.ctx.device;
    let map_a = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let map_b = EnvironmentMap::uniform(32, 16, [2.0, 2.0, 2.0]);
    let map_c = EnvironmentMap::uniform(32, 16, [3.0, 3.0, 3.0]);
    let held = cache.map(device, &map_a).expect("the map fits");
    drop(cache.map(device, &map_b));
    drop(cache.map(device, &map_c));
    let again = cache.map(device, &map_a).expect("the map fits");
    assert!(Arc::ptr_eq(&held, &again), "A was uploaded again");
    assert_eq!(cache.uploads(), 3);
}

/// `build_hdr_env`, kept for self-test dispatches, makes an
/// upload of its own and leaves the device cache alone.
#[test]
fn an_unshared_build_leaves_the_device_cache_alone() {
    let Some(renderer) = renderer_or_skip("an_unshared_build_leaves_the_device_cache_alone") else {
        return;
    };
    let map = EnvironmentMap::uniform(32, 16, [0.5, 0.5, 0.5]);
    let (_, key) = super::build_hdr_env(&renderer.ctx.device, EnvironmentSource::hdr(&map))
        .expect("the map fits one storage binding");
    assert_eq!(key, Some(super::hdr_env_key(&map)));
    assert_eq!(renderer.ctx.hdr_env_cache.uploads(), 0);
}
