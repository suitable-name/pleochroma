//! Small deterministic precompute and cache-identity checks.
use super::{
    build::{BuildSettings, build_with_settings, spectral_to_rgb},
    filter::gaussian_kernel,
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::LightingPreset},
    share_out::refuse_helpers,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Test requests share only physically relevant inputs with production requests.
const fn input<'a>(
    planes: &'a [crate::geometry::plane::GpuFacetPlane],
    material: &'a GemMaterial,
) -> TrayShadowInput<'a> {
    TrayShadowInput {
        geom: StoneGeometry::planes_only(planes),
        material,
        preset: LightingPreset::LightTent,
        yaw: 0.0,
        pitch: 0.0,
        max_bounces: 8,
    }
}

#[test]
fn the_map_does_not_depend_on_the_thread_count() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    let input = input(&planes, &material);
    let cancel = AtomicBool::new(false);
    let maps: Vec<_> = [1, 2, 7]
        .map(|threads| {
            build_with_settings(
                &input,
                TrayShadowQuality::Preview,
                &cancel,
                &mut |_| {},
                BuildSettings {
                    // 17 rows span three gather chunks of eight, so the parallel gather
                    // is exercised as well as the 17 photon chunks.
                    resolution: 17,
                    directions: 8,
                    photons: 4_097,
                    photon_chunk_size: 256,
                    stream: 0,
                    threads,
                },
            )
            .expect("small map")
        })
        .into_iter()
        .collect();
    for map in &maps[1..] {
        assert_eq!(maps[0], *map);
    }
}

#[test]
fn a_shadow_map_without_helpers_is_the_same_map() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    let input = input(&planes, &material);
    let cancel = AtomicBool::new(false);
    let settings = BuildSettings {
        resolution: 17,
        directions: 8,
        photons: 4_097,
        photon_chunk_size: 256,
        stream: 0,
        threads: 2,
    };
    let build = |progress: &mut dyn FnMut(f32)| {
        build_with_settings(
            &input,
            TrayShadowQuality::Preview,
            &cancel,
            progress,
            settings,
        )
        .expect("small map")
    };
    let expected = build(&mut |_| {});
    let mut fractions = Vec::new();
    {
        let _refused = refuse_helpers(0);
        assert_eq!(build(&mut |fraction| fractions.push(fraction)), expected);
    }
    for granted in [1, 3] {
        let _refused = refuse_helpers(granted);
        assert_eq!(build(&mut |_| {}), expected, "{granted} helpers");
    }
    assert_eq!(fractions.first(), Some(&0.0));
    assert!(fractions.windows(2).all(|pair| pair[0] <= pair[1]));
    assert!((fractions.last().copied().unwrap_or(0.0) - 1.0).abs() < 1.0e-6);
    let _refused = refuse_helpers(0);
    a_cancelled_build_stops();
}

/// Both public builders and the settings entry refuse a light that stays with the viewer
/// and a one-line lamp, each with its reason and before any work. Fails if the scope is checked behind
/// the entry of the public builders, or not at all for the grading tray.
#[test]
fn the_grading_tray_builds_no_shadow() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let cancel = AtomicBool::new(false);
    let small = BuildSettings {
        resolution: 4,
        directions: 4,
        photons: 128,
        photon_chunk_size: 64,
        stream: 0,
        threads: 1,
    };
    for (preset, reason) in [
        (
            LightingPreset::IsoHemisphere,
            TrayShadowOff::StaysWithViewer,
        ),
        (LightingPreset::Aset, TrayShadowOff::StaysWithViewer),
        (LightingPreset::UvLamp365, TrayShadowOff::UvLamp),
        (LightingPreset::UvLamp395, TrayShadowOff::UvLamp),
    ] {
        let mut request = input(&planes, &material);
        request.preset = preset;
        let mut reports = 0_u32;
        let mut progress = |_: f32| reports += 1;
        let quality = TrayShadowQuality::Preview;
        assert_eq!(
            build_tray_shadow(&request, quality, &cancel, &mut progress),
            Err(reason),
            "{preset:?}"
        );
        assert_eq!(
            build_tray_shadow_with_threads(
                &request,
                quality,
                &cancel,
                &mut progress,
                std::num::NonZeroUsize::MIN,
            ),
            Err(reason),
            "{preset:?}"
        );
        assert_eq!(
            build_with_settings(&request, quality, &cancel, &mut progress, small),
            Err(reason),
            "{preset:?}"
        );
        assert_eq!(reports, 0, "{preset:?}: a refusal does no work");
    }
    // The control: the light tent builds its map through the same entry. The map grows with the
    // extent it has to cover, so it has at least the requested resolution, not exactly it.
    let map = build_with_settings(
        &input(&planes, &material),
        TrayShadowQuality::Preview,
        &cancel,
        &mut |_| {},
        small,
    )
    .expect("the light tent has a shadow");
    assert!(map.resolution() >= small.resolution, "{}", map.resolution());
}

