//! Agreement over independently selected pairs of identical production draw blocks.

use glam::DVec3;

use super::{
    AGGREGATE, Envelope, Gate, Moments, PIXEL, PIXELS, REGION, Site, TAIL, Witness,
    difference_envelope, max_gate_with, picked_regions, ranked_witness, region, tail_gate_with,
    validate_frame,
};

const LOOKS: [usize; 8] = [32, 64, 128, 256, 512, 1024, 2048, 4096];
const INTERVAL: &str = "nominal 99.9% simultaneous Student t limits across eight planned looks";

#[derive(Clone, Copy, Default)]
struct Pair {
    gpu: DVec3,
    cpu: DVec3,
    difference: DVec3,
}

impl Pair {
    fn new(gpu: DVec3, cpu: DVec3) -> Self {
        Self { gpu, cpu, difference: gpu - cpu }
    }

    fn add(&mut self, pair: Self) {
        self.gpu += pair.gpu;
        self.cpu += pair.cpu;
        self.difference += pair.difference;
    }

    fn mean(self, count: usize) -> Self {
        let count = count as f64;
        Self { gpu: self.gpu / count, cpu: self.cpu / count, difference: self.difference / count }
    }
}

#[derive(Clone, Copy, Default)]
struct PairedMoments {
    gpu_mean: DVec3,
    cpu: Moments,
    difference: Moments,
}

impl PairedMoments {
    fn add(&mut self, pair: Pair) {
        self.cpu.add(pair.cpu);
        self.difference.add(pair.difference);
        self.gpu_mean += (pair.gpu - self.gpu_mean) / f64::from(self.cpu.count);
    }

