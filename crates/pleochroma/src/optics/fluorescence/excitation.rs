//! Wavelength measure of the excitation spectrum.

use super::{BINS, EMISSION_MAX_NM, EXCITATION_MIN_NM, floor_to_bin};
use crate::{
    cast::f64_to_f32,
    optics::absorption::{AbsorptionBand, BandShape},
};

/// A CDF of the sum of the bands in wavelength measure, using cells of 1 nm.
#[derive(Debug, Clone)]
pub(super) struct Excitation {
    bands: Vec<AbsorptionBand>,
    cumulative: Vec<f64>,
}

impl Excitation {
    pub(super) fn new(bands: &[AbsorptionBand]) -> Self {
        let bands: Vec<_> = bands
            .iter()
            .copied()
            .filter(|b| {
                b.center_nm.is_finite()
                    && b.center_nm > 0.0
                    && b.width_nm.is_finite()
                    && b.width_nm > 0.0
                    && b.peak.is_finite()
                    && b.peak > 0.0
            })
            .collect();
        let mut table = Self {
            bands,
            cumulative: Vec::with_capacity(BINS + 1),
        };
        table.cumulative.push(0.0);
        for i in 0..BINS {
            let lower = cell_start(i);
            let area = table.integrate(lower, lower + 1.0);
            table.cumulative.push(table.cumulative[i] + area);
        }
        table
    }

    #[cfg(test)]
    pub(super) fn cumulative(&self) -> &[f64] {
        &self.cumulative
    }

    fn integrate(&self, lower: f64, upper: f64) -> f64 {
        self.bands
            .iter()
            .map(|band| band_area(*band, lower, upper))
            .sum()
    }

    pub(super) fn area(&self, lambda: f32) -> f64 {
        let upper = lambda.clamp(EXCITATION_MIN_NM, EMISSION_MAX_NM);
        let i = floor_to_bin(upper - EXCITATION_MIN_NM).min(BINS - 1);
        self.cumulative[i] + self.integrate(cell_start(i), f64::from(upper))
    }

    /// The cell is selected by its integrated mass. Conditional inversion integrates the
    /// same density on the truncated cell, so their product has PDF alpha(lambda) / area.
    /// The path's vertex rate supplies the area and the proposal cancels alpha in the kernel.
    pub(super) fn sample(&self, lambda_em: f32, u: f32) -> f32 {
        let area = self.area(lambda_em);
        let target = f64::from(u.clamp(0.5 * f32::EPSILON, 1.0_f32.next_down())) * area;
        let upper = self.cumulative.partition_point(|&c| c <= target);
        let i = upper.saturating_sub(1).min(BINS - 1);
        let cell = cell_start(i);
        let target = target - self.cumulative[i];
        let mut lo = cell;
        let mut hi = (cell + 1.0).min(f64::from(lambda_em));
        // A 1 nm bracket is refined below the f32 wavelength resolution.
        for _ in 0..24 {
            let mid = f64::midpoint(lo, hi);
            if self.integrate(cell, mid) < target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        f64_to_f32(f64::midpoint(lo, hi)).min(lambda_em.next_down())
    }
}

fn cell_start(i: usize) -> f64 {
    f64::from(EXCITATION_MIN_NM) + i as f64
}

fn band_area(band: AbsorptionBand, lower: f64, upper: f64) -> f64 {
    let center = f64::from(band.center_nm);
    let sigma = f64::from(band.width_nm);
    let peak = f64::from(band.peak);
    let (z_lo, z_hi, span) = match band.shape {
        BandShape::GaussianWavelength => (
            (lower - center) / sigma,
            (upper - center) / sigma,
            (upper - lower) / sigma,
        ),
        BandShape::GaussianEnergy => {
            let z_at = |lambda| (1.0e7 / (sigma * center)) * ((lambda - center) / lambda);
            (
                z_at(lower),
                z_at(upper),
                (upper - lower) * (1.0e7 / (lower * upper * sigma)),
            )
        }
    };
    if span <= 1.0 {
        // Integrate broad cells directly in nm. For extreme widths or remote centers,
        // rounding can make the two transformed endpoints numerically identical.
        let z_at = |lambda| match band.shape {
            BandShape::GaussianWavelength => (lambda - center) / sigma,
            BandShape::GaussianEnergy => (1.0e7 / (sigma * center)) * ((lambda - center) / lambda),
        };
        return peak * gauss_legendre(lower, upper, |lambda| gaussian(z_at(lambda)));
    }
    match band.shape {
        BandShape::GaussianWavelength => peak * sigma * integrate_standard(z_lo, z_hi, gaussian),
        BandShape::GaussianEnergy => {
            // Increasing z corresponds to decreasing wavenumber. Transform back to
            // wavelength measure with d(lambda)/dz = sigma * lambda^2 / 1e7.
            peak * integrate_standard(z_lo, z_hi, |z| {
                let lambda = center / (-(sigma * center / 1.0e7)).mul_add(z, 1.0);
                gaussian(z) * (sigma * lambda * lambda / 1.0e7)
            })
        }
    }
}

fn gaussian(z: f64) -> f64 {
    (-0.5 * z * z).exp()
}

/// Composite eight-point Gauss-Legendre on intervals no wider than one sigma.
/// Standardized intervals resolve narrow bands independently of the wavelength cell.
/// Beyond 42 sigma the Gaussian is below the f64 subnormal range.
fn integrate_standard(lower: f64, upper: f64, density: impl Fn(f64) -> f64) -> f64 {
    let end = upper.min(42.0);
    let mut lo = lower.max(-42.0);
    let mut integral = 0.0;
    while lo.total_cmp(&end).is_lt() {
        let hi = (lo + 1.0).min(end);
        integral += gauss_legendre(lo, hi, &density);
        lo = hi;
    }
    integral
}

fn gauss_legendre(lower: f64, upper: f64, density: impl Fn(f64) -> f64) -> f64 {
    const GAUSS: [(f64, f64); 4] = [
        (0.183_434_642_495_649_8, 0.362_683_783_378_362),
        (0.525_532_409_916_329, 0.313_706_645_877_887_3),
        (0.796_666_477_413_626_7, 0.222_381_034_453_374_5),
        (0.960_289_856_497_536_3, 0.101_228_536_290_376_3),
    ];
    let mid = f64::midpoint(lower, upper);
    let radius = (upper - lower) * 0.5;
    let estimate: f64 = GAUSS
        .iter()
        .map(|&(x, weight)| {
            let offset = radius * x;
            weight * (density(mid - offset) + density(mid + offset))
        })
        .sum();
    radius * estimate
}
