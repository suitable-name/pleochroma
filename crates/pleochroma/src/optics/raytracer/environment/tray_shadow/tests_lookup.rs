use super::*;
use glam::Vec3;

/// Runs `check` on a round brilliant seen through `environment`, the scene the path cache is
/// asked about.
fn with_scene<R>(
    environment: crate::optics::raytracer::environment::EnvironmentSource<'_>,
    check: impl FnOnce(&crate::renderer::frame_scene::FrameScene<'_>) -> R,
) -> R {
    use crate::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::Camera},
        renderer::frame_scene::FrameScene,
    };
    let camera = Camera::new(0.35, 0.28, 5.0, 18.0).expect("a fixed pose is a valid camera");
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let scene = FrameScene {
        camera: &camera,
        width: 2,
        height: 2,
        planes: &planes,
        facet_finishes: &[],
        material: &material,
        max_bounces: 4,
        environment,
    };
    check(&scene)
}

/// The reason the path cache declines the scene seen through `environment`, if it does.
fn cache_decline(
    environment: crate::optics::raytracer::environment::EnvironmentSource<'_>,
) -> Option<crate::renderer::path_cache::PathCacheOff> {
    use crate::{
        optics::raytracer::intersect::build_plane_soa,
        renderer::{
            frame_scene::StoneExtras,
            path_cache::{CacheOptions, PathCacheFrame},
        },
    };
    with_scene(environment, |scene| {
        let soa = build_plane_soa(scene.planes);
        PathCacheFrame::new(scene, &soa, StoneExtras::plain(), CacheOptions::default()).err()
    })
}

#[test]
fn the_path_cache_declines_the_stone_shadow() {
    use crate::{optics::raytracer::LightingPreset, renderer::path_cache::PathCacheOff};
    let shadow = map(2, |_, _, _| 0.5);
    let environment = LightingPreset::LightTent
        .studio(1.0, 0.0, 0.5)
        .with_backdrop(0.23)
        .with_tray_shadow(Some(&shadow));
    assert!(matches!(
        cache_decline(environment),
        Some(PathCacheOff::StoneShadow)
    ));
}

#[test]
fn the_path_cache_declines_the_tray_reflection() {
    use crate::{
        optics::raytracer::{LightingPreset, environment::TrayMirror},
        renderer::path_cache::PathCacheOff,
    };
    let environment = LightingPreset::LightTent
        .studio(1.0, 0.0, 0.5)
        .with_backdrop(0.23)
        .with_tray_mirror(TrayMirror::new(-1.0, 0.04));
    assert!(matches!(
        cache_decline(environment),
        Some(PathCacheOff::TrayReflection)
    ));
    // A mirror on a rig without a backdrop is never read, so the cache is not declined for it.
    let unread = LightingPreset::LightTent
        .studio(1.0, 0.0, 0.5)
        .with_tray_mirror(TrayMirror::new(-1.0, 0.04));
    assert!(
        !matches!(cache_decline(unread), Some(PathCacheOff::TrayReflection)),
        "an unread mirror must not decline the cache"
    );
}

fn map(n: u32, value: impl Fn(u32, u32, usize) -> f32) -> TrayShadowMap {
    let mut factors = Vec::new();
    for y in 0..n {
        for x in 0..n {
            for b in 0..TRAY_SHADOW_BANDS {
                factors.push(value(x, y, b));
            }
        }
    }
    TrayShadowMap::from_parts(
        0.0,
        [0.0; 2],
        1.0,
        n,
        factors,
        vec![[1.0; 3]; (n * n) as usize],
        TrayShadowKey(17),
    )
}

#[test]
fn outside_the_map_the_factor_is_one() {
    // The builder bakes the fade at texel centres; lookup must preserve its monotonicity.
    let map = map(128, |x, y, _| {
        let u = (x as f32 + 0.5) / 64.0 - 1.0;
        let v = (y as f32 + 0.5) / 64.0 - 1.0;
        let t = ((u.abs().max(v.abs()) - 0.85) / 0.15).clamp(0.0, 1.0);
        let smooth = t * t * (-2.0_f32).mul_add(t, 3.0);
        (0.2_f32 - 1.0).mul_add(1.0 - smooth, 1.0)
    });
    for uv in [[1.01, 0.0], [0.0, -1.01], [2.0, 2.0]] {
        assert_eq!(map.factor_at(uv, 390.0), 1.0);
        assert!(
            map.plane_uv(Vec3::new(uv[0], 1.0, uv[1]), -Vec3::Y)
                .is_none()
        );
    }
    let mut previous = map.factor_at([0.85, 0.0], 390.0);
    for step in 1..=150 {
        let value = map.factor_at([(step as f32).mul_add(0.001, 0.85), 0.0], 390.0);
        assert!(value >= previous);
        previous = value;
    }
    assert!(map.plane_uv(Vec3::Y, Vec3::Y).is_none());
    assert!(map.plane_uv(Vec3::ZERO, -Vec3::Y).is_none());
}

