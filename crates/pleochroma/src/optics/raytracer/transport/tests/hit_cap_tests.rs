//! The bounce cap of the loop and its hostile draws.
//!
//! - `the_hit_cap_count_is_the_clamped_budget`: a path that never leaves the stone reports the
//!   clamped budget, not the caller's.
//! - `a_nan_hero_draw_ends_without_hanging`, `a_nan_intensity_mid_path_ends_without_hanging`: the
//!   loop's iteration budget alone bounds a path whose draw or throughput is NaN.

use super::super::{
    super::{MAX_TRACER_BOUNCES, camera::Ray, environment::LightingPreset, sampling::hash_u32},
    PathTermination, TraceRay, trace_spectral_ray_with_finish_instrumented,
};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::GemMaterial,
    },
};
use glam::Vec3;

/// The oblique camera ray every test here shoots at the round brilliant's table.
fn table_ray() -> Ray {
    Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(0.18, -1.0, 0.07).normalize(),
    }
}

/// The seed and hero draw of sample `i`.
fn draws(i: u32) -> (u32, f32) {
    let seed = hash_u32(0xCA9 ^ i);
    (
        seed,
        crate::optics::raytracer::unit_from_u32(hash_u32(seed)),
    )
}

/// A path that never leaves the stone runs to the cap: with a budget of 1000 the loop runs
/// [`MAX_TRACER_BOUNCES`] iterations, and the count a `HitCap` reports is that clamped number.
///
/// The stone is lossless with an index of 30 (a critical angle under two degrees), so a path that
/// gets in stays in: the throughput never drops, so Russian roulette never fires either. About one
/// draw in eight enters (the interface reflects 87 percent of the light at that index).
#[test]
fn the_hit_cap_count_is_the_clamped_budget() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let trap = GemMaterial::new_custom("trap", 30.0, 0.0, 0.0, [0.0; 3]);
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let (mut capped, mut total) = (0u32, 0u32);
    for i in 0..300u32 {
        let (seed, hero_rand) = draws(i);
        let (radiance, count, termination) = trace_spectral_ray_with_finish_instrumented(
            TraceRay {
                initial_ray: table_ray(),
                max_bounces: 1000,
                environment,
                rng_seed: seed,
                hero_rand,
            },
            &planes,
            &[],
            &trap,
        );
        total += 1;
        assert!(radiance.is_finite(), "seed {seed}: {radiance:?}");
        assert!(
            count <= MAX_TRACER_BOUNCES,
            "seed {seed}: count {count} exceeds the {MAX_TRACER_BOUNCES} the loop can run \
             ({termination:?})"
        );
        if termination == PathTermination::HitCap {
            capped += 1;
            assert_eq!(count, MAX_TRACER_BOUNCES, "seed {seed}");
        }
    }
    assert!(
        capped > 0,
        "no path of {total} reached the cap: the premise of the test does not hold"
    );
}

/// A NaN hero draw puts NaN on every wavelength of the comb; the loop still ends within its
/// budget, and no radiance component is infinite.
#[test]
fn a_nan_hero_draw_ends_without_hanging() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    for name in ["Diamond", "Zircon"] {
        let material = GemMaterial::by_name(name)
            .unwrap_or_else(|| panic!("{name} must be a built-in material"));
        for i in 0..16u32 {
            let (radiance, count, termination) = trace_spectral_ray_with_finish_instrumented(
                TraceRay {
                    initial_ray: table_ray(),
                    max_bounces: 64,
                    environment,
                    rng_seed: draws(i).0,
                    hero_rand: f32::NAN,
                },
                &planes,
                &[],
                &material,
            );
            assert!(
                !radiance.to_array().iter().any(|c| c.is_infinite()),
                "{name}, sample {i}: {radiance:?}"
            );
            assert!(
                count <= 64,
                "{name}, sample {i}: count {count} ({termination:?})"
            );
        }
    }
}

/// A NaN absorption coefficient makes the throughput NaN at the first interior segment; the loop
/// still ends within its budget, the NaN reaches the radiance or the path is dropped, and nothing
/// becomes infinite.
#[test]
fn a_nan_intensity_mid_path_ends_without_hanging() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95);
    let poisoned =
        GemMaterial::new_custom("poisoned", 2.42, 0.0, 0.0, [0.0; 3]).with_chromophore_absorption(
            AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 60.0, f32::NAN)]),
        );
    for i in 0..64u32 {
        let (seed, hero_rand) = draws(i);
        let (radiance, count, termination) = trace_spectral_ray_with_finish_instrumented(
            TraceRay {
                initial_ray: table_ray(),
                max_bounces: 64,
                environment,
                rng_seed: seed,
                hero_rand,
            },
            &planes,
            &[],
            &poisoned,
        );
        assert!(
            !radiance.to_array().iter().any(|c| c.is_infinite()),
            "sample {i}: {radiance:?}"
        );
        assert!(count <= 64, "sample {i}: count {count} ({termination:?})");
    }
}
