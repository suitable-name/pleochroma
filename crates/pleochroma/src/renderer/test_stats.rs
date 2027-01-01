//! CPU statistics helpers shared by the equivalence tests of the path cache.
//!
//! The helpers compare two streams of XYZ values by the z score of the difference of their means.
//! This module does not depend on the `gpu` feature: [`SIGMA_THRESHOLD`] and
//! [`NULL_OVER_3_SIGMA_RATE`] are the constants of `renderer/z_stats.rs`, re-exported, and
//! that module is compiled in every test build.

use glam::Vec3;

#[cfg(test)]
mod acceptance_paths;

pub use super::z_stats::{NULL_OVER_3_SIGMA_RATE, SIGMA_THRESHOLD};

use crate::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
    materials::GemMaterial,
    raytracer::{
        BACKDROP_GREY, EnvironmentSource, LightingPreset, cranley_patterson_rotate, hash_u32,
        radical_inverse_base,
    },
};

/// Maps a hash to `[0, 1)`, the draw range of the renderer (`unit_from_u32`).
fn unit_offset(hash: u32) -> f32 {
    crate::optics::raytracer::unit_from_u32(hash)
}

/// The seed and stratified hero draw of sample `i` of a test stream.
#[must_use]
pub fn draw(i: u32, salt: u32) -> (u32, f32) {
    let seed = hash_u32(i.wrapping_mul(0x9E37_79B9) ^ salt);
    let offset = unit_offset(hash_u32(salt));
    (
        seed,
        cranley_patterson_rotate(radical_inverse_base(i, 5), offset),
    )
}

/// Running Welford moments of a stream of XYZ values.
#[derive(Default)]
pub struct Stats {
    count: u32,
    mean: [f64; 3],
    m2: [f64; 3],
    first_invalid: Option<(u32, usize, f64)>,
}

impl Stats {
    /// Adds one value to the stream. An invalid observation stays attached to the stream.
    pub fn add(&mut self, value: Vec3) {
        self.add_f64(value.to_array().map(f64::from));
    }

    /// Adds an XYZ sum without rounding each aggregate to f32.
    ///
    /// # Panics
    ///
    /// When the stream already holds `u32::MAX` values.
    pub fn add_f64(&mut self, value: [f64; 3]) {
        let sample = self.count;
        self.count = self
            .count
            .checked_add(1)
            .expect("statistical population exceeds u32");
        for (component, v) in value.into_iter().enumerate() {
            if !v.is_finite() {
                self.first_invalid.get_or_insert((sample, component, v));
                continue;
            }
            let delta = v - self.mean[component];
            self.mean[component] += delta / f64::from(self.count);
            self.m2[component] = delta.mul_add(v - self.mean[component], self.m2[component]);
        }
    }

    /// The mean of component `i` of a valid stream.
    ///
    /// # Panics
    ///
    /// When the stream is not valid (a non-finite value, fewer than two samples, broken moments)
    /// or `i` is not a component index.
    #[must_use]
    pub fn mean(&self, i: usize) -> f64 {
        self.validate("mean")
            .unwrap_or_else(|error| panic!("{error}"));
        self.mean[i]
    }

    fn validate(&self, name: &str) -> Result<(), String> {
        if let Some((sample, component, v)) = self.first_invalid {
            return Err(format!(
                "{name}: sample {sample}, component {component}: non-finite value {v}"
            ));
        }
        if self.count < 2 {
            return Err(format!(
                "{name}: insufficient samples ({}; need at least 2)",
                self.count
            ));
        }
        for (component, (&mean, &m2)) in self.mean.iter().zip(&self.m2).enumerate() {
            if !mean.is_finite() || !m2.is_finite() || m2 < 0.0 {
                return Err(format!(
                    "{name}: component {component}: invalid moments ({mean}, {m2})"
                ));
            }
        }
        Ok(())
    }

    fn variance_of_mean(&self, i: usize) -> f64 {
        self.m2[i] / (f64::from(self.count - 1) * f64::from(self.count))
    }
}

