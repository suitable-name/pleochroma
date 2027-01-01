//! Independent first-reflection controls for the white furnace quadrant tests.
//! No path is discarded. The correction depends only on the entry geometry
//! and the original random draws, never on a measured or fitted reflectance.

use super::{ForwardRecords, Moments, STONE_N, Setup, Truth, hash_u32};

// The library's own generator (`forward::rng`), the one the tracer draws from: the control
// replays its sequence, so a change of the sequence changes the control's result.
use pleochroma_cut_core::rough_plan::colour_fit::forward::rng::{PixelSequence, Rng};

// Independent uniform cube solution. The two faces normal to the entry
// axis are the only possible exits. At each transverse wall the cosine
// is at most 1/n, below sqrt(1 - 1/n²), so the ray reflects with certainty.
struct Slab {
    reflect: f64,
    mean: f64,
    radiance: [f64; 65],
}

fn slab(cosine: f64, records: &ForwardRecords, truth: &Truth) -> Slab {
    let index = STONE_N;
    assert!(1.0 / index < (-index.recip()).mul_add(index.recip(), 1.0).sqrt());
    let sine_squared = (-cosine).mul_add(cosine, 1.0);
    let cos_t = (1.0 - sine_squared / index.powi(2)).sqrt();
    let rs = (-index).mul_add(cos_t, cosine) / index.mul_add(cos_t, cosine);
    let rp = index.mul_add(cosine, -cos_t) / index.mul_add(cosine, cos_t);
    let reflectance = (rs * rs).midpoint(rp * rp);
    assert!((0.05..0.95).contains(&reflectance));
    let mut mean = 0.0;
    let mut radiance = [0.0; 65];
    for point in &records.spectral.eval_points {
        let w = point.weight.iter().sum::<f64>() / 3.0;
        // Fix the coefficient before tracing. In a zoned stone use the
        // average of the two pure slabs as a proxy for contrast only.
        // The observed transmission still uses every actual zone length.
        for zone in 0..truth.zone_count() {
            let pass = (-10.0 * truth.alpha(zone, point.lambda_nm) / cos_t).exp();
            mean += w
                * (reflectance
                    + (1.0 - reflectance).powi(2) * pass / (-reflectance).mul_add(pass, 1.0))
                / truth.zone_count() as f64;
        }
        let pass = (-10.0 * truth.alpha(0, point.lambda_nm) / cos_t).exp();
        let mut a = 1.0;
        for value in &mut radiance {
            *value = w.mul_add(a, *value);
            a *= pass;
        }
    }
    Slab {
        reflect: reflectance,
        mean,
        radiance,
    }
}

// The furnace windows are 8 mm squares. At |x| mm from centre the
// projected top edge is at height 5 cos(e) - (5 sqrt(2) - |x|) sin(e).
// The two oblique cameras have opposite elevations and equal |x|, |y|.
// The slab replay is a transport reference only for the uniform fixtures.
pub(super) struct FurnaceControl {
    normal: Slab,
    side: Slab,
    end: Slab,
}

impl FurnaceControl {
    pub(super) fn new(records: &ForwardRecords, truth: &Truth) -> Self {
        let root = 107.0_f64.sqrt();
        Self {
            normal: slab(1.0, records, truth),
            side: slab(7.0 / root, records, truth),
            end: slab(3.0 / root, records, truth),
        }
    }

    fn entry(&self, slot: usize, p: usize, fx: f64, fy: f64) -> &Slab {
        if slot == 0 {
            return &self.normal;
        }
        let x = 0.8 * ((p % 10) as f64 + fx - 5.0);
        let y = 0.8 * (5.0 - (p / 10) as f64 - fy);
        let height = if slot == 1 { y } else { -y };
        let edge =
            (50.0_f64.sqrt() - x.abs()).mul_add(-3.0, 5.0 * 98.0_f64.sqrt()) / 107.0_f64.sqrt();
        if height > edge { &self.end } else { &self.side }
    }

    // The branch stream is a permutation of the 32-bit seed. Center the
    // indicator by its exact discrete probability, independent of the CPU
    // tracer's decision. A change to that decision still changes the result.
    pub(super) fn main_draw(&self, pixel: (usize, usize), at: (f64, f64), seed: u32) -> f64 {
        let entry = self.entry(pixel.0, pixel.1, at.0, at.1);
        let draw = hash_u32(seed ^ hash_u32(0x9E37_79B1));
        let bins = 4_294_967_296.0;
        let threshold = (entry.reflect * bins).ceil();
        entry.correction(f64::from(draw) < threshold, threshold / bins)
    }

    // On pixels crossing the projected top edge use the smaller of the
    // two reflection probabilities. Thus every selected path is reflected
    // and has unit radiance, even after the transmitted records are compressed.
    fn minimum_entry(&self, slot: usize, p: usize) -> &Slab {
        let fx = if p % 10 < 5 { 0.0 } else { 1.0 };
        let fy = if slot == 1 { 1.0 } else { 0.0 };
        self.entry(slot, p, fx, fy)
    }

