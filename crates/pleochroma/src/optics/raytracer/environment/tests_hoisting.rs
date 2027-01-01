//! Per-frame work of the environment lookups runs once per frame, not once per lookup.
//!
//! Each test counts the evaluations through a test-only per-thread counter (never a timing), so
//! it fails when the work moves back into the per-ray path.

use super::{
    EnvironmentSource, LightingPreset, StudioLights, TrayShadowKey, TrayShadowMap,
    nee::{KEY_DIR_BUILDS, environment_nee_pdf, sample_environment_for_nee},
    rig::{DIRECTION_LIGHTING_BASES, StudioProbe, sample_studio_environment_channels_with_trays},
    sample_environment_channels, sample_environment_channels_at,
    sample_environment_channels_at_with_bases,
};
use crate::{
    geometry::{
        cuts::StandardGemCuts,
        tool::{PreparedTools, StoneGeometry},
    },
    optics::{
        materials::GemMaterial,
        raytracer::{
            Ray, TraceRay, TraceRequest, build_plane_soa,
            camera::FacetFinish,
            hash_u32,
            surface::SurfaceScene,
            transport::{PreparedMaterial, trace_spectral_ray_prepared},
        },
    },
    renderer::env_map::SpectralBasis,
};
use glam::Vec3;

/// A direction spiral for lookups: `i` selects one of many distinct upward-ish directions.
fn direction(i: u32) -> Vec3 {
    let (sin, cos) = (i as f32 * 0.7).sin_cos();
    Vec3::new(cos, 0.01_f32.mul_add(i as f32, 0.3), sin).normalize()
}

/// The bits of 64 traces through a round brilliant (a camera grid over the table), carrying
/// `lights` when given. `frosted` frosts every facet, so the bounces take the frosted light
/// samples.
fn trace_bits(
    environment: EnvironmentSource<'_>,
    lights: Option<&StudioLights>,
    material: &GemMaterial,
    frosted: bool,
) -> Vec<[u32; 3]> {
    let planes = StandardGemCuts::standard_round_brilliant();
    let plane_soa = build_plane_soa(&planes);
    let finishes: Vec<FacetFinish> = planes
        .iter()
        .map(|_| {
            if frosted {
                FacetFinish::Frosted
            } else {
                FacetFinish::Polished
            }
        })
        .collect();
    let prepared = PreparedMaterial::new(material);
    (0..64u32)
        .map(|i| {
            let x = ((i % 8) as f32 - 3.5) / 16.0;
            let z = ((i / 8) as f32 - 3.5) / 16.0;
            let ray = Ray {
                origin: Vec3::new(x, 2.5, z),
                dir: Vec3::new(0.05, -1.0, 0.03).normalize(),
            };
            let request = TraceRequest::new(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: 12,
                    environment,
                    rng_seed: hash_u32(i),
                    hero_rand: 0.5,
                },
                StoneGeometry::planes_only(&planes),
                &plane_soa,
                PreparedTools::none(),
                &finishes,
            )
            .with_studio_lights(lights);
            trace_spectral_ray_prepared(request, &prepared, None, SurfaceScene::IDEAL)
                .to_array()
                .map(f32::to_bits)
        })
        .collect()
}

/// A trace that carries the studio lights
/// of its environment builds no rig and no head-shadow pair; a trace given none builds exactly one
/// set; lights of another pose are ignored (the trace builds its own) and change no bit; and 64
/// direct lookups with carried lights build nothing.
#[test]
fn traces_with_carried_studio_lights_build_no_rig_and_no_head_shadow_pair() {
    let environment = LightingPreset::RingLights
        .studio(1.0, 0.7, 0.9)
        .with_head_shadow(11.0);
    let lights = environment
        .studio_lights()
        .expect("a studio preset builds studio lights");
    let other_pose = LightingPreset::RingLights
        .studio(1.0, 0.2, 0.9)
        .with_head_shadow(11.0)
        .studio_lights()
        .expect("a studio preset builds studio lights");
    let material = GemMaterial::diamond();

    let before = StudioLights::builds();
    let carried = trace_bits(environment, Some(&lights), &material, false);
    assert_eq!(StudioLights::builds() - before, 0, "carried lights");

    let before = StudioLights::builds();
    let bare = trace_bits(environment, None, &material, false);
    assert_eq!(StudioLights::builds() - before, 64, "one set per trace");
    assert_eq!(carried, bare, "carried lights change no bit");

    let before = StudioLights::builds();
    let ignored = trace_bits(environment, Some(&other_pose), &material, false);
    assert_eq!(StudioLights::builds() - before, 64, "wrong-pose lights");
    assert_eq!(ignored, bare, "wrong-pose lights change no bit");

    let lambdas = [450.0_f32, 550.0, 650.0];
    let before = StudioLights::builds();
    for i in 0..64 {
        let _ = sample_environment_channels(
            environment,
            direction(i),
            &lambdas,
            Some(&lights),
            Vec3::Y,
        );
    }
    assert_eq!(StudioLights::builds() - before, 0, "direct lookups");
}

