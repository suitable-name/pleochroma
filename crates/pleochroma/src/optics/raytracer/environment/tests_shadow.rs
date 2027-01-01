//! Position-aware lookups and escape paths through an emerald cut.

use super::{
    LightingPreset, TrayShadowKey, TrayShadowMap, sample_environment_channel,
    sample_environment_channel_at, sample_environment_channels, sample_environment_channels_at,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            DEFAULT_HEAD_SHADOW_DEG, Ray, StudioLights, TraceRay, hash_u32, trace_spectral_ray,
        },
    },
};
use glam::Vec3;

/// The lights of the pose `(0.84, 1.2)` that the lookups of these tests share, with the default
/// head-shadow size of `LightingPreset::studio`.
fn pose_lights() -> StudioLights {
    StudioLights::new(0.84, 1.2, DEFAULT_HEAD_SHADOW_DEG)
}

#[test]
fn without_a_map_the_lookup_is_unchanged() {
    let rig = pose_lights();
    let lambdas = [391.0, 477.0, 535.0, 701.0];
    for preset in LightingPreset::ALL {
        let env = preset.studio(1.2, 0.84, 1.2).with_backdrop(0.7);
        for i in 0..48 {
            let y = (i as f32 + 0.5) / 24.0 - 1.0;
            let (s, c) = (i as f32 * 2.4).sin_cos();
            let r = y.mul_add(-y, 1.0).sqrt();
            let dir = Vec3::new(r * c, y, r * s);
            for origin in [Vec3::ZERO, Vec3::Y, Vec3::new(4.0, -0.2, 2.0)] {
                let packet =
                    sample_environment_channels_at(env, origin, dir, &lambdas, Some(&rig), Vec3::Y);
                let old = sample_environment_channels(env, dir, &lambdas, Some(&rig), Vec3::Y);
                assert_eq!(packet.map(f32::to_bits), old.map(f32::to_bits));
                let single = sample_environment_channel_at(
                    env,
                    origin,
                    dir,
                    lambdas[0],
                    Some(&rig),
                    Vec3::Y,
                );
                assert_eq!(
                    single.to_bits(),
                    sample_environment_channel(env, dir, lambdas[0], Some(&rig), Vec3::Y).to_bits()
                );
            }
        }
    }
}

/// A hashed value in `[0, 1]` for `seed`.
fn hashed_unit(seed: u32) -> f32 {
    (hash_u32(seed) >> 8) as f32 / 16_777_215.0
}

/// A tray landing evaluates the direction once and finishes each channel with its own tray:
/// every element equals the single-wavelength path with that channel's tray, bit for bit, for
/// every lighting model. The single-wavelength path runs through the same split of the lighting,
/// so this checks the helper against that path; `the_tray_is_seen_by_every_bounce` (`tests_tray.rs`)
/// and `default_head_shadow_is_bit_identical_to_the_unparameterised_call` (tests.rs) hold that
/// path for every lighting model.
///
/// The Planckian `exp` and `powi` of the spectral power compiled in two inlined copies make
/// the landing differ from the per-channel path by 1 ulp for the light tent, so both paths
/// read `LightingPreset::spectral_power`, one compiled copy.
#[test]
fn the_tray_landing_matches_the_per_channel_path() {
    let rig = pose_lights();
    let observer = Vec3::new(0.3, 0.8, 0.5).normalize();
    let lambdas: [f32; 8] = std::array::from_fn(|k| 380.0 + 400.0 * k as f32 / 7.0);
    for (p, preset) in (0u32..).zip(LightingPreset::ALL) {
        let env = preset.studio(1.2, 0.84, 1.2);
        let super::EnvironmentSource::Studio {
            exposure,
            head_shadow_deg,
            ..
        } = env
        else {
            panic!("a studio preset builds a studio environment");
        };
        let shadow = super::head_shadow_cosines(head_shadow_deg);
        for i in 0..300u32 {
            let seed = p * 100_000 + i * 16;
            let y = hashed_unit(seed).mul_add(2.0, -1.0);
            let phi = hashed_unit(seed + 1) * std::f32::consts::TAU;
            let r = y.mul_add(-y, 1.0).sqrt();
            let dir = Vec3::new(r * phi.cos(), y, r * phi.sin());
            let mut tray_seed = seed + 2;
            let trays: [f32; 8] = std::array::from_fn(|_| {
                let tray = (hashed_unit(tray_seed) * 1.5).max(1.0e-6);
                tray_seed += 1;
                tray
            });
            let probe = super::rig::StudioProbe {
                dir,
                lighting_preset: preset,
                exposure,
                rig: rig.rig(),
                observer,
                shadow,
                sky_axis: Vec3::Y,
            };
            let got =
                super::rig::sample_studio_environment_channels_with_trays(&probe, &lambdas, &trays);
            for k in 0..8 {
                let want = sample_environment_channel(
                    env.with_backdrop(trays[k]),
                    dir,
                    lambdas[k],
                    Some(&rig),
                    observer,
                );
                assert_eq!(
                    got[k].to_bits(),
                    want.to_bits(),
                    "{preset:?} dir {i} ch {k}"
                );
            }
        }
    }
}

