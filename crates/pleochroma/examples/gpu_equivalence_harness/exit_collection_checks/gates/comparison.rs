//! Fixed-draw agreement and convergence from separate randomized acquisitions.

use glam::DVec3;

use super::{
    AGGREGATE, Envelope, Gate, PIXEL, REGION, Site, TAIL, Witness,
    bounded_envelope, max_gate_with, picked_regions, sums_by_region, tail_gate_with, validate_frame,
};

#[cfg(test)]
use super::{BATCHES, Moments, PIXELS};

#[derive(Clone, Copy, Default)]
struct Estimate {
    mean: DVec3,
    half: DVec3,
}

impl Estimate {
    fn point(mean: DVec3) -> Self {
        Self { mean, half: DVec3::ZERO }
    }

    #[cfg(test)]
    fn from_moments(moments: Moments, backend: &str, site: Site) -> Result<Self, String> {
        let half = moments.half_width().map_err(|why| format!("{backend} at {site:?}: {why}"))?;
        Ok(Self { mean: moments.mean, half })
    }
}

/// Means and marginal half widths. Only the picked pixels contribute to region means.
struct Estimates {
    pixels: Vec<Estimate>,
    regions: [Estimate; 5],
}

impl Estimates {
    fn at(&self, site: Site) -> Estimate {
        match site {
            Site::Stone => self.regions[0],
            Site::Quadrant(index) => self.regions[index],
            Site::Pixel(pixel) => self.pixels[pixel],
        }
    }

    fn fixed(frame: &[DVec3], picked: &[usize], counts: [usize; 5]) -> Self {
        let totals = sums_by_region(frame, picked);
        let regions = std::array::from_fn(|index| Estimate::point(totals[index] / counts[index] as f64));
        Self { pixels: frame.iter().copied().map(Estimate::point).collect(), regions }
    }

    #[cfg(test)]
    fn independent(
        frames: &[Vec<DVec3>],
        backend: &str,
        picked: &[usize],
        counts: [usize; 5],
    ) -> Result<Self, String> {
        let mut pixels = vec![Moments::default(); PIXELS];
        let mut regions = [Moments::default(); 5];
        for (batch, frame) in frames.iter().enumerate() {
            validate_frame(frame, &format!("{backend} batch {batch}"))?;
            for &pixel in picked {
                pixels[pixel].add(frame[pixel]);
            }
            for (index, sum) in sums_by_region(frame, picked).into_iter().enumerate() {
                regions[index].add(sum / counts[index] as f64);
            }
        }

        let mut pixel_estimates = vec![Estimate::default(); PIXELS];
        for &pixel in picked {
            pixel_estimates[pixel] = Estimate::from_moments(pixels[pixel], backend, Site::Pixel(pixel))?;
        }
        let mut region_estimates = [Estimate::default(); 5];
        for (index, estimate) in region_estimates.iter_mut().enumerate() {
            let site = if index == 0 { Site::Stone } else { Site::Quadrant(index) };
            *estimate = Estimate::from_moments(regions[index], backend, site)?;
        }
        Ok(Self { pixels: pixel_estimates, regions: region_estimates })
    }
}

#[derive(Clone, Copy)]
enum Basis {
    FixedDraws,
    #[cfg(test)]
    Independent,
}

struct Comparison {
    gpu: Estimates,
    cpu: Estimates,
    basis: Basis,
}

impl Comparison {
    fn envelope(&self, site: Site, relative: f64) -> Result<Envelope, String> {
        let gpu = self.gpu.at(site);
        let cpu = self.cpu.at(site);
        // Under joint coverage both marginal intervals hold, hence this difference bound
        // does not require estimating (or discarding) any covariance from the samples.
        let error_half = cpu.half + gpu.half;
        if !gpu.mean.is_finite() || !cpu.mean.is_finite() || !error_half.is_finite() {
            return Err(format!("non-finite comparison at {site:?}"));
        }
        bounded_envelope(site, gpu.mean, cpu.mean, cpu.half, error_half, relative)
    }