/// The sun's key direction rides with the carried lights.
/// 64 draws and 64 pdf queries given the key direction compute none; the same calls without it
/// compute one each and return the same bits; a whole trace with carried lights computes none
/// and equals the trace without them.
#[test]
fn a_sun_trace_with_carried_lights_computes_no_key_direction() {
    let environment = LightingPreset::DaylightSun.studio(1.0, 0.6, 0.8);
    let lights = environment
        .studio_lights()
        .expect("a studio preset builds studio lights");
    let key_dir = lights.rig().key_dir;

    KEY_DIR_BUILDS.with(|count| count.set(0));
    let mut carried = Vec::new();
    for i in 0..64 {
        let u = (i as f32 + 0.5) / 64.0;
        let draw = sample_environment_for_nee(environment, Some(key_dir), u, 1.0 - u);
        let pdf = environment_nee_pdf(environment, Some(key_dir), direction(i));
        carried.push((
            draw.map(|s| (s.dir.to_array().map(f32::to_bits), s.pdf.to_bits())),
            pdf.to_bits(),
        ));
    }
    assert_eq!(KEY_DIR_BUILDS.with(std::cell::Cell::get), 0, "carried key");

    let mut bare = Vec::new();
    for i in 0..64 {
        let u = (i as f32 + 0.5) / 64.0;
        let draw = sample_environment_for_nee(environment, None, u, 1.0 - u);
        let pdf = environment_nee_pdf(environment, None, direction(i));
        bare.push((
            draw.map(|s| (s.dir.to_array().map(f32::to_bits), s.pdf.to_bits())),
            pdf.to_bits(),
        ));
    }
    assert_eq!(
        KEY_DIR_BUILDS.with(std::cell::Cell::get),
        128,
        "one per call"
    );
    assert_eq!(carried, bare, "the carried key direction changes no bit");

    let material = GemMaterial::diamond().with_scattering(1.5, 0.3);
    KEY_DIR_BUILDS.with(|count| count.set(0));
    let with_lights = trace_bits(environment, Some(&lights), &material, true);
    assert_eq!(
        KEY_DIR_BUILDS.with(std::cell::Cell::get),
        0,
        "carried trace"
    );
    let without = trace_bits(environment, None, &material, true);
    assert_eq!(
        with_lights, without,
        "carried lights change no bit of a sun trace"
    );
    // Guard: the sun lights the stone (the trace is not all zero, and differs from another rig).
    let ring = LightingPreset::RingLights.studio(1.0, 0.6, 0.8);
    let ring_lights = ring.studio_lights().expect("a studio preset builds lights");
    let other = trace_bits(ring, Some(&ring_lights), &material, true);
    assert_ne!(
        with_lights, other,
        "the sun trace must differ from a ring-light trace"
    );
}

/// A tray landing evaluates the direction's lighting once for all channels, not once per
/// channel.
#[test]
fn a_tray_landing_evaluates_the_direction_once_for_all_channels() {
    let rig = crate::optics::studio_rig::StudioRig::new(0.84, 1.2);
    let lambdas: [f32; 8] = std::array::from_fn(|k| 380.0 + 400.0 * k as f32 / 7.0);
    let trays = [0.4_f32; 8];
    for preset in LightingPreset::ALL {
        DIRECTION_LIGHTING_BASES.with(|count| count.set(0));
        let probe = StudioProbe {
            dir: direction(3),
            lighting_preset: preset,
            exposure: 1.0,
            rig: &rig,
            observer: Vec3::Y,
            shadow: [0.9, 0.95],
            sky_axis: Vec3::Y,
        };
        let _ = sample_studio_environment_channels_with_trays(&probe, &lambdas, &trays);
        assert_eq!(
            DIRECTION_LIGHTING_BASES.with(std::cell::Cell::get),
            1,
            "{preset:?}"
        );
    }
}

