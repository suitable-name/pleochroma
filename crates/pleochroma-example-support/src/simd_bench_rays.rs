//! The fixed ray set and the checksum comparison of `simd_bench`, in a module the example and
//! `tests/simd_bench_rays.rs` both use, so the test runs the code the example runs.

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{
            LightingPreset, Ray, TraceRay, build_plane_soa, hash_u32,
            trace_spectral_ray_with_finish_soa, unit_from_u32,
        },
    },
};

/// How many rays of the fixed set `simd_bench` traces.
pub const TRACER_SAMPLES: u32 = 60_000;

/// The tracer checksum of `simd_bench`: [`tracer_checksum`] of [`TRACER_SAMPLES`] rays.
///
/// Measured on the Linux server (test profile). `tests/simd_bench_rays.rs` traces the same
/// rays against it in the plain test run. Re-taken with
/// `cargo run --profile probe -p pleochroma --example simd_bench -- --rebaseline` after a
/// deliberate numerical change.
// The value is within 1.4 SE of the branching estimator at 60000 rays.
pub const TRACER_CHECKSUM: Vec3 = Vec3::new(15135.456, 17338.73, 17315.701);

/// Relative tolerance of the tracer comparison: the pinned digits are the printed f32 values.
pub const TRACER_TOLERANCE: f32 = 1e-6;

/// The sum of the traced radiance of rays `0..samples` of the fixed set through a Tourmaline
/// round brilliant (24 bounces, ring lights).
///
/// # Panics
///
/// When the built-in Tourmaline material is missing.
#[must_use]
pub fn tracer_checksum(samples: u32) -> Vec3 {
    let planes = StandardGemCuts::standard_round_brilliant();
    // Bare built-in on purpose (scale 1.0, no `material_for_stone`): a fixed material for a
    // checksum that pins the numerics, not the render's color scale.
    let material = GemMaterial::by_name("Tourmaline").expect("built-in material");
    let lighting = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    // One `PlanesSoA32` arena for every sample, the case `build_plane_soa` is meant for; the
    // output is bit-identical to rebuilding it per sample.
    let plane_soa = build_plane_soa(&planes);
    let mut checksum = Vec3::ZERO;
    for s in 0..samples {
        checksum += trace_spectral_ray_with_finish_soa(
            TraceRay {
                initial_ray: sample_ray(s),
                max_bounces: 24,
                environment: lighting,
                rng_seed: s,
                hero_rand: unit_from_u32(hash_u32(s.wrapping_mul(7919))),
            },
            &planes,
            &plane_soa,
            &[],
            &material,
            None,
        );
    }
    checksum
}

/// Salt of the second hash draw: x and z of a ray come from two independent draws, so the set
/// covers a patch of the stone instead of one line across it.
const SECOND_DRAW_SALT: u32 = 0x9E37_79B9;

/// A hash of `s` as a number in `[0, 1)`.
const fn unit_hash(s: u32) -> f32 {
    unit_from_u32(hash_u32(s))
}

/// Ray number `s` of the fixed set: from above the stone, x and z of its direction drawn
/// independently from `s`.
#[must_use]
pub fn sample_ray(s: u32) -> Ray {
    let jitter_x = unit_hash(s);
    let jitter_z = unit_hash(s ^ SECOND_DRAW_SALT);
    Ray {
        origin: Vec3::new(0.0, 2.5, 0.0),
        dir: Vec3::new(
            0.30f32.mul_add(jitter_x, -0.15),
            -1.0,
            0.25f32.mul_add(jitter_z, 0.05),
        )
        .normalize(),
    }
}

/// The exit status of a `simd_bench` run: 1 when a checksum comparison in `matches` failed and
/// the run is not a `--rebaseline` run, else 0.
#[must_use]
pub fn exit_code_for(rebaseline: bool, matches: &[bool]) -> i32 {
    i32::from(!rebaseline && matches.iter().any(|ok| !ok))
}

/// Whether `got` matches the pinned `want` to the relative tolerance `tolerance` on every
/// component.
#[must_use]
pub fn checksum_matches(got: Vec3, want: Vec3, tolerance: f32) -> bool {
    got.to_array()
        .into_iter()
        .zip(want.to_array())
        .all(|(got, want)| (got - want).abs() <= tolerance * want.abs())
}
