//! Independent statistical acceptance for both GPU exit estimators.

use glam::DVec3;
use pleochroma::{
    optics::raytracer::Estimator,
    renderer::gpu::frame::{FrameDispatch, FramePath},
};

pub const SIZE_U32: u32 = 32;
pub const SIZE: usize = SIZE_U32 as usize;
pub const PIXELS_U32: u32 = SIZE_U32 * SIZE_U32;
pub const PIXELS: usize = SIZE * SIZE;
pub const BATCHES_U32: u32 = 32;
pub const BATCHES: usize = BATCHES_U32 as usize;
pub const SPP_PER_BATCH: u32 = 256;
pub const MIN_STONE_PIXELS: usize = 64;
const MIN_REGION_PIXELS: usize = 8;
const ABSOLUTE: f64 = 1e-4;
const AGGREGATE: f64 = 0.02;
const REGION: f64 = 0.05;
const TAIL: f64 = 0.10;
const PIXEL: f64 = 0.25;
// Bonferroni over at most 4 × (1024+5) × 3 intervals and overall alpha .01.
// The two-sided Student t(31) critical point is below 8 at that allocation.
const SIMULTANEOUS_T: f64 = 8.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Verdict {
    Pass,
    Fail,
    Inconclusive,
}

#[derive(Debug)]
pub struct Gate {
    pub id: &'static str,
    pub comparisons: usize,
    pub verdict: Verdict,
    pub observations: String,
    pub witness: Witness,
}

/// Where an interval was taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Site {
    /// The mean over every stone pixel.
    Stone,
    /// The mean over one quadrant of the stone, 1 to 4.
    Quadrant(usize),
    /// One pixel of the image, row-major.
    Pixel(usize),
}

/// The interval of a gate with the largest lower error/budget ratio: the values needed to
/// reconstruct it and to tell a difference beyond the reference's uncertainty from one inside it.
#[derive(Clone, Copy, Debug)]
pub struct Witness {
    pub site: Site,
    /// XYZ component (0 = X, 1 = Y, 2 = Z).
    pub component: usize,
    /// The GPU mean at the site.
    pub observed: f64,
    /// The mean of the CPU reference batches at the site.
    pub reference: f64,
    /// The half width of the reference's simultaneous interval.
    pub half_width: f64,
}

pub fn validate_execution(
    chunks: &[FrameDispatch],
    path: &FramePath,
    class: u32,
    estimator: Estimator,
    tuples: usize,
) -> Result<(), String> {
    let count = chunks.iter().enumerate().try_fold(0usize, |count, (index, chunk)| {
        if &chunk.path != path || chunk.pipeline_class != class || chunk.estimator != estimator
            || chunk.tuples == 0
        {
            return Err(format!("chunk {index}: expected {path:?}, class {class:#x}, {estimator:?}; observed {chunk:?}"));
        }
        count.checked_add(chunk.tuples).ok_or_else(|| "tuple count overflow".to_owned())
    })?;
    if chunks.is_empty() || count != tuples {
        return Err(format!(
            "observed {count} tuples in {} chunks, expected {tuples}",
            chunks.len()
        ));
    }
    Ok(())
}