/// The production landing (`sample_environment_channels_at` and `..._at_with_bases`, with a
/// tray shadow map attached and a ray that lands inside it) evaluates the direction's lighting
/// once for all 8 channels, not once per channel.
#[test]
fn a_ray_landing_in_the_tray_map_evaluates_the_direction_once_for_all_channels() {
    let map = TrayShadowMap::from_parts(
        -0.9,
        [0.0; 2],
        3.0,
        1,
        vec![0.05; 20],
        vec![[0.05; 3]],
        TrayShadowKey(1),
    );
    let lambdas: [f32; 8] = std::array::from_fn(|k| 380.0 + 400.0 * k as f32 / 7.0);
    let bases = lambdas.map(SpectralBasis::at);
    let dir = Vec3::new(0.2, -1.0, 0.1).normalize();
    for preset in LightingPreset::ALL {
        let environment = preset
            .studio(1.0, 0.84, 1.2)
            .with_backdrop(0.7)
            .with_tray_shadow(Some(&map));
        let lights = environment
            .studio_lights()
            .expect("a studio preset builds studio lights");
        assert!(
            map.factors_for(Vec3::ZERO, dir, &lambdas).is_some(),
            "the ray must land inside the map"
        );
        DIRECTION_LIGHTING_BASES.with(|count| count.set(0));
        let _ = sample_environment_channels_at(
            environment,
            Vec3::ZERO,
            dir,
            &lambdas,
            Some(&lights),
            Vec3::Y,
        );
        assert_eq!(
            DIRECTION_LIGHTING_BASES.with(std::cell::Cell::get),
            1,
            "{preset:?} one-shot"
        );
        DIRECTION_LIGHTING_BASES.with(|count| count.set(0));
        let _ = sample_environment_channels_at_with_bases(
            environment,
            Vec3::ZERO,
            dir,
            &lambdas,
            &bases,
            Some(&lights),
            Vec3::Y,
        );
        assert_eq!(
            DIRECTION_LIGHTING_BASES.with(std::cell::Cell::get),
            1,
            "{preset:?} with bases"
        );
    }
}

#[test]
fn studio_pose_replacements_match_cold_lighting_and_rebuild_only_stale_rigs() {
    let source = |yaw, pitch, shadow| {
        LightingPreset::RingLights
            .studio(1.0, yaw, pitch)
            .with_head_shadow(shadow)
    };
    let a = source(0.7, 0.9, 11.0);
    let initial = a.studio_lights().expect("studio");
    let material = GemMaterial::diamond();
    let a_pixels = trace_bits(a, Some(&initial), &material, false);
    assert!(a_pixels.iter().flatten().any(|bits| *bits != 0));
    for b in [
        source(0.2, 0.9, 11.0),
        source(0.7, 0.3, 11.0),
        source(0.7, 0.9, 45.0),
    ] {
        let own = b.studio_lights().expect("studio");
        assert!(!initial.is_for(&b));
        assert!(own.is_for(&b));
        assert!(
            initial.rig().key_dir != own.rig().key_dir
                || initial.head_shadow().map(f32::to_bits) != own.head_shadow().map(f32::to_bits)
        );
        let cold_b = trace_bits(b, Some(&own), &material, false);
        let before = StudioLights::builds();
        assert_eq!(trace_bits(b, Some(&initial), &material, false), cold_b);
        assert_eq!(StudioLights::builds() - before, 64);
        let before = StudioLights::builds();
        assert_eq!(trace_bits(a, Some(&initial), &material, false), a_pixels);
        assert_eq!(StudioLights::builds() - before, 0);
    }
    let lower_exposure = LightingPreset::RingLights
        .studio(0.5, 0.7, 0.9)
        .with_head_shadow(11.0);
    assert!(initial.is_for(&lower_exposure));
    let before = StudioLights::builds();
    let relit = trace_bits(lower_exposure, Some(&initial), &material, false);
    assert_eq!(StudioLights::builds() - before, 0);
    assert_ne!(relit, a_pixels);
    assert_eq!(relit, trace_bits(lower_exposure, None, &material, false));
}