/// Compares XYZ moments, retaining only the scores of components with nonzero variance.
/// Equal finite constants still count as compared; unequal constants fail.
///
/// # Errors
///
/// A message naming `label` when either stream is not valid, a spread or difference is not
/// finite, two constant streams differ, or a score is not finite.
pub fn component_zs(a: &Stats, b: &Stats, label: &str) -> Result<ZScores, String> {
    a.validate("first stream")
        .map_err(|error| format!("{label}: {error}"))?;
    b.validate("second stream")
        .map_err(|error| format!("{label}: {error}"))?;
    let mut scores = ZScores::default();
    for component in 0..3 {
        let (ma, mb) = (a.mean[component], b.mean[component]);
        let spread = (a.variance_of_mean(component) + b.variance_of_mean(component)).sqrt();
        let difference = ma - mb;
        if !spread.is_finite() || !difference.is_finite() {
            return Err(format!(
                "{label}, component {component}: non-finite spread or difference"
            ));
        }
        if spread == 0.0 {
            if difference != 0.0 {
                return Err(format!(
                    "{label}, component {component}: both streams are constant and differ ({ma} against {mb})"
                ));
            }
            scores.constants += 1;
            continue;
        }
        let score = difference / spread;
        if !score.is_finite() {
            return Err(format!(
                "{label}, component {component}: non-finite z score"
            ));
        }
        scores.variable.push(score);
    }
    Ok(scores)
}

/// Coverage and variable z scores, with exact finite constants counted separately.
#[derive(Debug, Default)]
pub struct ZScores {
    variable: Vec<f64>,
    constants: usize,
}

impl ZScores {
    pub fn extend(&mut self, other: &Self) {
        self.variable.extend_from_slice(&other.variable);
        self.constants += other.constants;
    }
}

impl std::ops::Deref for ZScores {
    type Target = [f64];

    fn deref(&self) -> &[f64] {
        &self.variable
    }
}

pub trait ZPopulation {
    fn population(&self) -> (&[f64], usize);
}

impl<T: AsRef<[f64]> + ?Sized> ZPopulation for T {
    fn population(&self) -> (&[f64], usize) {
        (self.as_ref(), 0)
    }
}

impl ZPopulation for ZScores {
    fn population(&self) -> (&[f64], usize) {
        (&self.variable, self.constants)
    }
}

/// Applies the same finite-score and Gaussian tail rules as the adaptive checks.
///
/// # Panics
///
/// When the scores or limit are invalid, a score reaches the limit, or the tail is too large.
pub fn assert_z_stats(zs: &(impl ZPopulation + ?Sized), limit: f64, label: &str) {
    let (zs, constants) = zs.population();
    if let Err(error) = z_stats_result(zs, constants, limit) {
        panic!("{label}: {error}, scores: {zs:?}");
    }
}

fn z_stats_result(zs: &[f64], constants: usize, limit: f64) -> Result<(), String> {
    if !limit.is_finite() || limit <= 0.0 {
        return Err(format!("invalid z limit {limit}"));
    }
    if zs.is_empty() {
        return if constants > 0 {
            Ok(())
        } else {
            Err("nothing was compared".to_owned())
        };
    }
    if let Some(sample) = zs.iter().position(|z| !z.is_finite()) {
        return Err(format!("score {sample}: non-finite z score {}", zs[sample]));
    }
    let worst = zs.iter().fold(0.0_f64, |a, z| a.max(z.abs()));
    if worst >= limit {
        return Err(format!("|z| = {worst:.2} (limit {limit})"));
    }
    let above_three = zs.iter().filter(|z| z.abs() > SIGMA_THRESHOLD).count();
    let allowed = allowed_above_three(zs.len());
    if above_three > allowed {
        return Err(format!(
            "{above_three} of {} values above 3 sigma (allowed {allowed})",
            zs.len()
        ));
    }
    Ok(())
}

/// How many of `count` z scores may exceed 3: twice the Gaussian rate, plus one value of slack
/// for a short list.
const fn allowed_above_three(count: usize) -> usize {
    // `ceil(2 * 0.0027 * n)` in integers: twice `NULL_OVER_3_SIGMA_RATE`, in units of 1e-4.
    (count * 54).div_ceil(10_000) + 1
}