/// Every direction on a spiral over the sphere, `y` running from -1 to 1.
pub(super) fn sphere_dirs() -> impl Iterator<Item = Vec3> {
    (0..48).map(|i| {
        let y = (i as f32 + 0.5) / 24.0 - 1.0;
        let (s, c) = (i as f32 * 2.4).sin_cos();
        let r = y.mul_add(-y, 1.0).sqrt();
        Vec3::new(r * c, y, r * s)
    })
}

/// Asserts the origin-aware lookups equal the directional ones bit for bit.
fn assert_same_as_directional(env: super::EnvironmentSource<'_>, dir: Vec3, origin: Vec3) {
    assert_same_as_reference(env, env, dir, origin);
}

/// Asserts the origin-aware lookups of `env` equal the directional lookups of `reference` bit
/// for bit.
pub(super) fn assert_same_as_reference(
    env: super::EnvironmentSource<'_>,
    reference: super::EnvironmentSource<'_>,
    dir: Vec3,
    origin: Vec3,
) {
    let rig = pose_lights();
    let lambdas = [391.0, 477.0, 535.0, 701.0];
    let packet = sample_environment_channels_at(env, origin, dir, &lambdas, Some(&rig), Vec3::Y);
    let old = sample_environment_channels(reference, dir, &lambdas, Some(&rig), Vec3::Y);
    assert_eq!(packet.map(f32::to_bits), old.map(f32::to_bits));
    let single = sample_environment_channel_at(env, origin, dir, lambdas[0], Some(&rig), Vec3::Y);
    assert_eq!(
        single.to_bits(),
        sample_environment_channel(reference, dir, lambdas[0], Some(&rig), Vec3::Y).to_bits()
    );
}

#[test]
fn a_map_with_backdrop_zero_is_ignored() {
    let map = dark_map();
    for preset in LightingPreset::ALL {
        let env = preset
            .studio(1.2, 0.84, 1.2)
            .with_backdrop(0.0)
            .with_tray_shadow(Some(&map));
        for dir in sphere_dirs() {
            for origin in [Vec3::ZERO, Vec3::Y, Vec3::new(0.5, -0.2, 0.3)] {
                assert_same_as_directional(env, dir, origin);
            }
        }
    }
}

#[test]
fn an_hdr_source_ignores_an_attached_map() {
    let map = dark_map();
    let panorama = crate::renderer::env_map::EnvironmentMap::uniform(4, 2, [0.6, 0.4, 0.2]);
    let env = super::EnvironmentSource::hdr_at(&panorama, 1.5).with_tray_shadow(Some(&map));
    for dir in sphere_dirs() {
        for origin in [Vec3::ZERO, Vec3::new(0.5, -0.2, 0.3)] {
            assert_same_as_directional(env, dir, origin);
        }
    }
}

#[test]
fn upward_rays_never_read_the_map() {
    let map = dark_map();
    for preset in LightingPreset::ALL {
        let env = preset
            .studio(1.2, 0.84, 1.2)
            .with_backdrop(0.7)
            .with_tray_shadow(Some(&map));
        for dir in sphere_dirs().filter(|dir| dir.y > 0.0) {
            for origin in [Vec3::ZERO, Vec3::Y, Vec3::new(0.5, -0.2, 0.3)] {
                assert_same_as_directional(env, dir, origin);
            }
        }
    }
}

fn dark_map() -> TrayShadowMap {
    TrayShadowMap::from_parts(
        -0.9,
        [0.0; 2],
        3.0,
        1,
        vec![0.05; 20],
        vec![[0.05; 3]],
        TrayShadowKey(1),
    )
}

