//! Bit-exact golden values for `trace_spectral_ray`, `sample_studio_environment` and
//! `evaluate_gem_optical_metrics`, over a small diamond and sapphire case table.

use glam::Vec3;
use pleochroma::{
    color::metrics::evaluate_gem_optical_metrics,
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, Ray, hash_u32, sample_studio_environment, trace_spectral_ray},
    },
};
use std::hint::black_box;

use crate::fixtures::assert_golden;

/// One case of `studio_rig_trace_output_is_pinned_to_current_values`: ray, rng seed, lighting
/// preset, light yaw and pitch, then the expected diamond and sapphire XYZ bits.
type GoldenCase = (Ray, u32, LightingPreset, f32, f32, [u32; 3], [u32; 3]);

/// The case table of `studio_rig_trace_output_is_pinned_to_current_values`.
///
/// The diamond column (cubic) is unaffected by anisotropic-only changes. The ruby column
/// is really `GemMaterial::sapphire()` (uniaxial) and moves with the entry, internal and
/// exit birefringence handling.
///
/// Three of the four rows trace the axis ray `(0, 2.5, 0) -> -Y`, which goes table to culet at
/// normal incidence; only the third row is oblique.
fn golden_cases() -> [GoldenCase; 4] {
    [
        (
            Ray {
                origin: Vec3::new(0.0, 2.5, 0.0),
                dir: Vec3::new(0.0, -1.0, 0.0),
            },
            1337,
            LightingPreset::RingLights,
            0.85,
            0.95,
            [0x3c69_761f, 0x3c73_f6ed, 0x3c8a_01bc],
            // This ray hits the crown at exactly normal incidence with Sapphire's default
            // `c_axis == Vec3::Y`: the degenerate limit where the wave normal is parallel to
            // the optic axis and both eigenmodes collapse to one isotropic response at `n_o`.
            [0x3ae4_cb66, 0x3a8a_b110, 0x3bec_7e9f],
        ),
        (
            Ray {
                origin: Vec3::new(0.0, 2.5, 0.0),
                dir: Vec3::new(0.0, -1.0, 0.0),
            },
            42,
            LightingPreset::Incandescent,
            0.0,
            1.2,
            // The bits are for the optimised test profile: the studio sampler rounds a few ULP
            // differently from an unoptimised build (`[profile.test.package.pleochroma]`).
            [0x3ff8_59cf, 0x4000_e3bc, 0x4010_b5e0],
            // Same degenerate normal-incidence geometry along `c_axis` as the seed=1337 case.
            // The degenerate uniaxial entry goes through the general partial-Fresnel path, as
            // on the GPU. Sapphire uses its measured extraordinary-index curve n_e(lambda).
            [0x3d99_78d5, 0x3ccd_1d7e, 0x3ed6_37be],
        ),
        (
            Ray {
                origin: Vec3::new(0.3, 2.5, 0.1),
                dir: Vec3::new(-0.05, -1.0, 0.02).normalize(),
            },
            9001,
            LightingPreset::DarkSpotlight,
            2.1,
            0.4,
            // This oblique ray draws the EXTRAORDINARY eigenmode at the air-to-crystal entry and
            // reaches a real dispersive crystal-to-air exit with a live companion channel. It is
            // the case that exercises exit-event spectral splitting, unlike the other three.
            [0x3d22_0ccb, 0x3d2b_78d3, 0x3d45_c587],
            // A channel past its critical angle keeps its Stokes vector and path_pdf rather than
            // being scaled by the solved reflectance (1 up to rounding; `apply_tir_bounce`).
            [0x3a8a_b87c, 0x39a8_fbb2, 0x3bae_c642],
        ),
        (
            Ray {
                origin: Vec3::new(0.0, 10.0, 0.0),
                dir: Vec3::new(0.0, -1.0, 0.0),
            },
            7,
            LightingPreset::Daylight,
            std::f32::consts::PI,
            0.3,
            // The only case in this table using `LightingPreset::Daylight`, which
            // samples the tabulated CIE D65 measured spectrum rather than a smooth
            // 6500K Planckian.
            [0x3ccc_d18c, 0x3cdc_7304, 0x3ce4_6a4d],
            // Same degenerate normal-incidence geometry along `c_axis` as the seed=1337 case.
            [0x3a62_10d4, 0x3999_944e, 0x3b97_e2e2],
        ),
    ]
}