    fn estimate(self, site: Site) -> Result<Estimate, String> {
        if !self.gpu_mean.is_finite() {
            return Err(format!("non-finite GPU mean at {site:?}"));
        }
        let cpu_half = self.cpu.half_width().map_err(|why| format!("CPU at {site:?}: {why}"))?;
        let paired_half = self.difference.half_width()
            .map_err(|why| format!("paired difference at {site:?}: {why}"))?;
        Ok(Estimate {
            means: Pair { gpu: self.gpu_mean, cpu: self.cpu.mean, difference: self.difference.mean },
            cpu_half,
            paired_half,
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Estimate {
    means: Pair,
    cpu_half: DVec3,
    paired_half: DVec3,
}

impl Estimate {
    fn envelope(self, site: Site, relative: f64) -> Result<Envelope, String> {
        difference_envelope(
            site, self.means.gpu, self.means.cpu, self.means.difference, self.cpu_half,
            self.paired_half, relative,
        )
    }

    fn describe(self, witness: Witness) -> String {
        let Witness { site, component, observed, reference, half_width } = witness;
        let difference = self.means.difference[component];
        let paired_half = self.paired_half[component];
        format!(
            "{site:?} XYZ component {component}: GPU mean {observed:.6e}, CPU mean {reference:.6e} +/- {half_width:.6e}, signed GPU-CPU mean {difference:.6e} +/- {paired_half:.6e}"
        )
    }
}

struct PairedEstimates {
    pixels: Vec<Estimate>,
    regions: [Estimate; 5],
    count: usize,
}

impl PairedEstimates {
    fn acquire(
        gpu: &[Vec<DVec3>], cpu: &[Vec<DVec3>], picked: &[usize], counts: [usize; 5],
    ) -> Result<Self, String> {
        let mut pixels = vec![PairedMoments::default(); PIXELS];
        let mut regions = [PairedMoments::default(); 5];
        for (index, (gpu, cpu)) in gpu.iter().zip(cpu).enumerate() {
            validate_frame(gpu, &format!("paired GPU batch {index}"))?;
            validate_frame(cpu, &format!("paired CPU batch {index}"))?;
            let mut sums = [Pair::default(); 5];
            for &pixel in picked {
                // Subtract before reducing regions so shared bright draws cancel at each pixel.
                let pair = Pair::new(gpu[pixel], cpu[pixel]);
                pixels[pixel].add(pair);
                sums[0].add(pair);
                sums[region(pixel)].add(pair);
            }
            for (index, sum) in sums.into_iter().enumerate() {
                regions[index].add(sum.mean(counts[index]));
            }
        }

        let mut pixel_estimates = vec![Estimate::default(); PIXELS];
        for &pixel in picked {
            pixel_estimates[pixel] = pixels[pixel].estimate(Site::Pixel(pixel))?;
        }
        let mut region_estimates = [Estimate::default(); 5];
        for (index, estimate) in region_estimates.iter_mut().enumerate() {
            let site = if index == 0 { Site::Stone } else { Site::Quadrant(index) };
            *estimate = regions[index].estimate(site)?;
        }
        Ok(Self { pixels: pixel_estimates, regions: region_estimates, count: gpu.len() })
    }

    fn at(&self, site: Site) -> Estimate {
        match site {
            Site::Stone => self.regions[0],
            Site::Quadrant(index) => self.regions[index],
            Site::Pixel(pixel) => self.pixels[pixel],
        }
    }

    fn describe_worst(&self, values: &[Envelope], lower: Witness) -> String {
        let upper = ranked_witness(values, |band, component| (band.upper[component], band.lower[component]));
        let lower_detail = self.at(lower.site).describe(lower);
        let upper_detail = self.at(upper.site).describe(upper);
        format!("worst lower {lower_detail}; worst upper {upper_detail}")
    }

    fn maximum(&self, id: &'static str, values: &[Envelope]) -> Gate {
        max_gate_with(id, values, |low, high, witness| {
            format!(
                "{} paired batches, {INTERVAL}; largest XYZ error/budget lower {low:.4?}, upper {high:.4?}; {}",
                self.count, self.describe_worst(values, witness)
            )
        })
    }

    fn tail(&self, values: &[Envelope]) -> Gate {
        tail_gate_with(values, |definite, possible, allowed, witness| {
            format!(
                "{} paired batches, {INTERVAL}; XYZ pixels over 10% or absolute floor: definite {definite:?}, possible {possible:?}, allowed {allowed} per component; {}",
                self.count, self.describe_worst(values, witness)
            )
        })
    }

    fn gates(&self, picked: &[usize]) -> Result<[Gate; 4], String> {
        let aggregate = self.regions[0].envelope(Site::Stone, AGGREGATE)?;
        let quadrants = (1..=4)
            .map(|index| self.regions[index].envelope(Site::Quadrant(index), REGION))
            .collect::<Result<Vec<_>, _>>()?;
        let pixels = |budget| {
            picked.iter()
                .map(|&pixel| self.pixels[pixel].envelope(Site::Pixel(pixel), budget))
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

/// Compares paired GPU and CPU XYZ over one preregistered cumulative look.
///
/// The matching positions of the input slices must be identical draw blocks.
/// The caller verifies dispatch, membership and independent random selection
/// across pairs. The calculation estimates disagreement for that draw population.
///
/// Eight standard errors bound the signed paired difference and the CPU mean
/// separately under the Student t model. The two-sided tail at eight for 31
/// degrees of freedom is below 4.95e-9, so the Bonferroni bound is below 0.001
/// over eight looks × four probes × at most 1029 sites × three components ×
/// two statistics. This nominal claim assumes independent, identically
/// distributed normal batch means for each statistic. Rare bright paths can
/// make the normal approximation poor. Cumulative looks may share their
/// earlier pairs. Only the CPU interval bounds the relative denominator.
///
/// # Errors
///
/// The pair counts do not match a planned look, a frame or its mask is invalid,
/// or a required region has too few stone pixels.
pub fn paired_convergence(gpu: &[Vec<DVec3>], cpu: &[Vec<DVec3>], stone: &[bool]) -> Result<[Gate; 4], String> {
    if gpu.len() != cpu.len() || !LOOKS.contains(&gpu.len()) {
        return Err(format!(
            "expected equal paired batch counts at one planned look {LOOKS:?}, got GPU {} and CPU {}",
            gpu.len(), cpu.len()
        ));
    }
    let (picked, counts) = picked_regions(stone)?;
    PairedEstimates::acquire(gpu, cpu, &picked, counts)?.gates(&picked)
}

#[cfg(test)]
mod tests {
    use super::{INTERVAL, PairedEstimates};
    use crate::exit_collection_checks::gates::{
        ABSOLUTE, BATCHES, Gate, PIXELS, SIZE, Site, Verdict, paired_convergence, picked_regions, region,
    };
    use glam::DVec3;

    fn fixture() -> (Vec<Vec<DVec3>>, Vec<bool>) {
        let stone: Vec<_> = (0..PIXELS)
            .map(|pixel| {
                let (x, y) = (pixel % SIZE, pixel / SIZE);
                (8..24).contains(&x) && (8..24).contains(&y)
            })
            .collect();
        let frame = stone
            .iter()
            .map(|&on| if on { DVec3::ONE } else { DVec3::ZERO })
            .collect();
        // These are synthetic inputs for exact numerical controls.
        (vec![frame; BATCHES], stone)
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
    fn common_rare_brightness_cancels_but_cpu_denominator_uncertainty_remains() {
        let (mut cpu, stone) = fixture();
        for (xyz, &on) in cpu[BATCHES - 1].iter_mut().zip(&stone) {
            if on {
                xyz.z += 1024.0;
            }
        }
        let mut gpu = cpu.clone();
        let (picked, counts) = picked_regions(&stone).unwrap();
        let equal = PairedEstimates::acquire(&gpu, &cpu, &picked, counts).unwrap();
        let stone_mean = equal.at(Site::Stone);
        assert!(stone_mean.cpu_half.z > stone_mean.means.cpu.z);
        assert_eq!(stone_mean.paired_half.z.to_bits(), 0.0_f64.to_bits());
        let gates = equal.gates(&picked).unwrap();
        expect(&gates, [Verdict::Pass; 4]);
        for gate in &gates {
            assert!(gate.observations.contains(INTERVAL), "{gate:?}");
        }

        for frame in &mut gpu {
            for (xyz, &on) in frame.iter_mut().zip(&stone) {
                if on {
                    xyz.z += 0.125;
                }
            }
        }
        let shifted = PairedEstimates::acquire(&gpu, &cpu, &picked, counts).unwrap();
        let stone_mean = shifted.at(Site::Stone);
        assert_eq!(stone_mean.paired_half.z.to_bits(), 0.0_f64.to_bits());
        assert_eq!(stone_mean.means.difference.z.to_bits(), 0.125_f64.to_bits());
        expect(&shifted.gates(&picked).unwrap(), [Verdict::Inconclusive; 4]);
    }

    #[test]
    fn signed_differences_cancel_at_aggregate_scale_without_hiding_region_bias() {
        let (cpu, stone) = fixture();
        let mut gpu = cpu.clone();
        for frame in &mut gpu {
            for (pixel, (xyz, &on)) in frame.iter_mut().zip(&stone).enumerate() {
                if on {
                    xyz.x += match region(pixel) {
                        1 => 0.125,
                        2 => -0.125,
                        _ => 0.0,
                    };
                }
            }
        }
        expect(
            &paired_convergence(&gpu, &cpu, &stone).unwrap(),
            [Verdict::Pass, Verdict::Fail, Verdict::Fail, Verdict::Pass],
        );
    }

    #[test]
    fn both_bias_directions_fail_each_gate_whose_budget_they_exceed() {
        let (cpu, stone) = fixture();
        for bias in [-0.5, 0.5] {
            let mut gpu = cpu.clone();
            for frame in &mut gpu {
                for (xyz, &on) in frame.iter_mut().zip(&stone) {
                    if on {
                        xyz.y += bias;
                    }
                }
            }
            let gates = paired_convergence(&gpu, &cpu, &stone).unwrap();
            expect(&gates, [Verdict::Fail; 4]);
            let lower = &gates[0];
            assert_eq!(lower.witness.component, 1);
            assert!(lower.observations.contains(&format!("signed GPU-CPU mean {bias:.6e} +/- 0.000000e0")));
        }
    }

    #[test]
    fn the_tail_has_an_inclusive_count_boundary_and_exposes_uncertainty() {
        let (cpu, stone) = fixture();
        let allowance = stone.iter().filter(|&&on| on).count() / 20;
        for (count, verdict) in [(allowance, Verdict::Pass), (allowance + 1, Verdict::Fail)] {
            let mut gpu = cpu.clone();
            for frame in &mut gpu {
                for (xyz, _) in frame.iter_mut().zip(&stone).filter(|(_, on)| **on).take(count) {
                    xyz.x += 0.125;
                }
            }
            expect(
                &paired_convergence(&gpu, &cpu, &stone).unwrap(),
                [Verdict::Pass, Verdict::Pass, verdict, Verdict::Pass],
            );
        }

        let mut gpu = cpu.clone();
        for (xyz, _) in gpu[BATCHES - 1].iter_mut().zip(&stone).filter(|(_, on)| **on).take(allowance + 1) {
            xyz.x += 8.0;
        }
        let gates = paired_convergence(&gpu, &cpu, &stone).unwrap();
        assert_eq!(gates[2].verdict, Verdict::Inconclusive);
        assert!(gates[2].observations.contains("definite [0, 0, 0], possible [13, 0, 0]"));
    }

    #[test]
    fn failure_reports_a_different_worst_upper_site_and_the_paired_width() {
        let (cpu, stone) = fixture();
        let mut pixels = stone.iter().enumerate().filter_map(|(pixel, &on)| on.then_some(pixel));
        let lower = pixels.next().unwrap();
        let upper = pixels.next().unwrap();
        let mut gpu = cpu.clone();
        for frame in &mut gpu {
            frame[lower].x += 0.5;
        }
        gpu[BATCHES - 1][upper].z += 8.0;

        let gates = paired_convergence(&gpu, &cpu, &stone).unwrap();
        let gate = &gates[3];
        assert_eq!(gate.verdict, Verdict::Fail);
        assert_eq!(gate.witness.site, Site::Pixel(lower));
        assert_eq!(gate.witness.component, 0);
        let observations = &gate.observations;
        assert!(observations.contains(&format!("worst lower Pixel({lower}) XYZ component 0")));
        assert!(observations.contains(&format!("worst upper Pixel({upper}) XYZ component 2")));
        // One 8.0 error among 32 pairs has mean 0.25, SE 0.25 and eight-SE half width 2.0.
        assert!(observations.contains("signed GPU-CPU mean 2.500000e-1 +/- 2.000000e0"));
    }

    #[test]
    fn the_absolute_pixel_budget_includes_exact_equality() {
        let (mut cpu, stone) = fixture();
        let pixel = stone.iter().position(|&on| on).unwrap();
        for frame in &mut cpu {
            frame[pixel].z = 0.0;
        }
        let mut gpu = cpu.clone();
        for (value, verdict) in [(ABSOLUTE, Verdict::Pass), (ABSOLUTE.next_up(), Verdict::Fail)] {
            for frame in &mut gpu {
                frame[pixel].z = value;
            }
            expect(
                &paired_convergence(&gpu, &cpu, &stone).unwrap(),
                [Verdict::Pass, Verdict::Pass, Verdict::Pass, verdict],
            );
        }
    }

    #[test]
    fn only_the_eight_cumulative_looks_are_admitted() {
        let (_, stone) = fixture();
        // Empty frames fail once the specified count has passed schedule validation.
        let empty = vec![Vec::new(); 4097];
        for count in [32, 64, 128, 256, 512, 1024, 2048, 4096] {
            let frames = &empty[..count];
            let message = paired_convergence(frames, frames, &stone).unwrap_err();
            assert!(message.contains("paired GPU batch 0"), "look {count}: {message}");
        }
        for count in [0, 31, 33, 63, 65, 4095, 4097] {
            let frames = &empty[..count];
            let message = paired_convergence(frames, frames, &stone).unwrap_err();
            assert!(message.contains("one planned look"), "look {count}: {message}");
        }
        assert!(paired_convergence(&empty[..32], &empty[..64], &stone).is_err());
    }

    #[test]
    fn validation_covers_both_complete_frames_and_the_stone_mask() {
        let (valid, stone) = fixture();
        let mut bad_frame = valid.clone();
        bad_frame[BATCHES - 1][0].x = f64::INFINITY;
        for (gpu, cpu, name) in [(&bad_frame, &valid, "GPU"), (&valid, &bad_frame, "CPU")] {
            let error = paired_convergence(gpu, cpu, &stone).unwrap_err();
            assert!(error.contains(&format!("paired {name} batch 31: pixel 0")), "{error}");
        }
        bad_frame[BATCHES - 1].truncate(PIXELS - 1);
        assert!(paired_convergence(&valid, &bad_frame, &stone).is_err());
        assert!(paired_convergence(&valid, &valid, &stone[..PIXELS - 1]).is_err());
        assert!(paired_convergence(&valid, &valid, &vec![false; PIXELS]).is_err());
    }
}
