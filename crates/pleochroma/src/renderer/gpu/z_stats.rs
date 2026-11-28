//! Per-pixel z-score statistics shared by every statistical image comparison in this
//! crate: `estimator_check`'s Tier 3 CPU-vs-GPU checks and the cross-backend merge test
//! (`renderer::gpu::merge_tests`).
//!
//! One definition of the pass criteria, not one per caller: a pixel "fails" when its
//! two-sample z-score exceeds [`SIGMA_THRESHOLD`], and an image passes when the failing
//! count stays within a generous multiple of its binomial expectation AND no
//! 4-connected cluster of failing pixels is larger than [`MAX_CLUSTER_PIXELS`] (a
//! structured bias clusters; noise salts-and-peppers).

/// Per-pixel `|z|` above which a pixel counts as failing.
pub const SIGMA_THRESHOLD: f64 = 3.0;

/// Two-sided probability of `|z| > 3` under the null hypothesis (standard normal): ~0.27%.
pub const NULL_OVER_3_SIGMA_RATE: f64 = 0.0027;

/// Largest 4-connected cluster of failing pixels an image may contain and still pass.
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
        self.n += 1;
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
    /// production buffer yields). `m2 = Σ(x - mean)²`, expanded, clamped at zero
    /// against rounding.
    #[cfg(test)]
    #[must_use]
    pub fn from_moments(n: u64, mean: f64, sum: f64, sum_sq: f64) -> Self {
        let n_f = n as f64;
        let m2 = (n_f * mean).mul_add(mean, 2.0f64.mul_add(-mean * sum, sum_sq));
        Self {
            n,
            mean,
            m2: m2.max(0.0),
        }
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
    if !(se2.is_finite() && a.mean.is_finite() && b.mean.is_finite()) {
        return f64::INFINITY;
    }
    if se2 <= 0.0 {
        let diff = (b.mean - a.mean).abs();
        let scale = a.mean.abs().max(b.mean.abs());
        return if diff <= ZERO_VARIANCE_REL_TOLERANCE.mul_add(scale, 1e-12) {
            0.0
        } else {
            f64::INFINITY
        };
    }
    (b.mean - a.mean) / se2.sqrt()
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
    let expected_count = expected_rate * total_pixels as f64;
    let observed_ok = (over_sigma_count as f64) <= (expected_count * 5.0).max(10.0);
    let largest = cluster_sizes.first().copied().unwrap_or(0);
    observed_ok && largest <= MAX_CLUSTER_PIXELS
}

/// Number of standard errors of the image-aggregate mean z that [`mean_z_within_bound`] allows.
pub const MEAN_Z_SIGMA: f64 = 5.0;

/// Whether the image-aggregate mean z is consistent with zero.
///
/// Under the null each pixel's z has unit variance, so the mean over `total_pixels` pixels has
/// standard error `1 / sqrt(total_pixels)`; the bound is [`MEAN_Z_SIGMA`] of them. A bias that
/// moves every pixel by a fraction of a sigma passes the per-pixel count and cluster rules of
/// [`passes_z_criteria`] and fails here. A NaN or infinite mean fails.
#[must_use]
pub fn mean_z_within_bound(mean_z: f64, total_pixels: usize) -> bool {
    mean_z.abs() <= MEAN_Z_SIGMA / (total_pixels.max(1) as f64).sqrt()
}

/// 4-connectivity connected-component sizes of `|z| > threshold` pixels in a `width x
/// height` grid, largest first.
///
/// Flood fill over 4-connected failing pixels. Connectivity matters more than a plain count: a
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
        z_grid.len(),
        w * h,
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
            let neighbors = [
                (x.checked_sub(1), Some(y)),
                (Some(x + 1).filter(|&nx| nx < w), Some(y)),
                (Some(x), y.checked_sub(1)),
                (Some(x), Some(y + 1).filter(|&ny| ny < h)),
            ];
            for (nx, ny) in neighbors {
                if let (Some(nx), Some(ny)) = (nx, ny) {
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
    let pixels = batches.first().map_or(0, Vec::len);
    let mut stats = vec![[Welford::default(); 3]; pixels];
    for batch in batches {
        assert_eq!(batch.len(), pixels, "every batch covers the same pixels");
        for (stat, sum) in stats.iter_mut().zip(batch) {
            for (channel, value) in stat.iter_mut().zip(sum.to_array()) {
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
    let z: Vec<f64> = a
        .iter()
        .zip(b)
        .map(|(pa, pb)| {
            pa.iter()
                .zip(pb)
                .map(|(ca, cb)| z_score(ca, cb).abs())
                .fold(0.0, f64::max)
        })
        .collect();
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
    fn a_uniform_shift_fails_the_mean_bound_only() {
        let total = 48 * 48;
        assert!(mean_z_within_bound(0.02, total));
        assert!(!mean_z_within_bound(0.8, total));
        assert!(!mean_z_within_bound(-0.8, total));
        assert!(!mean_z_within_bound(f64::NAN, total));
        assert!(!mean_z_within_bound(f64::INFINITY, total));
        // The count and cluster rules alone let that shift through.
        assert!(passes_z_criteria(31, total, NULL_OVER_3_SIGMA_RATE, &[1]));
    }

    #[test]
    #[should_panic(expected = "width * height")]
    fn connected_components_rejects_a_mismatched_grid() {
        let _ = connected_components(&[0.0; 5], 2, 2, SIGMA_THRESHOLD);
    }
}