    fn witness(&self, witness: Witness) -> String {
        let Witness { site, component, observed, reference, .. } = witness;
        match self.basis {
            Basis::FixedDraws => format!(
                "worst at {site:?} XYZ component {component}: GPU {observed:.6e}, matched CPU {reference:.6e}"
            ),
            #[cfg(test)]
            Basis::Independent => {
                let gpu_half = self.gpu.at(site).half[component];
                let half_width = witness.half_width;
                format!(
                    "worst at {site:?} XYZ component {component}: GPU mean {observed:.6e} +/- {gpu_half:.6e}, CPU mean {reference:.6e} +/- {half_width:.6e}"
                )
            }
        }
    }

    fn maximum(&self, id: &'static str, values: &[Envelope]) -> Gate {
        match self.basis {
            #[cfg(test)]
            Basis::Independent => max_gate_with(id, values, |low, high, witness| {
                let site = self.witness(witness);
                format!(
                    "independent CPU/GPU batches, largest XYZ error/budget nominal 99% simultaneous limits under the Student t model: lower {low:.4?}, upper {high:.4?}; {site}"
                )
            }),
            Basis::FixedDraws => max_gate_with(id, values, |_, high, witness| {
                let site = self.witness(witness);
                format!("largest XYZ error/budget on identical fixed draws {high:.4?}; {site}")
            }),
        }
    }

    fn tail(&self, values: &[Envelope]) -> Gate {
        match self.basis {
            #[cfg(test)]
            Basis::Independent => tail_gate_with(values, |definite, possible, allowed, witness| {
                let site = self.witness(witness);
                format!(
                    "independent CPU/GPU batches, XYZ pixels over 10% or absolute floor under nominal 99% simultaneous Student t limits: definite {definite:?}, possible {possible:?}, allowed {allowed} per component; {site}"
                )
            }),
            Basis::FixedDraws => tail_gate_with(values, |definite, _, allowed, witness| {
                let site = self.witness(witness);
                format!(
                    "XYZ pixels over 10% or absolute floor on identical fixed draws: {definite:?}, allowed {allowed} per component; {site}"
                )
            }),
        }
    }

    fn gates(&self, picked: &[usize]) -> Result<[Gate; 4], String> {
        let aggregate = self.envelope(Site::Stone, AGGREGATE)?;
        let quadrants = (1..=4)
            .map(|index| self.envelope(Site::Quadrant(index), REGION))
            .collect::<Result<Vec<_>, _>>()?;
        let pixels = |budget| {
            picked
                .iter()
                .map(|&pixel| self.envelope(Site::Pixel(pixel), budget))
                .collect::<Result<Vec<_>, _>>()
        };
        Ok([
            self.maximum("aggregate_xyz", &[aggregate]),
            self.maximum("spatial_xyz", &quadrants),
            self.tail(&pixels(TAIL)?),
            self.maximum("max_pixel_xyz", &pixels(PIXEL)?),
        ])
    }
}

/// Checks GPU and CPU XYZ means over the same fixed production draws.
///
/// Each gate compares the observed means conditional on those draws. A verdict
/// establishes no confidence interval for the sampling error in either image.
///
/// # Errors
///
/// A frame or the stone mask is incomplete, a region is too small, or a component is invalid.
pub fn matched_accuracy(gpu: &[DVec3], cpu: &[DVec3], stone: &[bool]) -> Result<[Gate; 4], String> {
    validate_frame(gpu, "matched GPU")?;
    validate_frame(cpu, "matched CPU")?;
    let (picked, counts) = picked_regions(stone)?;
    Comparison {
        gpu: Estimates::fixed(gpu, &picked, counts),
        cpu: Estimates::fixed(cpu, &picked, counts),
        basis: Basis::FixedDraws,
    }
    .gates(&picked)
}