/// The plane test `dir.y < 0.0` needs no floor (the WGSL `ts_plane_uv` and
/// `wt_tray_shadow_rgb` are its twins and state the same test). A ray that points down by a hair
/// meets the plane far outside the map, or at infinity (a NaN component), and both end as "no
/// shadow"; a horizontal, upward or NaN direction never reaches the plane.
#[test]
fn a_ray_that_hardly_points_down_has_no_shadow_and_never_a_nan_hit() {
    let map = map(4, |_, _, _| 0.5);
    let above = Vec3::new(0.25, 1.0, -0.25);
    for tiny in [-1e-6_f32, -1e-20, -f32::MIN_POSITIVE, -1e-45] {
        for dir in [
            Vec3::new(0.5, tiny, 0.5),
            Vec3::new(0.0, tiny, -1.0),
            Vec3::new(-1.0, tiny, 1.0),
        ] {
            assert_eq!(map.plane_uv(above, dir), None, "dir {dir:?}");
        }
    }
    // A direction along -Y is a vertical ray whatever its length: it lands under the origin.
    // Only a subnormal length overflows the travel, and the NaN that follows is no shadow.
    for tiny in [-1e-6_f32, -1e-20, -f32::MIN_POSITIVE] {
        assert_eq!(
            map.plane_uv(above, Vec3::new(0.0, tiny, 0.0)),
            Some([0.25, -0.25])
        );
    }
    assert_eq!(map.plane_uv(above, Vec3::new(0.0, -1e-45, 0.0)), None);
    for dir in [
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(1.0, -0.0, 0.0),
        Vec3::new(0.0, 1e-6, 0.0),
        Vec3::new(0.0, f32::NAN, 0.0),
        Vec3::new(f32::NAN, -1.0, 0.0),
    ] {
        assert_eq!(map.plane_uv(above, dir), None, "dir {dir:?}");
    }
    // A steep ray still lands on the map, at the mapped coordinates.
    let hit = map
        .plane_uv(above, Vec3::new(0.0, -1.0, 0.0))
        .expect("a hit");
    assert_eq!(hit, [0.25, -0.25]);
}

#[test]
fn the_lookup_returns_texel_values_at_texel_centres() {
    let map = map(4, |x, y, b| (b as f32).mul_add(16.0, (x + 4 * y) as f32));
    for y in 0..4 {
        for x in 0..4 {
            let uv = [
                f32::midpoint(x as f32, 0.5) - 1.0,
                f32::midpoint(y as f32, 0.5) - 1.0,
            ];
            for b in 0..TRAY_SHADOW_BANDS {
                assert_eq!(
                    map.factor_at(uv, 20.0f32.mul_add(b as f32, 390.0)),
                    (b as f32).mul_add(16.0, (x + 4 * y) as f32)
                );
            }
        }
    }
    let left = map.factor_at([-0.5 - 1e-5, 0.0], 400.0);
    let right = map.factor_at([-0.5 + 1e-5, 0.0], 400.0);
    assert!((left - right).abs() < 1e-3);
    assert_eq!(map.factor_at([-0.75, -0.75], 400.0), 8.0);
}

#[test]
fn a_neutral_map_gives_neutral_rgb() {
    let map = map(4, |_, _, _| 1.0);
    for x in [-0.99, -0.5, 0.0, 0.37, 0.99] {
        assert_eq!(
            map.factor_rgb_for(Vec3::new(x, 1.0, 0.1), -Vec3::Y),
            Some([1.0; 3])
        );
        assert_eq!(
            map.factors_for(Vec3::new(x, 1.0, 0.1), -Vec3::Y, &[380.0, 410.0, 780.0]),
            Some([1.0; 3])
        );
    }
    let words = pack_gpu_words(&map);
    assert_eq!(
        &words[..10],
        &[1.0, 1.0, 4.0, 20.0, 0.0, 0.0, 0.0, 1.0, 390.0, 20.0]
    );
    assert_eq!(&words[16..], map.factors());
    assert_eq!(pack_disabled_gpu_words(), vec![0.0; 16]);
    assert_eq!(pack_whitted_rgb(&map), vec![[1.0, 1.0, 1.0, 0.0]; 16]);
}

#[test]
fn spectral_lookup_prepares_spatial_interpolation_once_and_preserves_channel_bits() {
    use super::lookup::SPATIAL_PREPARATIONS;
    let shadow = map(4, |x, y, band| {
        (x * 53 + y * 17 + u32::try_from(band).unwrap()) as f32 * 0.001
    });
    let wavelengths = [380.0, 390.0, 411.7, 507.0, 623.3, 780.0];
    for uv in [[-1.0_f32, 1.0], [1.0, -1.0], [0.33, -0.61], [0.0, 0.0]] {
        let [x, z] = shadow.center();
        let extent = shadow.half_extent();
        let origin = Vec3::new(
            uv[0].mul_add(extent, x),
            shadow.plane_y() + 1.0,
            uv[1].mul_add(extent, z),
        );
        let hit = shadow
            .plane_uv(origin, Vec3::NEG_Y)
            .expect("ray hits the fixture");
        SPATIAL_PREPARATIONS.with(|count| count.set(0));
        let batched = shadow
            .factors_for(origin, Vec3::NEG_Y, &wavelengths)
            .unwrap();
        assert_eq!(SPATIAL_PREPARATIONS.with(std::cell::Cell::get), 1);
        let separate = wavelengths.map(|wavelength| shadow.factor_at(hit, wavelength));
        assert_eq!(batched.map(f32::to_bits), separate.map(f32::to_bits));
        assert_eq!(
            SPATIAL_PREPARATIONS.with(std::cell::Cell::get),
            wavelengths.len() + 1
        );
    }
}
