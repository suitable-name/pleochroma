//! Per-pixel z-score statistics shared by every statistical image comparison in this
//! crate: `estimator_check`'s Tier 3 CPU-vs-GPU checks and the cross-backend merge test
//! (`renderer::gpu::merge_tests`).
//!
//! One definition of the pass criteria, not one per caller: a pixel "fails" when its
//! two-sample z-score exceeds [`SIGMA_THRESHOLD`], and an image passes when the failing
//! count stays within a generous multiple of its binomial expectation AND no
//! 8-connected cluster of failing pixels is larger than [`MAX_CLUSTER_PIXELS`] (a
//! structured bias clusters; noise salts-and-peppers).

/// Per-pixel `|z|` above which a pixel counts as failing.
pub const SIGMA_THRESHOLD: f64 = 3.0;

/// Two-sided probability of `|z| > 3` under the null hypothesis (standard normal): ~0.27%.
pub const NULL_OVER_3_SIGMA_RATE: f64 = 0.0027;

/// Largest 8-connected cluster of failing pixels an image may contain and still pass.
pub const MAX_CLUSTER_PIXELS: usize = 6;

/// Welford online mean/M2 in f64 for accumulator stability (an analysis tool applied
/// after the f32 estimator produced its samples).
#[derive(Debug, Clone, Copy, Default)]
pub struct Welford {
    /// Samples seen.
    pub n: u64,
    /// Running mean.
    pub mean: f64,
    /// Running sum of squared deviations from the mean.
    pub m2: f64,
}

impl Welford {
    /// Adds one sample.
    pub fn update(&mut self, x: f64) {
        let Some(count) = self.n.checked_add(1) else {
            self.m2 = f64::NAN;
            return;
        };
        self.n = count;
        let delta = x - self.mean;
        self.mean += delta / self.n as f64;
        let delta2 = x - self.mean;
        self.m2 = delta.mul_add(delta2, self.m2);
    }

    /// Builds the statistics of `n` samples from their raw moments instead of one
    /// sample at a time.
    ///
    /// `sum` is `Σx`, `sum_sq` is `Σx²`, and `mean` is the mean the
    /// caller reports (normally `sum / n`, but a caller may supply the mean its own
    /// production buffer yields). Only a finite negative residual inside the f64
    /// roundoff envelope of the raw sums and final expansion is rounded to zero.
    #[cfg(test)]
    #[must_use]
    pub fn from_moments(n: u64, mean: f64, sum: f64, sum_sq: f64) -> Self {
        let n_f = n as f64;
        let m2 = (n_f * mean).mul_add(mean, 2.0f64.mul_add(-mean * sum, sum_sq));
        if n < 2
            || !mean.is_finite()
            || !sum.is_finite()
            || !sum_sq.is_finite()
            || sum_sq < 0.0
            || !m2.is_finite()
        {
            return Self {
                n,
                mean,
                m2: f64::NAN,
            };
        }
        let nu = (n_f + 8.0) * (f64::EPSILON / 2.0);
        let gamma = nu / (1.0 - nu);
        // Cauchy–Schwarz bounds the raw sums independently of the caller's displayed mean.
        let sum_limit = n_f.sqrt() * sum_sq.sqrt();
        if !sum_limit.is_finite()
            || nu >= 1.0
            || sum.abs() > 2.0_f64.mul_add(gamma, 1.0) * sum_limit
        {
            return Self {
                n,
                mean,
                m2: f64::NAN,
            };
        }
        let m2 = if m2 < 0.0 {
            let scale = (n_f * mean)
                .abs()
                .mul_add(mean.abs(), (2.0 * mean.abs()).mul_add(sum_limit, sum_sq));
            let roundoff = gamma * scale;
            if roundoff.is_finite() && -m2 <= roundoff {
                0.0
            } else {
                f64::NAN
            }
        } else {
            m2
        };
        Self { n, mean, m2 }
    }

    /// Whether this moment population can enter a comparison.
    #[must_use]
    pub fn valid(&self) -> bool {
        self.n >= 2 && self.mean.is_finite() && self.m2.is_finite() && self.m2 >= 0.0
    }

    /// Unbiased sample variance; `0.0` below two samples.
    #[must_use]
    pub fn variance(&self) -> f64 {
        if self.n < 2 {
            0.0
        } else {
            self.m2 / (self.n as f64 - 1.0)
        }
    }