pub fn validate_frame(values: &[DVec3], label: &str) -> Result<(), String> {
    if values.len() != PIXELS {
        return Err(format!(
            "{label}: {} pixels, expected {PIXELS}",
            values.len()
        ));
    }
    for (pixel, xyz) in values.iter().enumerate() {
        for (component, value) in xyz.to_array().into_iter().enumerate() {
            if !value.is_finite() {
                return Err(format!(
                    "{label}: pixel {pixel}, XYZ component {component} is non-finite"
                ));
            }
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Default)]
struct Moments {
    mean: DVec3,
    m2: DVec3,
    count: u32,
}

impl Moments {
    fn add(&mut self, value: DVec3) {
        self.count += 1;
        let delta = value - self.mean;
        self.mean += delta / f64::from(self.count);
        self.m2 += delta * (value - self.mean);
    }

    fn half_width(self) -> Result<DVec3, String> {
        if !self.mean.is_finite() || !self.m2.is_finite() || self.m2.min_element() < 0.0 {
            return Err("invalid reference moments".to_owned());
        }
        let count = f64::from(self.count);
        let variance = self.m2 / (count * (count - 1.0));
        Ok(DVec3::from_array(variance.to_array().map(f64::sqrt)) * SIMULTANEOUS_T)
    }

    #[cfg(test)]
    fn envelope(self, site: Site, observed: DVec3, relative: f64) -> Result<Envelope, String> {
        let half = self.half_width()?;
        bounded_envelope(site, observed, self.mean, half, half, relative)
    }
}

/// Bounds the numerator and the unknown reference denominator separately.
fn bounded_envelope(
    site: Site,
    observed: DVec3,
    reference: DVec3,
    cpu_half: DVec3,
    error_half: DVec3,
    relative: f64,
) -> Result<Envelope, String> {
    difference_envelope(
        site, observed, reference, observed - reference, cpu_half, error_half, relative,
    )
}

fn difference_envelope(
    site: Site,
    observed: DVec3,
    reference: DVec3,
    difference: DVec3,
    cpu_half: DVec3,
    error_half: DVec3,
    relative: f64,
) -> Result<Envelope, String> {
    let error = difference.abs();
    let lower_ref = (reference.abs() - cpu_half).max(DVec3::ZERO);
    let upper_ref = reference.abs() + cpu_half;
    let lower =
        (error - error_half).max(DVec3::ZERO) / (relative * upper_ref).max(DVec3::splat(ABSOLUTE));
    let upper = (error + error_half) / (relative * lower_ref).max(DVec3::splat(ABSOLUTE));
    if !lower.is_finite() || !upper.is_finite() {
        return Err("non-finite normalized confidence limits".to_owned());
    }
    Ok(Envelope {
        site,
        observed: observed.to_array(),
        reference: reference.to_array(),
        half_width: cpu_half.to_array(),
        lower: lower.to_array(),
        upper: upper.to_array(),
    })
}

struct Envelope {
    site: Site,
    observed: [f64; 3],
    reference: [f64; 3],
    half_width: [f64; 3],
    lower: [f64; 3],
    upper: [f64; 3],
}

/// The interval and component with the largest lower ratio, ties broken by the upper one.
/// `values` is never empty: every gate takes at least one interval.
fn witness(values: &[Envelope]) -> Witness {
    ranked_witness(values, |band, component| (band.lower[component], band.upper[component]))
}

fn ranked_witness(
    values: &[Envelope],
    rank: impl Fn(&Envelope, usize) -> (f64, f64),
) -> Witness {
    let mut worst = (0usize, 0usize);
    for (index, band) in values.iter().enumerate() {
        for component in 0..3 {
            let (primary, secondary) = rank(band, component);
            let (best_primary, best_secondary) = rank(&values[worst.0], worst.1);
            if primary.total_cmp(&best_primary).then(secondary.total_cmp(&best_secondary)).is_gt()
            {
                worst = (index, component);
            }
        }
    }
    let (index, component) = worst;
    let band = &values[index];
    Witness {
        site: band.site,
        component,
        observed: band.observed[component],
        reference: band.reference[component],
        half_width: band.half_width[component],
    }
}

#[cfg(test)]
fn describe(witness: Witness) -> String {
    let Witness {
        site,
        component,
        observed,
        reference,
        half_width,
    } = witness;
    format!(
        "worst at {site:?} XYZ component {component}: GPU {observed:.6e}, CPU reference {reference:.6e} +/- {half_width:.6e}"
    )
}

fn maxima(values: &[Envelope], upper: bool) -> [f64; 3] {
    std::array::from_fn(|component| {
        values
            .iter()
            .map(|band| {
                if upper {
                    band.upper[component]
                } else {
                    band.lower[component]
                }
            })
            .fold(0.0, f64::max)
    })
}

#[cfg(test)]
fn max_gate(id: &'static str, values: &[Envelope]) -> Gate {
    max_gate_with(id, values, |low, high, witness| {
        format!(
            "largest XYZ error/budget 99% simultaneous lower {low:.4?}, upper {high:.4?}; {}",
            describe(witness)
        )
    })
}

fn max_gate_with(
    id: &'static str,
    values: &[Envelope],
    observations: impl FnOnce([f64; 3], [f64; 3], Witness) -> String,
) -> Gate {
    let low = maxima(values, false);
    let high = maxima(values, true);
    let verdict = if low.iter().any(|&ratio| ratio > 1.0) {
        Verdict::Fail
    } else if high.iter().any(|&ratio| ratio > 1.0) {
        Verdict::Inconclusive
    } else {
        Verdict::Pass
    };
    let witness = witness(values);
    Gate {
        id,
        comparisons: 3 * values.len(),
        verdict,
        observations: observations(low, high, witness),
        witness,
    }
}

#[cfg(test)]
fn tail_gate(values: &[Envelope]) -> Gate {
    tail_gate_with(values, |definite, possible, allowed, witness| {
        format!(
            "XYZ pixels over 10% or absolute floor: definite {definite:?}, possible {possible:?}, allowed {allowed} per component; {}",
            describe(witness)
        )
    })
}

fn tail_gate_with(
    values: &[Envelope],
    observations: impl FnOnce([usize; 3], [usize; 3], usize, Witness) -> String,
) -> Gate {
    let allowed = values.len() / 20;
    let definite: [usize; 3] =
        std::array::from_fn(|c| values.iter().filter(|v| v.lower[c] > 1.0).count());
    let possible: [usize; 3] =
        std::array::from_fn(|c| values.iter().filter(|v| v.upper[c] > 1.0).count());
    let verdict = if definite.iter().any(|&n| n > allowed) {
        Verdict::Fail
    } else if possible.iter().any(|&n| n > allowed) {
        Verdict::Inconclusive
    } else {
        Verdict::Pass
    };
    let witness = witness(values);
    Gate {
        id: "tail",
        comparisons: values.len() * 3,
        verdict,
        observations: observations(definite, possible, allowed, witness),
        witness,
    }
}

fn region(pixel: usize) -> usize {
    1 + usize::from(pixel % SIZE >= SIZE / 2) + 2 * usize::from(pixel / SIZE >= SIZE / 2)
}

fn sums_by_region(frame: &[DVec3], picked: &[usize]) -> [DVec3; 5] {
    let mut totals = [DVec3::ZERO; 5];
    for &pixel in picked {
        totals[0] += frame[pixel];
        totals[region(pixel)] += frame[pixel];
    }
    totals
}

fn picked_regions(stone: &[bool]) -> Result<(Vec<usize>, [usize; 5]), String> {
    if stone.len() != PIXELS {
        return Err(format!("stone mask length {}, expected {PIXELS}", stone.len()));
    }
    let picked: Vec<_> = (0..PIXELS).filter(|&i| stone[i]).collect();
    let mut counts = [0; 5];
    counts[0] = picked.len();
    for &pixel in &picked {
        counts[region(pixel)] += 1;
    }
    if counts[0] < MIN_STONE_PIXELS || counts[1..].iter().any(|&n| n < MIN_REGION_PIXELS) {
        return Err("insufficient stone or quadrant coverage".to_owned());
    }
    Ok((picked, counts))
}

/// Compares one observed estimator to its own independently randomized CPU reference.
#[cfg(test)]
pub fn accuracy(
    gpu: &[DVec3],
    reference: &[Vec<DVec3>],
    stone: &[bool],
) -> Result<[Gate; 4], String> {
    validate_frame(gpu, "GPU")?;
    if stone.len() != PIXELS || reference.len() != BATCHES {
        return Err(format!(
            "unexpected mask length {} or CPU batch count {} (need {BATCHES})",
            stone.len(),
            reference.len()
        ));
    }
    let (picked, counts) = picked_regions(stone)?;
    let mut pixels = vec![Moments::default(); picked.len()];
    let mut regions = [Moments::default(); 5];
    for (batch, frame) in reference.iter().enumerate() {
        validate_frame(frame, &format!("CPU batch {batch}"))?;
        for (stats, &pixel) in pixels.iter_mut().zip(&picked) {
            stats.add(frame[pixel]);
        }
        for (i, sum) in sums_by_region(frame, &picked).into_iter().enumerate() {
            regions[i].add(sum / counts[i] as f64);
        }
    }

    let totals = sums_by_region(gpu, &picked);
    let aggregate = regions[0].envelope(Site::Stone, totals[0] / counts[0] as f64, AGGREGATE)?;
    let quadrants = (1..5)
        .map(|i| regions[i].envelope(Site::Quadrant(i), totals[i] / counts[i] as f64, REGION))
        .collect::<Result<Vec<_>, _>>()?;
    let tail = pixels
        .iter()
        .zip(&picked)
        .map(|(&m, &i)| m.envelope(Site::Pixel(i), gpu[i], TAIL))
        .collect::<Result<Vec<_>, _>>()?;
    let per_pixel = pixels
        .iter()
        .zip(&picked)
        .map(|(&m, &i)| m.envelope(Site::Pixel(i), gpu[i], PIXEL))
        .collect::<Result<Vec<_>, _>>()?;
    Ok([
        max_gate("aggregate_xyz", &[aggregate]),
        max_gate("spatial_xyz", &quadrants),
        tail_gate(&tail),
        max_gate("max_pixel_xyz", &per_pixel),
    ])
}

/// The stone pixels whose error exceeds the every-pixel budget by more than the reference's
/// uncertainty, each with the first such XYZ component. Takes frames [`accuracy`] accepted.
///
/// # Errors
///
/// Invalid reference moments or confidence limits.
#[cfg(test)]
pub fn definite_pixels(
    gpu: &[DVec3],
    reference: &[Vec<DVec3>],
    stone: &[bool],
) -> Result<Vec<(usize, usize)>, String> {
    let mut definite = Vec::new();
    for pixel in (0..PIXELS).filter(|&i| stone[i]) {
        let mut stats = Moments::default();
        for frame in reference {
            stats.add(frame[pixel]);
        }
        let band = stats.envelope(Site::Pixel(pixel), gpu[pixel], PIXEL)?;
        if let Some(component) = band.lower.iter().position(|&ratio| ratio > 1.0) {
            definite.push((pixel, component));
        }
    }
    Ok(definite)
}

/// Confirm that a switch has an observable effect in the stone, before looking at accuracy.
pub fn sensitive(a: &[DVec3], b: &[DVec3], stone: &[bool]) -> bool {
    a.len() == PIXELS
        && b.len() == PIXELS
        && stone.len() == PIXELS
        && a.iter()
            .zip(b)
            .zip(stone)
            .any(|((a, b), &on)| on && (*a - *b).abs().max_element() > ABSOLUTE)
}

mod comparison;
mod paired;

#[cfg(test)]
pub use comparison::convergence;
pub use comparison::matched_accuracy;
pub use paired::paired_convergence;
#[cfg(test)]
mod tests;
