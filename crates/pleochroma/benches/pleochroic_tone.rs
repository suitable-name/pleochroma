//! The face-up tone of a strongly pleochroic stone, through the public metrics call.
//!
//! Each case runs `evaluate_gem_optical_metrics_with_tone_geom_core` (the call the optimiser's
//! objectives make) on a standard round brilliant at the table-up pose under daylight: the grid
//! of entry rays is traced, every returned ray is offered to the tone accumulator, and the
//! accumulator turns them into a CIELAB colour. For a pleochroic material the accumulator keeps
//! every returned ray and evaluates one exponential per ray and wavelength at the end; for any
//! other material it mixes a 128-bin histogram.
//!
//! The tone is not callable alone (the accumulator is crate-private), so each pleochroic case has
//! a histogram twin: the same stone, the same optics and the same trace, with the absorption
//! tensor replaced by an isotropic one made of the ordinary-ray bands. The difference between a
//! case and its twin is the cost of the per-ray evaluation plus the per-ray principal-path split
//! in the trace; a profile of the case attributes the exponentials to `principal_transmittance`
//! in `color/metrics/tone.rs`.
//!
//! Cases:
//!
//! - `c9_tone_tanzanite`: biaxial, trichroic (three principal absorptions).
//! - `c9_tone_tanzanite_histogram`: its histogram twin.
//! - `c9_tone_tourmaline`: uniaxial negative, dichroic.
//! - `c9_tone_tourmaline_histogram`: its histogram twin.
//!
//! A fix of the item (binning the rays on the principal coordinates, or a coarser wavelength grid
//! for the mixture) should shorten the two pleochroic cases towards their twins; the twins
//! should not move.
//!
//! Run: `cargo bench -p pleochroma --bench pleochroic_tone`; one case:
//! `cargo bench -p pleochroma --bench pleochroic_tone -- c9_tone_tanzanite`.
//!
//! Profile, on the Linux server: `cargo bench -p pleochroma --bench pleochroic_tone --no-run`
//! (cargo prints the path of the bench binary), then
//! `perf record -g -- <path of the bench binary> --bench <case name>`.

use std::f32::consts::FRAC_PI_2;

use divan::black_box;
use pleochroma::{
    color::metrics::evaluate_gem_optical_metrics_with_tone_geom_core,
    geometry::{StandardGemCuts, tool::StoneGeometry},
    optics::{GemMaterial, absorption::AbsorptionTensor, raytracer::LightingPreset},
};

fn main() {
    divan::main();
}

/// A built-in material by name.
fn material(name: &str) -> GemMaterial {
    GemMaterial::by_name(name).expect("built-in material")
}

/// `material` with its absorption tensor replaced by an isotropic one of its ordinary-ray bands:
/// the same optics and trace, but the histogram tone path.
fn histogram_twin(mut material: GemMaterial) -> GemMaterial {
    let bands = material.absorption.o_ray.clone();
    material.absorption = AbsorptionTensor::isotropic(bands);
    material
}

/// Times one tone evaluation of `material` on a standard round brilliant.
fn tone(bencher: divan::Bencher, material: &GemMaterial) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let environment = LightingPreset::Daylight.studio(1.0, 0.85, 0.95);
    bencher.bench_local(|| {
        black_box(evaluate_gem_optical_metrics_with_tone_geom_core(
            StoneGeometry::planes_only(black_box(&planes)),
            black_box(material),
            0.0,
            FRAC_PI_2,
            black_box(environment),
        ))
    });
}

/// Tanzanite, a trichroic biaxial stone: every returned ray keeps its three principal paths.
///
/// Serves the pleochroic-tone finding (one exponential per ray and wavelength). A fix should
/// shorten this case towards [`c9_tone_tanzanite_histogram`].
#[divan::bench(sample_count = 20)]
fn c9_tone_tanzanite(bencher: divan::Bencher) {
    tone(bencher, &material("Tanzanite"));
}

/// Tanzanite with an isotropic tensor: the histogram tone on the same trace.
///
/// The reference for the finding's saving; it should not change with the fix.
#[divan::bench(sample_count = 20)]
fn c9_tone_tanzanite_histogram(bencher: divan::Bencher) {
    tone(bencher, &histogram_twin(material("Tanzanite")));
}

/// Tourmaline, a dichroic uniaxial stone: every returned ray keeps its principal paths.
///
/// Serves the pleochroic-tone finding on a uniaxial stone, whose trace returns up to twice as
/// many rays (ordinary and extraordinary). A fix should shorten this case towards
/// [`c9_tone_tourmaline_histogram`].
#[divan::bench(sample_count = 20)]
fn c9_tone_tourmaline(bencher: divan::Bencher) {
    tone(bencher, &material("Tourmaline"));
}

/// Tourmaline with an isotropic tensor: the histogram tone on the same trace.
///
/// The reference for the finding's saving; it should not change with the fix.
#[divan::bench(sample_count = 20)]
fn c9_tone_tourmaline_histogram(bencher: divan::Bencher) {
    tone(bencher, &histogram_twin(material("Tourmaline")));
}