    pub(super) fn forward_pixel(
        &self,
        setup: &Setup,
        records: &ForwardRecords,
        slot: usize,
        p: usize,
        raw: f64,
        moments: &Moments,
    ) -> Reduction {
        let view = &records.views[slot];
        assert_eq!(view.view, slot);
        let seed = setup.spec.seed;
        let seq = PixelSequence::new(seed, slot as u64, p as u64);
        let count = u64::from(view.samples[p]);
        let mut reflected = 0_u32;
        let mut selected = 0_u32;
        let minimum = self.minimum_entry(slot, p);
        let zoned = setup.truth.geometry.is_some();
        let mut replay = 0.0;
        let mut residual = Residual::default();
        for sample in 0..count {
            let [fx, fy, _] = seq.point(sample);
            let entry = self.entry(slot, p, fx, fy);
            let mut rng = Rng::keyed(seed, slot as u64, p as u64, sample, 0);
            let u = rng.next_f64();
            let first = u < entry.reflect;
            selected += u32::from(u < minimum.reflect);
            reflected += u32::from(first);
            if zoned {
                assert!(minimum.reflect <= entry.reflect);
                continue;
            }
            let passes = if first {
                0
            } else {
                // One pass for the first transmission, one more per further reflection.
                1 + std::iter::repeat_with(|| rng.next_f64())
                    .take_while(|&draw| draw < entry.reflect)
                    .count()
            };
            let value = entry.radiance[passes];
            replay += value;
            let bins = 9_007_199_254_740_992.0;
            let probability = (entry.reflect * bins).ceil() / bins;
            residual.add(value, entry.correction(first, probability));
        }
        let n = count as f64;
        let measured: f64 = view
            .pixel_records(p, 0, 1)
            .iter()
            .filter(|path| {
                path.lengths[..records.n_zones]
                    .iter()
                    .all(|length| *length == 0.0)
            })
            .map(|path| f64::from(path.weight) * n)
            .sum();
        assert_eq!(
            measured.round().to_bits(),
            f64::from(reflected).to_bits(),
            "reflection count {slot}/{p}"
        );
        if zoned {
            assert!((raw - moments.first[3]).abs() <= 8.0 * f64::from(f32::EPSILON));
            let bins = 9_007_199_254_740_992.0;
            let probability = (minimum.reflect * bins).ceil() / bins;
            let contrast = (1.0 - minimum.mean) / (1.0 - minimum.reflect);
            return zoned_reduction(moments, n, f64::from(selected), probability, contrast);
        }
        // Independent sample-by-sample slab transport checks the raw f32
        // prediction before using the replay to estimate its covariance.
        assert!(
            (raw - replay / n).abs() <= 8.0 * f64::from(f32::EPSILON),
            "view {slot} pixel {p}: raw {raw}, slab {}",
            replay / n
        );
        residual.finish(n)
    }
}

// For I = 1[U < minimum R], X I = I since selected rays never enter.
// Therefore E[(X - c I)^2] = E[X²] + (c² - 2c) E[I]. The constant
// c P(I) changes only the mean. This retains the real paths' covariance.
fn zoned_reduction(
    moments: &Moments,
    n: f64,
    selected: f64,
    probability: f64,
    c: f64,
) -> Reduction {
    let fraction = selected / n;
    let mean = (-c).mul_add(fraction, moments.first[3]);
    let second = (c * (c - 2.0)).mul_add(fraction, moments.second[3]);
    Reduction {
        correction: c * (fraction - probability),
        variance: (-mean).mul_add(mean, second).max(0.0) / (n - 1.0),
    }
}

#[test]
fn the_zoned_control_keeps_the_variation_between_transmitted_paths() {
    let mut measurements = Moments::default();
    let mut direct = Residual::default();
    for (x, selected) in [(1.0, true), (1.0, false), (0.25, false), (0.5, false)] {
        measurements.add([x; 3], 0.25);
        direct.add(x, 0.5 * (f64::from(u8::from(selected)) - 0.125));
    }
    let expected = direct.finish(4.0);
    let reduced = zoned_reduction(&measurements, 4.0, 1.0, 0.125, 0.5);
    assert_eq!(expected.correction.to_bits(), reduced.correction.to_bits());
    assert_eq!(expected.variance.to_bits(), reduced.variance.to_bits());
    assert!(reduced.variance > 0.0);
}

impl Slab {
    // Reflected radiance is one. The conditional transmitted mean follows
    // from the geometric series. The coefficient is fixed before sampling.
    fn correction(&self, reflected: bool, probability: f64) -> f64 {
        let contrast = (1.0 - self.mean) / (1.0 - self.reflect);
        contrast * (f64::from(u8::from(reflected)) - probability)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Reduction {
    pub(super) correction: f64,
    pub(super) variance: f64,
}

#[derive(Default)]
pub(super) struct Residual {
    correction: f64,
    sum: f64,
    squares: f64,
}

impl Residual {
    pub(super) fn add(&mut self, value: f64, correction: f64) {
        let residual = value - correction;
        self.correction += correction;
        self.sum += residual;
        self.squares = residual.mul_add(residual, self.squares);
    }

    pub(super) fn finish(&self, n: f64) -> Reduction {
        Reduction {
            correction: self.correction / n,
            variance: (self.squares - self.sum * self.sum / n).max(0.0) / (n * (n - 1.0)),
        }
    }
}

#[test]
fn the_control_preserves_bias_and_counts_the_covariance_of_the_draws() {
    // Four paths. Subtracting a perfectly correlated centred indicator
    // removes its variance but leaves an additive transport error intact.
    let mut residual = Residual::default();
    for x in [0.75, -0.25, -0.25, -0.25] {
        residual.add(x + 0.125, x);
    }
    let result = residual.finish(4.0);
    assert_eq!(result.correction.to_bits(), 0.0_f64.to_bits());
    assert_eq!(result.variance.to_bits(), 0.0_f64.to_bits());
    assert_eq!(residual.sum.to_bits(), 0.5_f64.to_bits());
}