/// `true` when `zs` passes the rule of [`assert_z_stats`] at `limit`: the list is not empty, every
/// `|z|` is below `limit` and no more values exceed 3 than that rule allows.
///
/// The staged rows decide on this whether to draw more samples before they assert.
#[must_use]
pub fn z_stats_hold(zs: &(impl ZPopulation + ?Sized), limit: f64) -> bool {
    let (zs, constants) = zs.population();
    z_stats_result(zs, constants, limit).is_ok()
}

/// A smooth studio environment without small lights, for stable statistics.
#[must_use]
pub fn smooth_environment() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere
        .studio(1.0, 0.4, 0.35)
        .with_backdrop(BACKDROP_GREY)
}

/// The sapphire of the benchmark in `benchmarks/render_accel`.
///
/// The built-in Sapphire with that job's band strengths and absorption path scale. Its ordinary
/// band at 585 nm lies between two nodes of the path cache's 50 nm comb.
#[must_use]
pub fn bench_sapphire() -> GemMaterial {
    let band = |center_nm: f32, width_nm: f32, peak: f32| AbsorptionBand {
        center_nm,
        width_nm,
        peak,
        shape: BandShape::GaussianEnergy,
    };
    let mut material = GemMaterial::sapphire();
    material.absorption = AbsorptionTensor::uniaxial(
        vec![
            band(585.0, 2_071.495_8, 2.01),
            band(744.0, 1_334.284_5, 0.887),
            band(457.0, 5_095.930_7, 0.433),
        ],
        vec![
            band(612.0, 3_170.518_3, 0.371),
            band(729.0, 2_104.194_8, 1.03),
            band(467.0, 4_743.037_6, 0.524),
        ],
    );
    material.with_absorption_path_scale(0.473_986_48)
}

/// The Daylight studio of that benchmark job: head shadow 16 degrees, surface glare 1.
#[must_use]
pub const fn bench_daylight() -> EnvironmentSource<'static> {
    LightingPreset::Daylight
        .studio(1.0, 0.85, 0.95)
        .with_head_shadow(16.0)
        .with_surface_glare(1.0)
}

