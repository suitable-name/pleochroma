//! Cost of the tilt-profile sweep over all axes on a standard round brilliant.
//!
//! `evaluate_all_axes_profiles_geom` traces every axis at every tilt step. The serial run
//! (`Some(1)`) is the per-core baseline for the parallel entry, which uses the machine's
//! parallelism.
//!
//! Run: `cargo bench -p pleochroma --bench tilt_sweep`.

use divan::black_box;
use pleochroma::{
    color::metrics::{
        AxisProfile, evaluate_all_axes_profiles_geom, evaluate_all_axes_profiles_geom_threaded,
    },
    geometry::{StandardGemCuts, tool::StoneGeometry},
    optics::{GemMaterial, raytracer::LightingPreset},
};

fn main() {
    divan::main();
}

/// Checks a sweep's output: every axis measured, finite and not dark at every tilt.
///
/// A sweep that broke would otherwise only show as a faster time. The check reads a few thousand
/// numbers, which is nothing next to the sweep that made them.
fn assert_profiles_valid(profiles: &[AxisProfile]) {
    assert!(!profiles.is_empty(), "the sweep returned no axis");
    for profile in profiles {
        assert!(profile.measured, "an axis of the sweep was not measured");
        assert!(
            profile.brilliance.iter().all(|value| value.is_finite()),
            "a brilliance value of the sweep is not finite"
        );
        assert!(
            profile.brilliance.iter().any(|value| *value > 0.0),
            "an axis of the sweep returns no light at any tilt"
        );
    }
}

/// The parallel sweep with the machine's parallelism (the cut app's call).
#[divan::bench(sample_count = 5, sample_size = 1)]
fn all_axes_parallel(bencher: divan::Bencher) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    bencher.bench_local(|| {
        let profiles = evaluate_all_axes_profiles_geom(
            black_box(StoneGeometry::planes_only(&planes)),
            black_box(&material),
            black_box(env),
        );
        assert_profiles_valid(&profiles);
        black_box(profiles)
    });
}

/// The serial sweep on the calling thread (`Some(1)`), the per-core baseline.
#[divan::bench(sample_count = 3, sample_size = 1)]
fn all_axes_serial(bencher: divan::Bencher) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let env = LightingPreset::RingLights.studio(1.0, 0.85, 0.95);
    bencher.bench_local(|| {
        let profiles = evaluate_all_axes_profiles_geom_threaded(
            black_box(StoneGeometry::planes_only(&planes)),
            black_box(&material),
            black_box(env),
            Some(1),
        );
        assert_profiles_valid(&profiles);
        black_box(profiles)
    });
}
