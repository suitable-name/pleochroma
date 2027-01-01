//! Smoke tests for studio-lit spectral rendering: background/environment color,
//! basic diamond/colored-gem traces, custom material creation, and moving the
//! light source.

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            LightingPreset, Ray, TraceRay, hash_u32, intersect_polyhedron, trace_spectral_ray,
            xyz_to_srgb_gamma,
        },
    },
};

/// Mean XYZ, as sRGB, of a camera ray that passes beside the stone (x = 3, rising away from
/// it), so the result is the preset's own background, averaged over 64 hero draws.
fn mean_background_rgba(preset: LightingPreset) -> ([u8; 4], Vec3) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let ray_miss = Ray {
        origin: Vec3::new(3.0, 0.0, 10.0),
        dir: Vec3::new(0.0, 0.3, -1.0).normalize(),
    };
    assert!(
        intersect_polyhedron(ray_miss, &planes).is_none(),
        "the background ray must miss the stone"
    );

    let mut sum = Vec3::ZERO;
    for seed in 0u32..64 {
        sum += trace_spectral_ray(
            TraceRay {
                initial_ray: ray_miss,
                max_bounces: 12,
                environment: preset.studio(1.0, 0.85, 0.95),
                rng_seed: seed,
                hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(seed)),
            },
            &planes,
            &diamond,
            None,
        );
    }
    let xyz = sum / 64.0;
    (xyz_to_srgb_gamma(xyz), xyz)
}

/// The backdrop of a preset is neutral. Measured spreads between the sRGB channels
/// are 1 (`RingLights` [239, 240, 240], `Daylight` [239, 240, 239]); 6 leaves room for the
/// noise of the 64 draws and fails for a tinted backdrop (a 10 percent tint of one channel
/// moves its sRGB value by about 11).
fn assert_neutral_backdrop(name: &str, rgba: [u8; 4]) {
    let lo = rgba[..3].iter().min().copied().unwrap_or(0);
    let hi = rgba[..3].iter().max().copied().unwrap_or(0);
    assert!(
        hi - lo <= 6,
        "the {name} backdrop must be neutral, channels differ by {} (got {rgba:?})",
        hi - lo
    );
}

#[test]
fn test_background_studio_color_not_blown_out() {
    let (rgba, xyz) = mean_background_rgba(LightingPreset::RingLights);
    assert!(
        xyz.y > 0.0,
        "the studio background must not be black (got XYZ {xyz:?})"
    );
    // A miss ray sees the lit backdrop: measured [239, 240, 240] under `RingLights`. The band
    // leaves room for the noise of the 64 draws.
    assert!(
        rgba[..3].iter().all(|&c| (200..=250).contains(&c)),
        "the studio background should be lit but not blown out, every channel in 200..=250 \
         (got {rgba:?})"
    );
    assert_neutral_backdrop("RingLights", rgba);
}

#[test]
fn test_daylight_background_is_lit_and_not_blown_out() {
    let (rgba, xyz) = mean_background_rgba(LightingPreset::Daylight);
    assert!(
        xyz.y > 0.0,
        "the Daylight background must not be black (got XYZ {xyz:?})"
    );
    // A miss ray sees the lit backdrop: measured [239, 240, 239] under `Daylight`. The band
    // leaves room for the noise of the 64 draws.
    assert!(
        rgba[..3].iter().all(|&c| (200..=250).contains(&c)),
        "the Daylight background should be lit but not blown out, every channel in 200..=250 \
         (got {rgba:?})"
    );
    assert_neutral_backdrop("Daylight", rgba);
}

#[test]
fn test_spectral_raytrace_diamond() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };

    let xyz = trace_spectral_ray(
        TraceRay {
            initial_ray: ray,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            rng_seed: 1337,
            hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(1337)),
        },
        &planes,
        &diamond,
        None,
    );

    assert!(xyz.y > 0.0, "Rendered luminance must be greater than zero");
    let rgba = xyz_to_srgb_gamma(xyz);
    assert_eq!(rgba[3], 255);
}

#[test]
fn test_spectral_raytrace_colored_gem() {
    let planes = StandardGemCuts::emerald_cut();
    let ruby = GemMaterial::ruby();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };

    let xyz = trace_spectral_ray(
        TraceRay {
            initial_ray: ray,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            rng_seed: 42,
            hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(42)),
        },
        &planes,
        &ruby,
        None,
    );

    let rgba = xyz_to_srgb_gamma(xyz);
    assert!(
        rgba[0] > rgba[2],
        "Ruby must exhibit strong red spectral dominance (R > B)"
    );
}

/// The refractive index is held to 0.005, not 0.05.
#[test]
fn test_custom_gem_material_creation_and_rendering() {
    let custom_opal = GemMaterial::new_custom("Custom Opal", 1.450, 0.010, 0.000, [0.1, 0.1, 0.1]);
    assert_eq!(custom_opal.name, "Custom Opal");
    let nd = custom_opal.dispersion.evaluate(589.3);
    assert!(
        (nd - 1.450).abs() < 0.005,
        "Refractive index should be approximately 1.45"
    );

    let planes = StandardGemCuts::standard_round_brilliant();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };
    let xyz = trace_spectral_ray(
        TraceRay {
            initial_ray: ray,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
            rng_seed: 42,
            hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(42)),
        },
        &planes,
        &custom_opal,
        None,
    );
    assert!(
        xyz.y > 0.0,
        "Custom material rendering must produce positive luminance"
    );
}

#[test]
fn test_movable_light_source_changes_scene_radiance() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let ray = Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.0, -1.0, 0.0),
    };

    let xyz1 = trace_spectral_ray(
        TraceRay {
            initial_ray: ray,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, 0.0, 1.2),
            rng_seed: 42,
            hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(42)),
        },
        &planes,
        &diamond,
        None,
    );
    let xyz2 = trace_spectral_ray(
        TraceRay {
            initial_ray: ray,
            max_bounces: 12,
            environment: LightingPreset::RingLights.studio(1.0, std::f32::consts::PI, 0.3),
            rng_seed: 42,
            hero_rand: pleochroma::optics::raytracer::unit_from_u32(hash_u32(42)),
        },
        &planes,
        &diamond,
        None,
    );

    assert!(
        (xyz1 - xyz2).length() > 1e-4,
        "Moving the light position must dynamically change the raytraced gem radiance"
    );
}