/// The z scores (X, Y and Z of every position) of two sample streams over `positions` positions.
///
/// `first(position, i)` and `second(position, i)` give sample `i` of the two streams at a
/// position; the streams have `samples.0` and `samples.1` samples. A component where neither
/// stream varies has no z score: there the two finite constants must be equal, else the
/// function panics (`label` names the row). This is the engine-free core of the path cache's
/// `equivalence_zs`, for tests that have no `Shader`.
///
/// # Panics
///
/// When coverage is missing, a population is invalid or two constant components differ.
pub fn compare_streams(
    positions: usize,
    samples: (u32, u32),
    mut first: impl FnMut(usize, u32) -> Vec3,
    mut second: impl FnMut(usize, u32) -> Vec3,
    label: &str,
) -> ZScores {
    assert!(positions > 0, "{label}: no positions");
    let mut zs = ZScores::default();
    for position in 0..positions {
        let mut a = Stats::default();
        for i in 0..samples.0 {
            a.add(first(position, i));
        }
        let mut b = Stats::default();
        for i in 0..samples.1 {
            b.add(second(position, i));
        }
        zs.extend(
            &component_zs(&a, &b, &format!("{label}: position {position}"))
                .unwrap_or_else(|error| panic!("{error}")),
        );
    }
    zs
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::{
        NULL_OVER_3_SIGMA_RATE, SIGMA_THRESHOLD, Stats, assert_z_stats, compare_streams,
        component_zs, draw, smooth_environment, unit_offset, z_stats_hold,
    };

    #[test]
    fn stats_mean_and_z_of_known_streams() {
        let mut a = Stats::default();
        let mut b = Stats::default();
        for v in [1.0_f32, 2.0, 3.0, 4.0] {
            a.add(Vec3::splat(v));
            b.add(Vec3::splat(v + 10.0));
        }
        assert!((a.mean(0) - 2.5).abs() < 1e-12);
        assert!((b.mean(2) - 12.5).abs() < 1e-12);
        // Both variances of the mean are (5/3) / 4; the difference is -10.
        let spread = (2.0 * (5.0 / 3.0) / 4.0_f64).sqrt();
        let z = component_zs(&a, &b, "known streams").unwrap()[1];
        assert!((z + 10.0 / spread).abs() < 1e-9, "z = {z}");
    }

    #[test]
    fn z_is_none_for_constant_streams() {
        let mut a = Stats::default();
        let mut b = Stats::default();
        for _ in 0..4 {
            a.add(Vec3::ONE);
            b.add(Vec3::ONE);
        }
        assert!(component_zs(&a, &b, "constants").unwrap().is_empty());
    }

    #[test]
    fn assert_z_stats_accepts_small_and_rejects_large() {
        assert_z_stats(&[0.1, -0.5, 1.0, -1.2], 4.0, "small");
        let result = std::panic::catch_unwind(|| assert_z_stats(&[0.1, 5.0], 4.0, "large"));
        assert!(result.is_err());
        let result = std::panic::catch_unwind(|| assert_z_stats(&[], 4.0, "empty"));
        assert!(result.is_err());
    }

    #[test]
    fn statistics_reject_first_nonfinite_sample_in_each_operand_and_component() {
        for component in 0..3 {
            for bad_index in [0, 4, 7] {
                for bad_value in [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                    let mut good = Stats::default();
                    let mut bad = Stats::default();
                    for sample in 0..8 {
                        let positive = sample as f32 + 1.0;
                        let mut xyz = Vec3::new(positive, -positive, 0.5);
                        good.add(xyz);
                        if sample == bad_index {
                            xyz[component] = bad_value;
                        }
                        bad.add(xyz);
                    }
                    for (a, b, side) in [(&bad, &good, "first"), (&good, &bad, "second")] {
                        let error = component_zs(a, b, "poison").unwrap_err();
                        assert!(error.contains(&format!(
                            "{side} stream: sample {bad_index}, component {component}: non-finite"
                        )));
                    }
                }
            }
        }
    }

    #[test]
    fn welford_matches_scalar_two_pass_on_signed_high_offset_samples() {
        let rows: Vec<_> = (0..64)
            .map(|i| Vec3::new(1.0e6 + i as f32, -1.0e6 - i as f32, (i % 5) as f32))
            .collect();
        let mut stats = Stats::default();
        for row in &rows {
            stats.add(*row);
        }
        let n = rows.len() as f64;
        for component in 0..3 {
            let mean = rows
                .iter()
                .map(|row| f64::from(row[component]))
                .sum::<f64>()
                / n;
            let m2 = rows
                .iter()
                .map(|row| (f64::from(row[component]) - mean).powi(2))
                .sum::<f64>();
            assert!((stats.mean(component) - mean).abs() < 1e-12);
            assert!((stats.variance_of_mean(component) - m2 / (n * (n - 1.0))).abs() < 1e-12);
        }
    }

    #[test]
    fn adaptive_and_asserted_statistics_reject_invalid_limits_and_populations() {
        for limit in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -1.0] {
            assert!(!z_stats_hold(&[0.0], limit));
            assert!(std::panic::catch_unwind(|| assert_z_stats(&[0.0], limit, "limit")).is_err());
        }
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let zs = [0.0, value, -0.5];
            assert!(!z_stats_hold(&zs, 4.0));
            assert!(std::panic::catch_unwind(|| assert_z_stats(&zs, 4.0, "z")).is_err());
        }
        let mut one = Stats::default();
        one.add(Vec3::ONE);
        let empty = Stats::default();
        for bad in [&one, &empty] {
            assert!(
                component_zs(bad, bad, "insufficient")
                    .unwrap_err()
                    .contains("insufficient samples")
            );
        }
    }

    #[test]
    fn draw_is_deterministic_and_stratified_in_unit_interval() {
        for i in 0..64 {
            let (seed, hero) = draw(i, 7);
            assert_eq!((seed, hero), draw(i, 7));
            assert!((0.0..1.0).contains(&hero), "hero {hero}");
        }
        assert_ne!(draw(1, 7).0, draw(1, 8).0);
    }

    /// The largest hashes round up to 2^32 as `f32`; the offset must stay below 1.0.
    #[test]
    fn the_unit_offset_of_the_largest_hashes_stays_below_one() {
        for hash in [u32::MAX, u32::MAX - 1, u32::MAX - 63, 0xFFFF_FF80, 0] {
            let offset = unit_offset(hash);
            assert!((0.0..1.0).contains(&offset), "hash {hash:#x} gave {offset}");
        }
    }

    #[test]
    fn smooth_environment_builds() {
        let _environment = smooth_environment();
    }

    #[test]
    fn compare_streams_of_equal_noise_is_small() {
        // The same pseudo-random values in both streams: every difference of means is zero.
        let value = |position: usize, i: u32| {
            let (seed, hero) = draw(i, u32::try_from(position).expect("small position"));
            Vec3::new(hero, (seed & 0xFF) as f32 / 255.0, 0.5)
        };
        let zs = compare_streams(3, (200, 200), value, value, "equal noise");
        // The constant third component has no z score: two per position remain.
        assert_eq!(zs.len(), 6);
        assert!(zs.iter().all(|z| z.abs() < 1e-9), "{zs:?}");
        assert_z_stats(&zs, 4.0, "equal noise");
    }

    /// On the GPU side, a component where both streams are constant has no z
    /// score; when the two constants differ the comparison fails and names the position and the
    /// component.
    #[test]
    #[should_panic(expected = "position 1, component 2: both streams are constant and differ")]
    fn two_constant_streams_that_differ_fail_the_comparison() {
        let _ = compare_streams(
            3,
            (8, 8),
            |_, _| Vec3::new(1.0, 2.0, 3.0),
            |position, _| {
                if position == 1 {
                    Vec3::new(1.0, 2.0, 3.5)
                } else {
                    Vec3::new(1.0, 2.0, 3.0)
                }
            },
            "constant streams",
        );
    }

    /// Equal constants count as coverage and a varying component still gets its z score.
    #[test]
    fn two_constant_streams_that_agree_give_no_z_score_and_pass() {
        let same = |_: usize, _: u32| Vec3::splat(0.25);
        let equal = compare_streams(2, (8, 8), same, same, "equal");
        assert!(equal.is_empty());
        assert_z_stats(&equal, 4.0, "six equal constant components");
        let adjacent = |_: usize, _: u32| Vec3::splat(0.25_f32.next_up());
        assert!(
            std::panic::catch_unwind(|| compare_streams(2, (8, 8), same, adjacent, "adjacent"))
                .is_err()
        );
        let noisy = |offset: u32| {
            move |position: usize, i: u32| {
                let (_, hero) = draw(i + offset, u32::try_from(position).expect("small position"));
                Vec3::new(hero, 2.0, 3.0)
            }
        };
        let zs = compare_streams(2, (200, 200), noisy(0), noisy(1000), "mixed");
        assert_eq!(zs.len(), 2, "one z score per position, from X only");
        let zero = |_: usize, _: u32| Vec3::ZERO;
        assert_z_stats(
            &compare_streams(2, (8, 8), zero, zero, "zero"),
            4.0,
            "valid zero",
        );
        let result = std::panic::catch_unwind(|| {
            compare_streams(
                1,
                (8, 8),
                |_, _| Vec3::ZERO,
                |_, _| Vec3::new(0.0, 0.5, 0.0),
                "zero against constant",
            )
        });
        assert!(result.is_err());
    }

    #[test]
    fn constants_have_the_documented_values() {
        assert_eq!(SIGMA_THRESHOLD.to_bits(), 3.0_f64.to_bits());
        assert_eq!(NULL_OVER_3_SIGMA_RATE.to_bits(), 0.0027_f64.to_bits());
    }
}