/// Pins the output bit for bit (`f32::to_bits()`) across diamond and sapphire rays, presets
/// and light poses. Any drift means the estimator or these metrics changed.
///
/// The tables record the code's current output. They are drift detectors, not independently
/// derived physics. Re-pin a table only after an intended change to the quantity it covers,
/// and name that change in the commit. The bits hold on the pinned platform only: Windows,
/// MSVC toolchain, `[profile.test.package.pleochroma] opt-level = 3`. An unoptimised build, a
/// different toolchain or another libm folds a `powf` or `exp` differently and moves them by a
/// few ULP without any physics change. Every platform traces and asserts finiteness, but the bit
/// comparison runs only on x86_64 Windows with MSVC (`fixtures::assert_golden`); the optimisation
/// level cannot be detected with `cfg!`, so it stays a documented requirement.
#[test]
fn studio_rig_trace_output_is_pinned_to_current_values() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let ruby = GemMaterial::sapphire();
    let cases = golden_cases();

    // Every row is traced before anything is compared, so one failing run prints the
    // whole table (all rows that drifted, not only the first).
    let mut got = Vec::with_capacity(cases.len());
    let mut want = Vec::with_capacity(cases.len());
    for (ray, seed, preset, lyaw, lpitch, expected_diamond, expected_ruby) in cases {
        let xyz_d = trace_spectral_ray(
            ray,
            &planes,
            &diamond,
            12,
            preset.studio(1.0, lyaw, lpitch),
            seed,
            (hash_u32(seed) as f32) / 4_294_967_295.0,
            None,
        );
        let xyz_r = trace_spectral_ray(
            ray,
            &planes,
            &ruby,
            12,
            preset.studio(1.0, lyaw, lpitch),
            seed,
            (hash_u32(seed) as f32) / 4_294_967_295.0,
            None,
        );
        assert!(
            xyz_d.is_finite() && xyz_r.is_finite(),
            "non-finite trace for seed {seed}: diamond {xyz_d:?}, sapphire {xyz_r:?}"
        );
        got.push((
            seed,
            preset,
            [xyz_d.x.to_bits(), xyz_d.y.to_bits(), xyz_d.z.to_bits()],
            [xyz_r.x.to_bits(), xyz_r.y.to_bits(), xyz_r.z.to_bits()],
        ));
        want.push((seed, preset, expected_diamond, expected_ruby));
    }
    // Printed in hex, the radix the tables are written in, so a re-pin is a copy.
    assert_golden(
        got == want,
        &format!(
            "diamond / sapphire trace drifted from the pinned baseline (seed, preset, diamond \
             bits, sapphire bits); re-pin only after an intended physics change\n got: {got:x?}\nwant: {want:x?}"
        ),
    );
}

/// `sample_studio_environment` direct sampling across a grid of directions, pinned bit for
/// bit on the platform named at `studio_rig_trace_output_is_pinned_to_current_values`.
#[test]
fn studio_environment_samples_are_pinned_to_current_values() {
    let env_dirs = [
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(0.5, 0.5, 0.5).normalize(),
        Vec3::new(-0.3, 0.2, 0.9).normalize(),
        Vec3::new(1.0, 0.0, 0.0),
    ];
    // Pinned for the optimised test profile, as the case table above.
    let env_expected: [[u32; 3]; 4] = [
        [0x3d95_c282, 0x3db0_45c3, 0x3dac_2599],
        [0x4160_feaa, 0x4184_69d1, 0x4181_5071],
        [0x3c9a_2cbb, 0x3cb5_7813, 0x3cb1_38c6],
        [0x3c91_97fc, 0x3cab_5e6d, 0x3ca7_5ba5],
    ];
    // The inputs go through `black_box` so that no build can fold this call at compile
    // time: a release build with LTO otherwise evaluates it in double precision and
    // lands hundreds of ULP from the run-time result the renderer produces.
    for (d, expected) in env_dirs.into_iter().zip(env_expected) {
        for (&lambda, &expected_bits) in [450.0f32, 550.0, 650.0].iter().zip(expected.iter()) {
            let v = sample_studio_environment(
                black_box(d),
                black_box(lambda),
                black_box(LightingPreset::RingLights),
                black_box(1.0),
                black_box(0.85),
                black_box(0.95),
            );
            assert!(
                v.is_finite(),
                "non-finite sample for dir {d:?}, lambda {lambda}"
            );
            assert_golden(
                v.to_bits() == expected_bits,
                &format!(
                    "sample_studio_environment drifted for dir {d:?}, lambda {lambda}: got {:#x}, \
                     want {expected_bits:#x}",
                    v.to_bits()
                ),
            );
        }
    }
}

/// `evaluate_gem_optical_metrics` golden values at a face-up pose; any change to the metrics
/// moves them. Five of the six metric fields are pinned (`doubling_arcmin` is not). Pinned
/// bit for bit on the platform named at `studio_rig_trace_output_is_pinned_to_current_values`.
/// Scintillation was re-pinned because its time term is a rock now, no longer a yaw.
#[test]
fn optical_metrics_are_pinned_to_current_values() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let diamond = GemMaterial::diamond();
    let m = evaluate_gem_optical_metrics(
        &planes,
        &diamond,
        0.0,
        0.45,
        LightingPreset::RingLights.studio(1.0, 0.85, 0.95),
    );
    let got = [
        m.brilliance_pct.to_bits(),
        m.fire_index.to_bits(),
        m.scintillation_pct.to_bits(),
        m.windowing_pct.to_bits(),
        m.extinction_pct.to_bits(),
    ];
    assert!(
        [
            m.brilliance_pct,
            m.fire_index,
            m.scintillation_pct,
            m.windowing_pct,
            m.extinction_pct
        ]
        .iter()
        .all(|v| v.is_finite()),
        "non-finite optical metrics: {m:?}"
    );
    let want = [
        0x418f_4899,
        0x40b5_ed0c,
        // Previous value not recorded (re-pinned before the convention was applied).
        0x4228_67b1,
        0x4213_c2dd,
        0x4234_98d6,
    ];
    assert_golden(
        got == want,
        &format!(
            "evaluate_gem_optical_metrics drifted from the pinned baseline; re-pin only after an \
             intended physics change\n got: {got:x?}\nwant: {want:x?}"
        ),
    );
}