#[test]
fn a_cancelled_build_stops() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    let input = input(&planes, &material);
    let cancel = AtomicBool::new(false);
    let mut photon_updates = 0;
    let mut progress = |fraction| {
        if fraction > 0.3 {
            photon_updates += 1;
            cancel.store(true, Ordering::Relaxed);
        }
    };
    assert_eq!(
        build_with_settings(
            &input,
            TrayShadowQuality::Preview,
            &cancel,
            &mut progress,
            BuildSettings {
                resolution: 4,
                directions: 4,
                photons: 4_097,
                photon_chunk_size: 64,
                stream: 0,
                threads: 1
            }
        ),
        Err(TrayShadowOff::Cancelled)
    );
    assert_eq!(
        photon_updates, 1,
        "cancellation stops before another ordered chunk is splatted"
    );
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn a_panicking_photon_reducer_releases_worker_scopes() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let input = input(&planes, &material);
    let cancel = AtomicBool::new(false);
    let settings = BuildSettings {
        resolution: 8,
        directions: 8,
        photons: 8_192,
        photon_chunk_size: 64,
        stream: 0,
        threads: 2,
    };
    let panic = catch_unwind(AssertUnwindSafe(|| {
        build_with_settings(
            &input,
            TrayShadowQuality::Preview,
            &cancel,
            &mut |progress| {
                assert!(progress <= 0.3, "injected ordered-reducer callback panic");
            },
            settings,
        )
    }));
    assert!(panic.is_err());
    let recovered = build_with_settings(
        &input,
        TrayShadowQuality::Preview,
        &cancel,
        &mut |_| {},
        settings,
    )
    .expect("a new build recovers after the callback panic");
    assert!(recovered.factors().iter().all(|value| value.is_finite()));
}

#[test]
fn the_key_ignores_exposure_backdrop_and_camera() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    let mut input = input(&planes, &material);
    let quality = TrayShadowQuality::Preview;
    let key = tray_shadow_key(&input, quality);
    assert_eq!(key, tray_shadow_key(&input, quality));
    assert_ne!(key, tray_shadow_key(&input, TrayShadowQuality::Final));
    input.yaw = 0.2;
    assert_ne!(key, tray_shadow_key(&input, quality));
    input.yaw = 0.0;
    input.pitch = 0.2;
    assert_ne!(key, tray_shadow_key(&input, quality));
    input.pitch = 0.0;
    input.max_bounces += 1;
    assert_ne!(key, tray_shadow_key(&input, quality));
    input.max_bounces -= 1;
    input.preset = LightingPreset::DaylightSun;
    assert_ne!(key, tray_shadow_key(&input, quality));
    input.preset = LightingPreset::LightTent;
    let other = StandardGemCuts::emerald_cut();
    input.geom = StoneGeometry::planes_only(&other);
    assert_ne!(key, tray_shadow_key(&input, quality));
    input.geom = StoneGeometry::planes_only(&planes);
    let mut changed = material.clone();
    changed.absorption_path_scale += 0.1;
    input.material = &changed;
    assert_ne!(key, tray_shadow_key(&input, quality));
}

