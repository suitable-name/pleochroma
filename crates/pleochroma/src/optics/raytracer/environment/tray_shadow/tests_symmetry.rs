//! The quarter-turn symmetry of a round brilliant's shadow, judged texel by texel against the
//! noise of two builds with independent random streams.

use super::{
    build::{BuildSettings, TrayShadowInput, build_with_energy},
    rng::SplitMix64,
    *,
};
use crate::{
    geometry::{cuts::StandardGemCuts, tool::StoneGeometry},
    optics::{materials::GemMaterial, raytracer::environment::LightingPreset},
};
use std::sync::atomic::AtomicBool;

/// The band compared, the ninth of the twenty.
const BAND: usize = 8;

/// Under a symmetric truth the summed squared quarter-turn differences and the summed squared
/// differences of the two streams both have the expectation `2 sigma^2` per texel, so their
/// ratio is about 1. With a few dozen effective samples its standard deviation is about 0.3;
/// the bound leaves more than four of them.
const LIMIT: f64 = 2.5;

/// The fewest texels that must carry repeat noise for the bound to mean anything.
const MIN_NOISY_TEXELS: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    /// A texel of either map is not finite.
    NotFinite,
    /// The signal does not stand out of the noise, so every turn of it looks alike.
    Flat,
    /// Too few texels differ between the streams to estimate the noise.
    TooFewSamples,
    /// The quarter-turn differences exceed what the noise explains.
    Asymmetric,
}

/// Every third texel in each direction (the sigma 0.75 blur correlates neighbours within two
/// texels), without the border band where the fade enters.
fn sampled(n: usize) -> impl Iterator<Item = (usize, usize)> {
    let margin = (n * 3 / 32).max(3);
    (margin..n - margin)
        .step_by(3)
        .flat_map(move |j| (margin..n - margin).step_by(3).map(move |i| (i, j)))
}

/// Judges the `n` by `n` map `first` against its own quarter turn `(i, j) -> (j, n-1-i)`, which
/// is exact on the centred square grid and a symmetry of the round brilliant's 8-fold rotation
/// whatever its azimuth. (A mirror is left out: whether a mirror line lies on a map axis
/// depends on how the cut is turned.) `repeat` is the same map built with other random
/// streams. The differences are squared, so opposite errors cannot cancel.
fn quarter_turn(first: &[f32], repeat: &[f32], n: usize) -> Result<(), Fault> {
    if first.iter().chain(repeat).any(|v| !v.is_finite()) {
        return Err(Fault::NotFinite);
    }
    let at = |map: &[f32], i: usize, j: usize| f64::from(map[j * n + i]);
    let (mut turned, mut noise, mut sum, mut sum_squares) = (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64);
    let (mut count, mut differing) = (0_usize, 0_usize);
    for (i, j) in sampled(n) {
        let value = at(first, i, j);
        turned += (value - at(first, j, n - 1 - i)).powi(2);
        let again = value - at(repeat, i, j);
        noise = again.mul_add(again, noise);
        differing += usize::from(again != 0.0);
        sum += value;
        sum_squares = value.mul_add(value, sum_squares);
        count += 1;
    }
    if differing < MIN_NOISY_TEXELS {
        return Err(Fault::TooFewSamples);
    }
    let count = count as f64;
    let mean = sum / count;
    let signal = mean.mul_add(-mean, sum_squares / count);
    // The variance of one estimate is half the mean squared stream difference.
    if signal <= 4.0 * noise / (2.0 * count) {
        return Err(Fault::Flat);
    }
    if turned > LIMIT * noise {
        return Err(Fault::Asymmetric);
    }
    Ok(())
}