/// Bounds the difference between independent GPU and CPU means.
///
/// Each backend must supply its own independently randomized batches. This
/// calculation does not establish independence from the XYZ values. Eight
/// standard errors per mean give nominal 99% simultaneous limits under the
/// Student t model for independent, identically distributed, normal batch means,
/// using Bonferroni over 4 probes × at most 1029 sites × 3 components × 2 backends.
/// The normal approximation may be poor when rare bright paths dominate a batch.
/// Within those limits the sum of the half widths bounds the error numerator.
/// Only the CPU interval bounds the denominator, preserving the original
/// relative budgets and absolute floor.
///
/// # Errors
///
/// A batch or frame is missing or invalid, or the mask omits required stone coverage.
#[cfg(test)]
pub fn convergence(gpu: &[Vec<DVec3>], cpu: &[Vec<DVec3>], stone: &[bool]) -> Result<[Gate; 4], String> {
    if gpu.len() != BATCHES || cpu.len() != BATCHES {
        return Err(format!(
            "expected {BATCHES} independent batches per backend, got GPU {} and CPU {}",
            gpu.len(), cpu.len()
        ));
    }
    let (picked, counts) = picked_regions(stone)?;
    Comparison {
        gpu: Estimates::independent(gpu, "GPU", &picked, counts)?,
        cpu: Estimates::independent(cpu, "CPU", &picked, counts)?,
        basis: Basis::Independent,
    }
    .gates(&picked)
}

#[cfg(test)]
mod tests {
    use super::{Basis, Comparison, Estimates};
    use crate::exit_collection_checks::gates::{
        ABSOLUTE, AGGREGATE, BATCHES, BATCHES_U32, Gate, PIXELS, SIMULTANEOUS_T, SIZE, Site, Verdict,
        convergence, matched_accuracy, picked_regions, region,
    };
    use glam::DVec3;

    fn fixture(value: f64) -> (Vec<DVec3>, Vec<bool>) {
        let mask: Vec<_> = (0..PIXELS)
            .map(|pixel| {
                let (x, y) = (pixel % SIZE, pixel / SIZE);
                (8..24).contains(&x) && (8..24).contains(&y)
            })
            .collect();
        let frame = mask
            .iter()
            .map(|&on| if on { DVec3::splat(value) } else { DVec3::ZERO })
            .collect();
        (frame, mask)
    }