#[test]
fn exposure_backdrop_head_shadow_and_glare_do_not_change_the_resolved_shadow() {
    use crate::render_setup::{StoneShadowRequest, stone_shadow_for};
    use std::sync::Arc;
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    // A perturbed material gives a key no real scene can have, so the fake map seeded below
    // can only ever be hit by this test.
    material.absorption_path_scale += 1.0e-3;
    let request = input(&planes, &material);
    let quality = TrayShadowQuality::Preview;
    // Seed the cache under this request's key with a tiny neutral map, so a hit is observable
    // without a precompute: a different key would start a full-size build instead.
    let seeded = Arc::new(TrayShadowMap::from_parts(
        0.0,
        [0.0; 2],
        1.0,
        1,
        vec![1.0; TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        tray_shadow_key(&request, quality),
    ));
    super::cache::seed_for_test(&seeded);
    let base = request
        .preset
        .studio(1.0, request.yaw, request.pitch)
        .with_backdrop(0.23);
    let variants = [
        base,
        base.with_backdrop(0.7),
        base.with_head_shadow(12.0),
        base.with_surface_glare(0.5),
        request
            .preset
            .studio(3.5, request.yaw, request.pitch)
            .with_backdrop(0.23),
    ];
    for environment in variants {
        let resolved = stone_shadow_for(
            StoneShadowRequest {
                enabled: true,
                environment,
                geom: request.geom,
                material: &material,
                max_bounces: request.max_bounces,
                quality,
            },
            &AtomicBool::new(false),
            &mut |_| {},
        )
        .expect("a cached map resolves")
        .expect("the shadow is enabled");
        assert!(
            Arc::ptr_eq(&resolved, &seeded),
            "the scene's own settings must not reach the key"
        );
    }
}

/// Seeds the cache with a tiny neutral map under the key of `request` and returns it. The caller
/// perturbs the material so that no real scene (and no other test) shares the key.
fn seeded_map(
    request: &TrayShadowInput<'_>,
    quality: TrayShadowQuality,
) -> std::sync::Arc<TrayShadowMap> {
    let seeded = std::sync::Arc::new(TrayShadowMap::from_parts(
        0.0,
        [0.0; 2],
        1.0,
        1,
        vec![1.0; TRAY_SHADOW_BANDS],
        vec![[1.0; 3]],
        tray_shadow_key(request, quality),
    ));
    super::cache::seed_for_test(&seeded);
    seeded
}

/// Threads asking for one cached key all receive that one map, with no build.
#[test]
fn threads_asking_for_one_cached_key_share_its_map() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    material.absorption_path_scale += 2.0e-3;
    let request = input(&planes, &material);
    let quality = TrayShadowQuality::Preview;
    let seeded = seeded_map(&request, quality);
    let cancel = AtomicBool::new(false);
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    shared_tray_shadow(&request, quality, &cancel, &mut |_| {})
                        .expect("a cached map resolves")
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("no panic"))
            .collect()
    });
    for map in &results {
        assert!(std::sync::Arc::ptr_eq(map, &seeded));
    }
}

/// A cancel raised while a cache hit reports its progress still ends in `Cancelled`.
#[test]
fn a_cancel_during_a_cache_hit_is_reported() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let mut material = GemMaterial::by_name("Diamond").expect("built-in diamond");
    material.absorption_path_scale += 3.0e-3;
    let request = input(&planes, &material);
    let quality = TrayShadowQuality::Preview;
    let _seeded = seeded_map(&request, quality);
    let cancel = AtomicBool::new(false);
    let result = shared_tray_shadow(&request, quality, &cancel, &mut |_| {
        cancel.store(true, Ordering::Relaxed);
    });
    assert_eq!(result, Err(TrayShadowOff::Cancelled));
}

#[test]
fn the_caustic_filter_preserves_a_constant() {
    assert!((gaussian_kernel().iter().sum::<f32>() - 1.0).abs() < 1.0e-6);
}

#[test]
fn neutral_spectral_factors_give_neutral_rgb_with_real_illuminant_weights() {
    use crate::renderer::whitted::tint::bin_weights;
    for preset in LightingPreset::ALL {
        if preset.is_uv_lamp() || preset == LightingPreset::Aset {
            continue;
        }
        let weights = bin_weights(preset.studio(1.0, 0.0, 0.0));
        let rgb = spectral_to_rgb(&[1.0; TRAY_SHADOW_BANDS], &weights);
        for value in rgb {
            assert!((value - 1.0).abs() <= 2.0e-6, "{preset:?}: {rgb:?}");
        }
    }
}