    /// Squared standard error of the mean; `0.0` with no samples.
    #[must_use]
    pub fn standard_error_sq(&self) -> f64 {
        if self.n == 0 {
            0.0
        } else {
            self.variance() / self.n as f64
        }
    }
}

/// Relative difference within which two zero-variance means count as equal in [`z_score`].
///
/// The f32 estimators of the CPU and GPU land a constant pixel (a flat backdrop) a few
/// hundred ULPs apart at most; a wrong deterministic value differs by far more.
pub const ZERO_VARIANCE_REL_TOLERANCE: f64 = 1e-3;

/// Two-sample z-score of `b`'s mean against `a`'s, assuming the two sample sets are
/// independent (disjoint sample ranges).
///
/// Never lets a broken pixel pass as noise: a non-finite mean or variance (a NaN or infinite
/// sample on either side) gives `f64::INFINITY`, and so does a pair of zero-variance
/// (deterministic) sample sets whose means differ by more than
/// [`ZERO_VARIANCE_REL_TOLERANCE`]; two equal deterministic sets give `0.0`. Both rules count
/// the pixel as failing (`|z| > SIGMA_THRESHOLD`) and let it join a cluster.
#[must_use]
pub fn z_score(a: &Welford, b: &Welford) -> f64 {
    let se2 = a.standard_error_sq() + b.standard_error_sq();
    if !(a.valid() && b.valid() && se2.is_finite()) {
        return f64::INFINITY;
    }
    if se2 == 0.0 {
        let diff = (b.mean - a.mean).abs();
        let scale = a.mean.abs().max(b.mean.abs());
        return if diff <= ZERO_VARIANCE_REL_TOLERANCE.mul_add(scale, 1e-12) {
            0.0
        } else {
            f64::INFINITY
        };
    }
    let z = (b.mean - a.mean) / se2.sqrt();
    if z.is_finite() { z } else { f64::INFINITY }
}

/// The number of non-finite (NaN or infinite) values in `values`.
#[must_use]
pub fn count_non_finite(values: &[f32]) -> usize {
    values.iter().filter(|v| !v.is_finite()).count()
}

/// The shared pass criteria of a z-score comparison.
///
/// `over_sigma_count <= max(5 * expected_rate * total_pixels, 10)` AND the largest cluster
/// (`cluster_sizes` is sorted largest first, as [`connected_components`] returns it) is at
/// most [`MAX_CLUSTER_PIXELS`].
#[must_use]
pub fn passes_z_criteria(
    over_sigma_count: usize,
    total_pixels: usize,
    expected_rate: f64,
    cluster_sizes: &[usize],
) -> bool {
    if total_pixels == 0
        || over_sigma_count > total_pixels
        || !(0.0..=1.0).contains(&expected_rate)
        || cluster_sizes
            .iter()
            .any(|&count| count == 0 || count > over_sigma_count)
    {
        return false;
    }
    let expected_count = expected_rate * total_pixels as f64;
    let observed_ok = (over_sigma_count as f64) <= (expected_count * 5.0).max(10.0);
    let largest = cluster_sizes.first().copied().unwrap_or(0);
    observed_ok && largest <= MAX_CLUSTER_PIXELS
}

/// Number of standard errors of the image-aggregate mean z that [`mean_z_within_bound`] allows.
pub const MEAN_Z_SIGMA: f64 = 5.0;

/// Whether a pixel's two sample sets are stochastic.
///
/// That is: the sum of their squared standard errors is finite and above zero. A flat backdrop pixel (zero variance on both sides) has a z of exactly
/// `0.0` under the null and carries no information about the mean z.
#[must_use]
pub fn is_stochastic(a: &Welford, b: &Welford) -> bool {
    let se2 = a.standard_error_sq() + b.standard_error_sq();
    a.valid() && b.valid() && se2.is_finite() && se2 > 0.0
}

/// The largest allowed `|mean z|` of an image of `total_pixels` pixels of which
/// `stochastic_pixels` are stochastic ([`is_stochastic`]).
///
/// Under the null each stochastic pixel's z has unit variance and every other pixel's z is
/// exactly zero, so the mean over all `total_pixels` has standard error
/// `sqrt(stochastic_pixels) / total_pixels`; the bound is [`MEAN_Z_SIGMA`] of them.
#[must_use]
pub fn mean_z_bound(total_pixels: usize, stochastic_pixels: usize) -> f64 {
    MEAN_Z_SIGMA * (stochastic_pixels as f64).sqrt() / total_pixels.max(1) as f64
}