/// One band of the round brilliant's shadow under the ISO hemisphere, built with the random
/// streams `stream`.
fn shadow_band(size: u32, dirs: u32, photons: u64, stream: u64) -> (Vec<f32>, usize) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let input = TrayShadowInput {
        geom: StoneGeometry::planes_only(&planes),
        material: &material,
        preset: LightingPreset::IsoHemisphere,
        yaw: 0.0,
        pitch: 0.6,
        max_bounces: 32,
    };
    // Past the scope check of the public builders: the even dome is what makes the quarter turn
    // a symmetry of the light.
    let (map, _energy) = build_with_energy(
        &input,
        TrayShadowQuality::Preview,
        &AtomicBool::new(false),
        &mut |_| {},
        BuildSettings {
            resolution: size,
            directions: dirs,
            photons,
            threads: 1,
            photon_chunk_size: 4_096,
            stream,
        },
    )
    .expect("valid shadow");
    let n = usize::try_from(map.resolution()).expect("resolution fits usize");
    let values = map
        .factors()
        .iter()
        .skip(BAND)
        .step_by(TRAY_SHADOW_BANDS)
        .copied()
        .collect();
    (values, n)
}

/// The real builder's shadow has the stone's quarter-turn symmetry, at both
/// resolutions under the same rule.
fn check_symmetry(size: u32, dirs: u32, photons: u64) {
    let (first, n) = shadow_band(size, dirs, photons, 0);
    let (repeat, _) = shadow_band(size, dirs, photons, 1);
    assert_eq!(quarter_turn(&first, &repeat, n), Ok(()));
}

#[test]
fn a_round_brilliant_casts_a_symmetric_shadow() {
    check_symmetry(32, 64, 200_000);
}

#[test]
#[ignore = "full-resolution rotational-symmetry reference is expensive; run with --ignored"]
fn a_round_brilliant_casts_a_symmetric_shadow_full() {
    check_symmetry(512, 1024, 12_000_000);
}

/// d01cbb82: the rule itself. A patterned map that is its own quarter turn passes; a shifted
/// bright region, errors that cancel in a signed mean, a flat map, a map without repeat noise
/// and a NaN each fail with their own fault. A signed-mean test, or one that lets NaN through,
/// fails here.
#[test]
fn the_symmetry_rule_rejects_asymmetric_flat_and_invalid_maps() {
    const N: usize = 32;
    let centre = (N as f32 - 1.0) / 2.0;
    let pattern = |noise_seed: u64| -> Vec<f32> {
        let mut rng = SplitMix64::for_chunk(noise_seed);
        (0..N * N)
            .map(|index| {
                let dx = (index % N) as f32 - centre;
                let dy = (index / N) as f32 - centre;
                let radius_sq = dx.mul_add(dx, dy * dy);
                let blob = 0.8 * (-radius_sq / 60.0).exp();
                0.004f32.mul_add(rng.next_f32() - 0.5, blob.mul_add(-1.0, 1.0))
            })
            .collect()
    };
    let (first, repeat) = (pattern(1), pattern(2));
    assert_eq!(quarter_turn(&first, &repeat, N), Ok(()));

    // A defect of the map is in both streams; in one stream alone it would count as noise.
    let shifted = |map: &[f32]| {
        let mut out = map.to_vec();
        for j in 4..13 {
            for i in 4..13 {
                out[j * N + i] += 0.3;
            }
        }
        out
    };
    assert_eq!(
        quarter_turn(&shifted(&first), &shifted(&repeat), N),
        Err(Fault::Asymmetric)
    );

    // Alternately raised and lowered samples: the signed differences sum to nothing.
    let paired = |map: &[f32]| {
        let mut out = map.to_vec();
        for (index, (i, j)) in sampled(N).enumerate() {
            out[j * N + i] += if index % 2 == 0 { 0.05 } else { -0.05 };
        }
        out
    };
    assert_eq!(
        quarter_turn(&paired(&first), &paired(&repeat), N),
        Err(Fault::Asymmetric)
    );

    let flat = vec![0.5; N * N];
    let flat_repeat: Vec<f32> = repeat
        .iter()
        .zip(&first)
        .map(|(r, f)| 0.5 + r - f)
        .collect();
    assert_eq!(quarter_turn(&flat, &flat_repeat, N), Err(Fault::Flat));
    assert_eq!(quarter_turn(&first, &first, N), Err(Fault::TooFewSamples));

    let mut invalid = first.clone();
    invalid[10 * N + 10] = f32::NAN;
    assert_eq!(quarter_turn(&invalid, &repeat, N), Err(Fault::NotFinite));
    assert_eq!(quarter_turn(&first, &invalid, N), Err(Fault::NotFinite));
}