    fn gate<'a>(gates: &'a [Gate; 4], id: &str) -> &'a Gate {
        gates.iter().find(|gate| gate.id == id).expect("the named gate")
    }

    fn expect(gates: &[Gate; 4], verdicts: [Verdict; 4]) {
        assert_eq!(
            gates.each_ref().map(|gate| (gate.id, gate.comparisons, gate.verdict)),
            [
                ("aggregate_xyz", 3, verdicts[0]),
                ("spatial_xyz", 12, verdicts[1]),
                ("tail", 3 * 256, verdicts[2]),
                ("max_pixel_xyz", 3 * 256, verdicts[3]),
            ],
            "{gates:?}"
        );
    }

    #[test]
    fn identical_fixed_draws_pass_without_an_interval_claim() {
        let (cpu, stone) = fixture(1.0);
        let gates = matched_accuracy(&cpu, &cpu, &stone).expect("complete frames");
        expect(&gates, [Verdict::Pass; 4]);
        for gate in gates {
            assert!(gate.observations.contains("identical fixed draws"), "{gate:?}");
            assert!(gate.observations.contains("matched CPU"), "{gate:?}");
            assert!(!gate.observations.contains("simultaneous"), "{gate:?}");
            assert_eq!(gate.witness.half_width.to_bits(), 0.0_f64.to_bits());
        }
    }

    #[test]
    fn a_single_dark_z_error_beyond_the_absolute_floor_fails_every_pixel() {
        let (mut cpu, stone) = fixture(4.0);
        let pixel = stone.iter().position(|&on| on).unwrap();
        cpu[pixel].z = 0.0;
        let mut gpu = cpu.clone();
        gpu[pixel].z = ABSOLUTE;
        expect(&matched_accuracy(&gpu, &cpu, &stone).unwrap(), [Verdict::Pass; 4]);
        gpu[pixel].z = ABSOLUTE.next_up();
        let gates = matched_accuracy(&gpu, &cpu, &stone).unwrap();
        expect(&gates, [Verdict::Pass, Verdict::Pass, Verdict::Pass, Verdict::Fail]);
        let bad = gate(&gates, "max_pixel_xyz");
        assert_eq!(bad.witness.site, Site::Pixel(pixel));
        assert_eq!(bad.witness.component, 2);
    }

    #[test]
    fn exact_relative_budget_boundaries_are_inclusive() {
        for (id, baseline, site) in [
            ("aggregate_xyz", 50.0, Site::Stone),
            ("spatial_xyz", 20.0, Site::Quadrant(1)),
            ("tail", 10.0, Site::Stone),
            ("max_pixel_xyz", 4.0, Site::Pixel(8 * SIZE + 8)),
        ] {
            let (cpu, stone) = fixture(baseline);
            for (shift, verdict) in [(1.0, Verdict::Pass), (1.125, Verdict::Fail)] {
                let mut gpu = cpu.clone();
                for (pixel, (xyz, &on)) in gpu.iter_mut().zip(&stone).enumerate() {
                    let included = match site {
                        Site::Stone => true,
                        Site::Quadrant(index) => region(pixel) == index,
                        Site::Pixel(index) => pixel == index,
                    };
                    if on && included {
                        xyz.x += shift;
                    }
                }
                let gates = matched_accuracy(&gpu, &cpu, &stone).unwrap();
                assert_eq!(gate(&gates, id).verdict, verdict, "{id}: {gates:?}");
            }
        }
    }

    #[test]
    fn regional_cancellation_and_the_tail_allowance_cannot_hide_local_errors() {
        let (cpu, stone) = fixture(1.0);
        let mut gpu = cpu.clone();
        for (pixel, (xyz, &on)) in gpu.iter_mut().zip(&stone).enumerate() {
            if on {
                xyz.y += match region(pixel) {
                    1 => 0.07,
                    2 => -0.07,
                    _ => 0.0,
                };
            }
        }
        let gates = matched_accuracy(&gpu, &cpu, &stone).unwrap();
        expect(&gates, [Verdict::Pass, Verdict::Fail, Verdict::Pass, Verdict::Pass]);

        let allowance = stone.iter().filter(|&&on| on).count() / 20;
        for (count, verdict) in [(allowance, Verdict::Pass), (allowance + 1, Verdict::Fail)] {
            let mut gpu = cpu.clone();
            for (xyz, _) in gpu.iter_mut().zip(&stone).filter(|(_, on)| **on).take(count) {
                xyz.x += 0.125;
            }
            let gates = matched_accuracy(&gpu, &cpu, &stone).unwrap();
            expect(&gates, [Verdict::Pass, Verdict::Pass, verdict, Verdict::Pass]);
        }
    }

    /// Hand-built batch means for a numerical oracle, with known variance.
    fn synthetic_batches(center: &[DVec3], amplitude: f64, pattern: usize) -> Vec<Vec<DVec3>> {
        (0..BATCHES)
            .map(|batch| {
                let scale = if batch & pattern == 0 { 1.0 - amplitude } else { 1.0 + amplitude };
                center.iter().map(|&mean| mean * scale).collect()
            })
            .collect()
    }

    #[test]
    fn two_precise_sets_agree_and_detect_both_directions_of_bias() {
        let (baseline, stone) = fixture(1.0);
        let cpu = synthetic_batches(&baseline, 1.0 / 4096.0, 1);
        let gpu = synthetic_batches(&baseline, 1.0 / 2048.0, 2);
        let gates = convergence(&gpu, &cpu, &stone).unwrap();
        expect(&gates, [Verdict::Pass; 4]);
        assert!(
            gate(&gates, "aggregate_xyz")
                .observations
                .contains("nominal 99% simultaneous limits under the Student t model")
        );
        assert!(
            gate(&gates, "tail")
                .observations
                .contains("nominal 99% simultaneous Student t limits")
        );

        for direction in [-1.0, 1.0] {
            let biased: Vec<_> = baseline
                .iter()
                .map(|&xyz| DVec3::new(xyz.x, xyz.y, xyz.z * (1.0 + direction * 0.125)))
                .collect();
            let gpu = synthetic_batches(&biased, 1.0 / 2048.0, 2);
            let gates = convergence(&gpu, &cpu, &stone).unwrap();
            expect(&gates, [Verdict::Fail, Verdict::Fail, Verdict::Fail, Verdict::Pass]);
            let verdict = gate(&gates, "aggregate_xyz");
            assert_eq!(verdict.witness.component, 2);
            assert!((verdict.witness.observed - (1.0 + direction * 0.125)).abs() < 1e-12);
            assert!((verdict.witness.reference - 1.0).abs() < 1e-12);
        }
    }

    #[test]
    fn excess_noise_in_either_backend_is_inconclusive() {
        let (frame, stone) = fixture(1.0);
        for (gpu_noise, cpu_noise) in [(0.5, 0.0), (0.0, 0.5)] {
            let gpu = synthetic_batches(&frame, gpu_noise, 2);
            let cpu = synthetic_batches(&frame, cpu_noise, 1);
            let gates = convergence(&gpu, &cpu, &stone).unwrap();
            expect(&gates, [Verdict::Inconclusive; 4]);
        }
    }

    #[test]
    fn both_half_widths_bound_the_error_and_only_cpu_bounds_the_denominator() {
        let (cpu, stone) = fixture(1.0);
        let (gpu, _) = fixture(1.125);
        let cpu = synthetic_batches(&cpu, 1.0 / 32.0, 1);
        let gpu = synthetic_batches(&gpu, 1.0 / 64.0, 2);
        let (picked, counts) = picked_regions(&stone).unwrap();
        let comparison = Comparison {
            cpu: Estimates::independent(&cpu, "CPU", &picked, counts).unwrap(),
            gpu: Estimates::independent(&gpu, "GPU", &picked, counts).unwrap(),
            basis: Basis::Independent,
        };
        let observed = comparison.envelope(Site::Stone, AGGREGATE).unwrap();
        let multiplier = SIMULTANEOUS_T / f64::from(BATCHES_U32 - 1).sqrt();
        let cpu_half = multiplier / 32.0;
        let gpu_half = multiplier * 1.125 / 64.0;
        let lower = (0.125 - cpu_half - gpu_half) / (AGGREGATE * (1.0 + cpu_half));
        let upper = (0.125 + cpu_half + gpu_half) / (AGGREGATE * (1.0 - cpu_half));
        assert!(lower > 0.0);
        assert!(observed.lower.iter().all(|value| (value - lower).abs() < 1e-12));
        assert!(observed.upper.iter().all(|value| (value - upper).abs() < 1e-12));
        let gates = comparison.gates(&picked).unwrap();
        let where_ = &gate(&gates, "aggregate_xyz").observations;
        assert!(where_.contains(&format!("GPU mean 1.125000e0 +/- {gpu_half:.6e}")));
        assert!(where_.contains(&format!("CPU mean 1.000000e0 +/- {cpu_half:.6e}")));
    }

    #[test]
    fn incomplete_or_invalid_frames_and_masks_are_refused() {
        let (frame, stone) = fixture(1.0);
        let mut bad_frame = frame.clone();
        bad_frame[0].z = f64::NAN;
        assert!(matched_accuracy(&bad_frame, &frame, &stone).unwrap_err().contains("matched GPU"));
        assert!(matched_accuracy(&frame, &bad_frame, &stone).unwrap_err().contains("matched CPU"));
        assert!(matched_accuracy(&frame[..PIXELS - 1], &frame, &stone).is_err());
        assert!(matched_accuracy(&frame, &frame, &stone[..PIXELS - 1]).is_err());

        let mut one_quadrant = stone.clone();
        for (pixel, on) in one_quadrant.iter_mut().enumerate() {
            *on &= region(pixel) == 1;
        }
        assert!(matched_accuracy(&frame, &frame, &one_quadrant).is_err());

        let batches = synthetic_batches(&frame, 0.0, 1);
        let missing = &batches[..BATCHES - 1];
        assert!(convergence(missing, &batches, &stone).is_err());
        assert!(convergence(&batches, missing, &stone).is_err());
        assert!(convergence(&batches, &batches, &one_quadrant).is_err());
        let mut invalid = batches.clone();
        invalid[BATCHES - 1] = bad_frame;
        for (gpu, cpu, backend) in [(&invalid, &batches, "GPU"), (&batches, &invalid, "CPU")] {
            let message = convergence(gpu, cpu, &stone).unwrap_err();
            assert!(message.contains(&format!("{backend} batch {}: pixel 0", BATCHES - 1)), "{message}");
        }
    }
}