/// A 2x2 map whose left texel column is dark (`0.2`) and right column bright (`0.8`), over the
/// square `[-1, 1]^2` of the tray plane `y = -0.9`.
fn gradient_map() -> TrayShadowMap {
    let texel_factor = |texel: usize| if texel % 2 == 0 { 0.2 } else { 0.8 };
    TrayShadowMap::from_parts(
        -0.9,
        [0.0; 2],
        1.0,
        2,
        (0..4 * super::TRAY_SHADOW_BANDS)
            .map(|k| texel_factor(k / super::TRAY_SHADOW_BANDS))
            .collect(),
        (0..4).map(|texel| [texel_factor(texel); 3]).collect(),
        TrayShadowKey(2),
    )
}

/// The factor a ray reads depends on where it starts: straight down over the left texel centre
/// it reads `0.2`, over the right one `0.8`, and past the map edge the backdrop is unchanged.
/// A texel centre of a 2x2 map sits at `u = -+0.5`, so the interpolation weights are exactly
/// zero and the factor is the texel value to the bit.
#[test]
fn the_lookup_reads_the_texel_under_the_ray_origin() {
    let map = gradient_map();
    let rig = pose_lights();
    let lambdas = [391.0, 477.0, 535.0, 701.0];
    let base = LightingPreset::LightTent
        .studio(1.0, 0.84, 1.2)
        .with_backdrop(0.7);
    let env = base.with_tray_shadow(Some(&map));
    let dir = -Vec3::Y;
    let mut seen = Vec::new();
    for (x, factor) in [(-0.5_f32, 0.2_f32), (0.5, 0.8), (3.0, 1.0)] {
        let origin = Vec3::new(x, 1.0, 0.0);
        let reference = if x.abs() <= 1.0 {
            base.with_backdrop((0.7_f32 * factor).max(f32::MIN_POSITIVE))
        } else {
            base
        };
        let packet =
            sample_environment_channels_at(env, origin, dir, &lambdas, Some(&rig), Vec3::Y);
        let want = sample_environment_channels(reference, dir, &lambdas, Some(&rig), Vec3::Y);
        assert_eq!(packet.map(f32::to_bits), want.map(f32::to_bits), "x = {x}");
        let single =
            sample_environment_channel_at(env, origin, dir, lambdas[0], Some(&rig), Vec3::Y);
        assert_eq!(
            single.to_bits(),
            sample_environment_channel(reference, dir, lambdas[0], Some(&rig), Vec3::Y).to_bits(),
            "x = {x}"
        );
        seen.push(packet.map(f32::to_bits));
    }
    assert_ne!(
        seen[0], seen[1],
        "the two texels must give different radiance"
    );
}

#[test]
fn far_from_the_stone_the_backdrop_is_unchanged() {
    let map = dark_map();
    let env = LightingPreset::LightTent
        .studio(1.0, 0.84, 1.2)
        .with_backdrop(0.9);
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    let ray = Ray {
        origin: Vec3::new(5.0, 2.5, 0.0),
        dir: -Vec3::Y,
    };
    let trace = |light| {
        trace_spectral_ray(
            TraceRay {
                initial_ray: ray,
                max_bounces: 32,
                environment: light,
                rng_seed: 7,
                hero_rand: 0.25,
            },
            &planes,
            &material,
            None,
        )
    };
    assert_eq!(
        trace(env).to_array().map(f32::to_bits),
        trace(env.with_tray_shadow(Some(&map)))
            .to_array()
            .map(f32::to_bits)
    );
}

#[test]
fn a_shadowed_window_is_darker() {
    let planes = StandardGemCuts::emerald_cut();
    let material = GemMaterial::diamond();
    let map = dark_map();
    let env = LightingPreset::LightTent
        .studio(1.0, 0.84, 1.2)
        .with_backdrop(0.9);
    let shadowed = env.with_tray_shadow(Some(&map));
    // Stay inside the table outline, where a lower radiance must have arrived through the stone.
    for i in 0..256 {
        let x = ((i % 16) as f32 - 7.5) / 16.0;
        let z = ((i / 16) as f32 - 7.5) / 16.0;
        let ray = Ray {
            origin: Vec3::new(x, 2.5, z),
            dir: Vec3::new(0.05, -1.0, 0.03).normalize(),
        };
        let trace = |light| {
            trace_spectral_ray(
                TraceRay {
                    initial_ray: ray,
                    max_bounces: 32,
                    environment: light,
                    rng_seed: hash_u32(i),
                    hero_rand: 0.5,
                },
                &planes,
                &material,
                None,
            )
            .y
        };
        let lit = trace(env);
        if lit > 0.0 && trace(shadowed) < 0.95 * lit {
            return;
        }
    }
    panic!("no window of the emerald cut resolved its shadowed backdrop");
}