/// Whether the image-aggregate mean z is consistent with zero, within [`mean_z_bound`].
///
/// A bias that moves every pixel by a fraction of a sigma passes the per-pixel count and cluster
/// rules of [`passes_z_criteria`] and fails here. A NaN or infinite mean fails. With no
/// stochastic pixel the mean z must be exactly zero.
#[must_use]
pub fn mean_z_within_bound(mean_z: f64, total_pixels: usize, stochastic_pixels: usize) -> bool {
    total_pixels > 0
        && stochastic_pixels <= total_pixels
        && mean_z.abs() <= mean_z_bound(total_pixels, stochastic_pixels)
}

/// 8-connectivity connected-component sizes of `|z| > threshold` pixels in a `width x
/// height` grid, largest first.
///
/// Flood fill over 8-connected failing pixels: the four edge neighbors and the four diagonal
/// ones, so a diagonal line of failing pixels is one cluster. Connectivity matters more than a plain count: a
/// real porting bug leaves a connected region (one facet, one branch of the physics), while
/// independent per-sample noise lands as scattered singletons.
///
/// # Panics
///
/// Panics if `z_grid.len() != width * height`.
#[must_use]
pub fn connected_components(z_grid: &[f64], width: u32, height: u32, threshold: f64) -> Vec<usize> {
    let w = width as usize;
    let h = height as usize;
    assert_eq!(
        Some(z_grid.len()),
        w.checked_mul(h),
        "the z grid holds width * height values"
    );
    let mut visited = vec![false; z_grid.len()];
    let mut sizes = Vec::new();
    let mut stack = Vec::new();
    for start in 0..z_grid.len() {
        if visited[start] || z_grid[start].abs() <= threshold {
            continue;
        }
        stack.push(start);
        visited[start] = true;
        let mut size = 0usize;
        while let Some(idx) = stack.pop() {
            size += 1;
            let x = idx % w;
            let y = idx / w;
            for dy in [-1_isize, 0, 1] {
                for dx in [-1_isize, 0, 1] {
                    let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                    else {
                        continue;
                    };
                    if nx >= w || ny >= h {
                        continue;
                    }
                    let nidx = ny * w + nx;
                    if !visited[nidx] && z_grid[nidx].abs() > threshold {
                        visited[nidx] = true;
                        stack.push(nidx);
                    }
                }
            }
        }
        sizes.push(size);
    }
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    sizes
}

/// Per-pixel, per-channel statistics of a frame rendered in batches.
///
/// `batches[k][pixel]` is the sum of batch `k`'s `spp` samples of `pixel`: one production
/// `accumulate` call over its own sample range. Each batch mean is one observation, so the
/// statistics need no per-sample buffer and hold whatever a single sample's distribution is
/// (an importance-sampled map draw is heavy-tailed; a mean of several is close to normal).
///
/// # Panics
///
/// Panics if the batches differ in length.
#[cfg(test)]
#[must_use]
pub fn batch_mean_stats(batches: &[Vec<glam::Vec3>], spp: u32) -> Vec<[Welford; 3]> {
    assert!(spp > 0, "batch sample count must be positive");
    assert!(batches.len() >= 2, "insufficient batches");
    let pixels = batches.first().map_or(0, Vec::len);
    assert!(pixels > 0, "empty batch");
    let mut stats = vec![[Welford::default(); 3]; pixels];
    for (sample, batch) in batches.iter().enumerate() {
        assert_eq!(batch.len(), pixels, "batch {sample} length mismatch");
        for (pixel, (stat, sum)) in stats.iter_mut().zip(batch).enumerate() {
            for (component, (channel, value)) in stat.iter_mut().zip(sum.to_array()).enumerate() {
                assert!(
                    value.is_finite(),
                    "batch {sample}, pixel {pixel}, component {component}: non-finite value"
                );
                channel.update(f64::from(value) / f64::from(spp));
            }
        }
    }
    stats
}

