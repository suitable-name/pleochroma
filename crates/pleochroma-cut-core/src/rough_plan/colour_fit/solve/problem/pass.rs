//! The frozen model and the per-pixel pass of the normal equations.

use super::ViewData;
use crate::rough_plan::colour_fit::forward::{PixelJacobian, SpectralModel};

/// A model with its parameters frozen: no parameters, so the forward evaluator skips the
/// Jacobian and returns the `f64` prediction only.
pub(super) struct Frozen<'a> {
    pub(super) inner: &'a dyn SpectralModel,
    pub(super) params: &'a [f64],
}

impl SpectralModel for Frozen<'_> {
    fn n_params(&self) -> usize {
        0
    }

    fn alpha(&self, zone: usize, lambda_nm: f64, _params: &[f64]) -> f64 {
        self.inner.alpha(zone, lambda_nm, self.params)
    }

    fn dalpha(&self, _zone: usize, _lambda_nm: f64, _params: &[f64], _out: &mut [f64]) {}
}

/// Pixels per chunk of the normal-equation pass. Fixed (never derived from the core count): each
/// chunk is summed serially in pixel order and the chunks are combined in order, so the sums are
/// the same for any thread count. About 30 chunks per default view of 60 000 pixels.
pub(super) const NORMAL_CHUNK_PIXELS: usize = 2048;

/// The data part of the normal equations over one chunk of pixels (or, merged, over all).
pub(in super::super) struct NormalPart {
    /// Upper triangle of the `n x n` Gauss-Newton matrix (row-major, the lower half stays 0).
    pub h: Vec<f64>,
    pub g: Vec<f64>,
    pub data_cost: f64,
    pub chi2: f64,
    pub chi2_robust: f64,
    pub count: usize,
    /// Scratch: the scaled Jacobian row of one channel.
    pub row: Vec<f64>,
}

impl NormalPart {
    /// An empty part for `np` model parameters and `n` unknowns.
    pub(in super::super) fn new(np: usize, n: usize) -> Self {
        Self {
            h: vec![0.0; n * n],
            g: vec![0.0; n],
            data_cost: 0.0,
            chi2: 0.0,
            chi2_robust: 0.0,
            count: 0,
            row: vec![0.0; np],
        }
    }

    /// Adds `other` to `self`; called in chunk order.
    pub(super) fn merge(&mut self, other: &Self) {
        for (own, added) in self.h.iter_mut().zip(&other.h) {
            *own += added;
        }
        for (own, added) in self.g.iter_mut().zip(&other.g) {
            *own += added;
        }
        self.data_cost += other.data_cost;
        self.chi2 += other.chi2;
        self.chi2_robust += other.chi2_robust;
        self.count += other.count;
    }
}

/// What the per-pixel accumulation of [`Problem::normal`](super::Problem::normal) reads (shared by all chunks).
pub(in super::super) struct PixelPass<'a> {
    pub views: &'a [ViewData],
    pub gains: &'a [f64],
    pub active: &'a [bool],
    pub k: f64,
    pub np: usize,
    pub n: usize,
}

impl PixelPass<'_> {
    /// Adds the residuals of one pixel to `part`.
    pub(in super::super) fn add(&self, part: &mut NormalPart, px: &PixelJacobian<'_>) {
        let (np, unknowns, huber_k) = (self.np, self.n, self.k);
        let slot = px.view_slot;
        if !self.active[slot] {
            return;
        }
        let view = &self.views[slot];
        let inv_sigma = view.inv_sigma[px.pixel];
        let observed = view.obs[px.pixel];
        let gain = self.gains[slot];
        let gain_index = np + slot;
        let NormalPart {
            h: hessian,
            g: gradient,
            data_cost,
            chi2,
            chi2_robust,
            count,
            row,
        } = part;
        for channel in 0..3 {
            let sigma_weight = f64::from(inv_sigma[channel]);
            if sigma_weight == 0.0 {
                continue;
            }
            let predicted = gain * px.rgb[channel];
            let whitened = sigma_weight * (f64::from(observed[channel]) - predicted);
            let magnitude = whitened.abs();
            let huber_weight = if magnitude <= huber_k {
                1.0
            } else {
                huber_k / magnitude
            };
            *data_cost += if magnitude <= huber_k {
                0.5 * whitened * whitened
            } else {
                let linear = huber_k * magnitude;
                let offset = 0.5 * huber_k * huber_k;
                linear - offset
            };
            let square = whitened * whitened;
            *chi2 += square;
            let robust_square = huber_weight * whitened * whitened;
            *chi2_robust += robust_square;
            *count += 1;
            let factor = -sigma_weight * gain;
            let jac = &px.jacobian[channel * np..(channel + 1) * np];
            for j in 0..np {
                row[j] = factor * jac[j];
            }
            let row_gain = factor * px.rgb[channel];
            for j in 0..np {
                let weighted = huber_weight * row[j];
                let gradient_term = weighted * whitened;
                gradient[j] += gradient_term;
                for second in j..np {
                    let hessian_term = weighted * row[second];
                    hessian[j * unknowns + second] += hessian_term;
                }
                let gain_term = weighted * row_gain;
                hessian[j * unknowns + gain_index] += gain_term;
            }
            let gain_gradient = huber_weight * whitened * row_gain;
            gradient[gain_index] += gain_gradient;
            let gain_hessian = huber_weight * row_gain * row_gain;
            hessian[gain_index * unknowns + gain_index] += gain_hessian;
        }
    }
}