/// Whether two batch-rendered `width x height` frames ([`batch_mean_stats`] over disjoint
/// sample ranges) estimate the same image, with a one-line summary for an assertion message.
///
/// A pixel fails when its largest per-channel `|z|` exceeds [`SIGMA_THRESHOLD`]; the frame
/// passes [`passes_z_criteria`] at the null rate of three channels. The batch-mean variance has
/// one degree of freedom fewer than the batches, so its Student tails exceed the normal rate a
/// little (0.43 % against 0.27 % per channel at 48 batches): the criteria's fivefold allowance
/// covers that.
#[cfg(test)]
#[must_use]
pub fn batch_frames_agree(
    a: &[[Welford; 3]],
    b: &[[Welford; 3]],
    width: u32,
    height: u32,
) -> (bool, String) {
    let count = match crate::renderer::scene_admission::FrameLayout::new(width, height) {
        Ok(layout) => layout.pixels(),
        Err(error) => {
            return (
                false,
                format!("invalid frame size {width} x {height}: {error}"),
            );
        }
    };
    if count == 0 || a.len() != count || b.len() != count {
        return (
            false,
            format!(
                "invalid frame lengths {} and {}, expected {count}",
                a.len(),
                b.len()
            ),
        );
    }
    let mut z = Vec::with_capacity(count);
    for (pixel, (pa, pb)) in a.iter().zip(b).enumerate() {
        let mut largest = 0.0_f64;
        for (component, (ma, mb)) in pa.iter().zip(pb).enumerate() {
            let score = z_score(ma, mb);
            if !score.is_finite() {
                return (
                    false,
                    format!(
                        "pixel {pixel}, component {component}: invalid moments or unequal deterministic means"
                    ),
                );
            }
            largest = largest.max(score.abs());
        }
        z.push(largest);
    }
    let over = z.iter().filter(|v| **v > SIGMA_THRESHOLD).count();
    let clusters = connected_components(&z, width, height, SIGMA_THRESHOLD);
    let passed = passes_z_criteria(over, z.len(), 3.0 * NULL_OVER_3_SIGMA_RATE, &clusters);
    let largest = clusters.first().copied().unwrap_or(0);
    let summary = format!(
        "{over} of {} pixels beyond {SIGMA_THRESHOLD} sigma, largest cluster {largest}",
        z.len()
    );
    (passed, summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_moments_and_batch_frames_reject_invalid_operands() {
        let good = Welford::from_moments(32, 1.0, 32.0, 32.0);
        assert!(good.valid());
        assert_eq!(z_score(&good, &good), 0.0);
        let raw = 32.0_f64.next_down();
        assert!(raw - 32.0 < 0.0);
        let roundoff = Welford::from_moments(32, 1.0, 32.0, raw);
        assert!(roundoff.valid());
        for malformed in [
            Welford::from_moments(1, 1.0, 1.0, 1.0),
            Welford::from_moments(32, 1.0, 32.0, 16.0),
            Welford::from_moments(32, 0.0, 32.0, 16.0),
            Welford::from_moments(32, 1.0, 32.0, f64::NAN),
            Welford::from_moments(32, 1.0, 32.0, f64::INFINITY),
        ] {
            assert!(!malformed.valid());
            assert!(z_score(&good, &malformed).is_infinite());
            assert!(z_score(&malformed, &good).is_infinite());
        }
        let a = [[good; 3]; 2];
        assert!(batch_frames_agree(&a, &a, 2, 1).0);
        assert!(!batch_frames_agree(&a, &a[..1], 2, 1).0);
        // A size whose pixel count overflows u32 is refused by the layout, not multiplied.
        let (agree, reason) = batch_frames_agree(&a, &a, 1 << 16, 1 << 16);
        assert!(!agree);
        assert!(reason.contains("invalid frame size"), "{reason}");
        let mut b = a;
        b[1][2].m2 = f64::NAN;
        let (pass, reason) = batch_frames_agree(&a, &b, 2, 1);
        assert!(!pass);
        assert!(reason.contains("pixel 1, component 2"), "{reason}");
    }

    /// A uniform factor error shifts the aggregate mean z past the bound while no pixel is
    /// an outlier, so the mean-z gate alone catches it.
    #[test]
    fn a_uniform_shift_fails_the_mean_bound_only() {
        let total = 48 * 48;
        assert!(mean_z_within_bound(0.02, total, total));
        assert!(!mean_z_within_bound(0.8, total, total));
        assert!(!mean_z_within_bound(-0.8, total, total));
        assert!(!mean_z_within_bound(f64::NAN, total, total));
        assert!(!mean_z_within_bound(f64::INFINITY, total, total));
        // The count and cluster rules alone let that shift through.
        assert!(passes_z_criteria(31, total, NULL_OVER_3_SIGMA_RATE, &[1]));
    }

    /// A flat backdrop does not widen the mean z gate. With 2304 pixels of which 576 are
    /// stochastic, a mean z of 0.08 would pass a bound of 0.104 (every pixel counted) and fails
    /// the bound of 0.052; with no stochastic pixel the mean z must be exactly zero.
    #[test]
    fn a_flat_backdrop_does_not_widen_the_mean_z_gate() {
        let (total, stochastic) = (2304, 576);
        let old_bound = MEAN_Z_SIGMA / f64::from(48_u32);
        assert!((old_bound - 0.104).abs() < 1e-3);
        assert!(0.08 <= old_bound);
        assert!((mean_z_bound(total, stochastic) - 0.052).abs() < 1e-3);
        assert!(!mean_z_within_bound(0.08, total, stochastic));
        assert!(mean_z_within_bound(0.04, total, stochastic));
        assert!(mean_z_within_bound(0.0, total, 0));
        assert!(!mean_z_within_bound(1e-9, total, 0));
    }

    /// A pixel is stochastic when either side has variance; a flat pixel and a
    /// non-finite one are not.
    #[test]
    fn a_pixel_is_stochastic_only_when_a_side_has_variance() {
        let mut noisy = Welford::default();
        let mut flat = Welford::default();
        for i in 0..4 {
            noisy.update(f64::from(i));
            flat.update(1.0);
        }
        assert!(is_stochastic(&noisy, &flat));
        assert!(is_stochastic(&flat, &noisy));
        assert!(!is_stochastic(&flat, &flat));
        assert!(!is_stochastic(&Welford::default(), &Welford::default()));
        let mut broken = Welford::default();
        broken.update(1.0);
        broken.update(f64::NAN);
        assert!(!is_stochastic(&broken, &flat));
    }

    /// The cluster sizes of a 12 x 12 grid with `z = 10` at `failing` (`(x, y)`), and whether
    /// the public criteria pass it.
    fn judge(failing: &[(usize, usize)]) -> (Vec<usize>, bool) {
        let mut grid = vec![0.0_f64; 144];
        for &(x, y) in failing {
            grid[y * 12 + x] = 10.0;
        }
        let clusters = connected_components(&grid, 12, 12, SIGMA_THRESHOLD);
        let passed = passes_z_criteria(failing.len(), 144, NULL_OVER_3_SIGMA_RATE, &clusters);
        (clusters, passed)
    }

    /// With the count cap at 10, seven connected failing pixels are
    /// rejected by the cluster rule alone. Fails without the cluster comparison, with
    /// 4-connectivity (the diagonal splits), with a cluster limit of 5 or 7, or without the
    /// count rule.
    #[test]
    fn seven_connected_pixels_fail_while_seven_separated_pixels_pass() {
        let diagonal: Vec<_> = (0..7).map(|i| (i, i)).collect();
        assert_eq!(judge(&diagonal), (vec![7], false));
        // Two cells apart: no two touch, not even at a corner.
        let separated: Vec<_> = (0..6).map(|i| (2 * i, 0)).chain([(0, 2)]).collect();
        assert_eq!(judge(&separated), (vec![1; 7], true));
        let six: Vec<_> = (0..6).map(|i| (i, i)).collect();
        assert_eq!(judge(&six), (vec![6], true));
        let eleven: Vec<_> = (0..6)
            .map(|i| (2 * i, 0))
            .chain((0..5).map(|i| (2 * i, 2)))
            .collect();
        assert_eq!(judge(&eleven), (vec![1; 11], false));
        // Two pixels that touch only at a corner are one cluster; two apart are two.
        let mut pair = vec![0.0_f64; 16];
        pair[0] = 5.0;
        pair[5] = 5.0;
        assert_eq!(connected_components(&pair, 4, 4, SIGMA_THRESHOLD), [2]);
        pair[5] = 0.0;
        pair[10] = 5.0;
        assert_eq!(connected_components(&pair, 4, 4, SIGMA_THRESHOLD), [1, 1]);
    }

    /// A z grid that is not `width * height` long panics instead of reading out of range.
    #[test]
    #[should_panic(expected = "width * height")]
    fn connected_components_rejects_a_mismatched_grid() {
        let _ = connected_components(&[0.0; 5], 2, 2, SIGMA_THRESHOLD);
    }
}
