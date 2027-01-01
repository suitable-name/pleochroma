//! The least-squares problem: the observed photos against the stored records.
//!
//! # Residuals
//!
//! For view `v`, pixel `p` and channel `c`, with the model prediction `r_c` (camera RGB relative
//! to the empty rig, from the records) and the view's gain `g_v = exp(gamma_v)`:
//!
//! ```text
//! u = (obs_c - g_v r_c) / sigma,   sigma^2 = max(photo variance + (obs_c * rel_mc)^2, floor)
//! ```
//!
//! `rel_mc^2 = var / mean^2` is the relative Monte-Carlo variance of the pixel's records. The
//! tracer stores it at two absorptions, the clear stone (`mc_*_clear`) and the pixel's own
//! reference absorption of optical depth 1 (`mc_mean`, `mc_variance`); per channel it is
//! interpolated linearly in the optical depth `tau_c = -ln(obs_c / mc_mean_clear)` clamped to
//! `0..=1` (the channel-mean clear estimate; the error this puts into the interpolated weight is
//! `ln` of the panel's color factor, a few percent of a term that is itself about 1e-4
//! relative), so pale and saturated stones are weighted by the error they really have. The
//! Monte-Carlo term is scaled by the observation, not the prediction, so the weights do not move
//! during the iteration and the objective stays comparable between steps.
//!
//! The objective is `sum rho(u) + priors` with the Huber function `rho` (`rho = u^2 / 2` up to
//! `|u| = k`, then linear; `k = 2` by default). The Gauss-Newton matrix uses the Huber weights
//! `min(1, k / |u|)`.
//!
//! # Parameters
//!
//! `x = [model parameters (np), log-gains (one per view)]`.

use std::sync::atomic::AtomicBool;

use pleochroma::cast::f64_to_f32;

use super::{
    FitConfig, FitError, GAIN_FIXED_SIGMA,
    models::{FitModel, PriorContext, PriorRow, PriorTag},
};
use crate::rough_plan::{
    colour_fit::forward::{
        FoldPlan, ForwardRecords, PixelJacobian, fold_pixel_jacobian, for_each_pixel_jacobian,
        for_each_pixel_jacobian_in_view,
    },
    photometry::ResampledImage,
};

mod lab;
mod pass;
mod residuals;

pub(super) use lab::rgb_delta_e;

use pass::{Frozen, NORMAL_CHUNK_PIXELS};
pub(super) use pass::{NormalPart, PixelPass};

/// The bound on a log-gain: gains between `e^-1` and `e`.
pub(super) const GAIN_LOG_LIMIT: f64 = 1.0;

/// The photo of one view on the working grid of its records: the area-averaged transmittance
/// image of the photo pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedView {
    /// The rig view index.
    pub view: usize,
    /// Working pixels across.
    pub width: usize,
    /// Working pixels down.
    pub height: usize,
    /// Linear camera RGB relative to the empty rig, per working pixel.
    pub values: Vec<[f32; 3]>,
    /// The variance of each value; non-finite entries mark unusable pixels.
    pub variance: Vec<[f32; 3]>,
}

impl ObservedView {
    /// The observation of rig view `view` from a resampled transmittance image.
    #[must_use]
    pub fn from_resampled(view: usize, image: &ResampledImage) -> Self {
        Self {
            view,
            width: image.grid.width,
            height: image.grid.height,
            values: image.values.clone(),
            variance: image.variance.clone(),
        }
    }
}

/// The weights of one view, aligned with its records.
pub(super) struct ViewData {
    pub view: usize,
    pub width: usize,
    pub height: usize,
    pub obs: Vec<[f32; 3]>,
    /// `1 / sigma` per pixel and channel; 0 for a pixel or channel that is not used.
    pub inv_sigma: Vec<[f32; 3]>,
    /// Pixels with at least one used channel.
    pub used_pixels: usize,
}

/// The prior part of the objective, split by term, so a report can name the dominant term.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct PriorTerms {
    /// The gain prior (common mode and deviations).
    pub gain: f64,
    /// The second-difference smoothness of model B.
    pub smoothness: f64,
    /// The weak magnitude prior of model B.
    pub magnitude: f64,
    /// The reweighted L1 prior of model A.
    pub l1: f64,
    /// The zone pull.
    pub zone_pull: f64,
}

impl PriorTerms {
    /// The sum of all terms.
    pub(super) const fn total(&self) -> f64 {
        self.gain + self.smoothness + self.magnitude + self.l1 + self.zone_pull
    }

    fn add(&mut self, tag: PriorTag, value: f64) {
        match tag {
            PriorTag::Smoothness => self.smoothness += value,
            PriorTag::Magnitude => self.magnitude += value,
            PriorTag::L1 => self.l1 += value,
            PriorTag::ZonePull => self.zone_pull += value,
        }
    }

    /// `(name, value)` pairs in a fixed order.
    pub(super) fn named(&self) -> Vec<(String, f64)> {
        vec![
            ("gain".to_owned(), self.gain),
            ("smoothness".to_owned(), self.smoothness),
            ("magnitude".to_owned(), self.magnitude),
            ("l1".to_owned(), self.l1),
            ("zone pull".to_owned(), self.zone_pull),
        ]
    }
}

/// The gradient, the Gauss-Newton matrix and the objective at a point.
pub(super) struct Normal {
    /// `n x n`, data and priors.
    pub h: Vec<f64>,
    /// `n x n`, priors only.
    pub h_prior: Vec<f64>,
    /// Gradient of the objective.
    pub g: Vec<f64>,
    /// The total objective: robust data term plus priors.
    pub cost: f64,
    /// The robust (Huber) data term alone.
    pub data_cost: f64,
    /// The prior part of `cost`, by term.
    pub prior: PriorTerms,
    /// `sum u^2` of the data.
    pub chi2: f64,
    /// `sum w u^2` of the data with the Huber weights `w = min(1, k / |u|)`:
    /// `sum min(u^2, k |u|)`, which an outlier contributes linearly instead of quadratically.
    pub chi2_robust: f64,
    /// The residuals in the data term.
    pub n_data: usize,
}

/// Held-out statistics of one view.
pub(super) struct ViewStats {
    pub pixels: usize,
    pub mean_obs: [f64; 3],
    /// The mean prediction at gain 1.
    pub mean_pred: [f64; 3],
    pub s_po: f64,
    pub s_pp: f64,
}

/// Where [`Problem::add_gain_prior`] adds the gain prior: the Hessian and the gradient of the
/// unknowns (`None` for a caller that only wants the objective, which then allocates neither)
/// and the objective.
struct GainPriorSink<'a> {
    hessian: Option<&'a mut [f64]>,
    gradient: Option<&'a mut [f64]>,
    cost: &'a mut f64,
}

/// The observed photos prepared against a set of records.
pub(super) struct Problem<'a> {
    pub records: &'a ForwardRecords,
    pub views: Vec<ViewData>,
    pub config: &'a FitConfig,
}

impl<'a> Problem<'a> {
    /// Matches the observations to the records by view index and builds the weights.
    pub(super) fn new(
        records: &'a ForwardRecords,
        observed: &[ObservedView],
        config: &'a FitConfig,
    ) -> Result<Self, FitError> {
        let mut views = Vec::with_capacity(records.views.len());
        for vr in &records.views {
            let obs = observed
                .iter()
                .find(|o| o.view == vr.view)
                .ok_or(FitError::MissingObservation(vr.view))?;
            let n = vr.pixel_count();
            if obs.width != vr.grid.width
                || obs.height != vr.grid.height
                || obs.values.len() != n
                || obs.variance.len() != n
            {
                return Err(FitError::ObservationSize(vr.view));
            }
            let mut inv_sigma = vec![[0.0_f32; 3]; n];
            let mut used_pixels = 0;
            for p in 0..n {
                if !vr.is_valid(p) {
                    continue;
                }
                // The relative Monte-Carlo variance at absorption 0 and at the pixel's reference
                // absorption (optical depth 1), interpolated per channel below.
                let relative = |variance: f32, mean: f32| {
                    let mean = f64::from(mean);
                    if mean > 1e-6 {
                        f64::from(variance) / (mean * mean)
                    } else {
                        0.0
                    }
                };
                let rel2_clear = relative(vr.mc_variance_clear[p], vr.mc_mean_clear[p]);
                let rel2_ref = relative(vr.mc_variance[p], vr.mc_mean[p]);
                let mean_clear = f64::from(vr.mc_mean_clear[p]);
                let mut any = false;
                for c in 0..3 {
                    let value = f64::from(obs.values[p][c]);
                    let photo = f64::from(obs.variance[p][c]);
                    if !(value.is_finite() && photo.is_finite()) {
                        continue;
                    }
                    // The optical depth of the channel from the observation (so the weights stay
                    // fixed during the iteration), clamped to the stored range 0 to 1.
                    let depth = if value > 0.0 && mean_clear > 1e-6 {
                        (-(value / mean_clear).ln()).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let rel2 = (rel2_ref - rel2_clear).mul_add(depth, rel2_clear)
                        * config.mc_variance_scale;
                    let monte_carlo = value * value * rel2;
                    let variance = (photo + monte_carlo).max(config.variance_floor);
                    // The weight is stored as f32 in the per-pixel table.
                    let weight = f64_to_f32(1.0 / variance.sqrt());
                    inv_sigma[p][c] = weight;
                    any = true;
                }
                if any {
                    used_pixels += 1;
                }
            }
            views.push(ViewData {
                view: vr.view,
                width: vr.grid.width,
                height: vr.grid.height,
                obs: obs.values.clone(),
                inv_sigma,
                used_pixels,
            });
        }
        Ok(Self {
            records,
            views,
            config,
        })
    }

    /// The number of views.
    pub(super) const fn view_count(&self) -> usize {
        self.views.len()
    }

    /// The sum of `ln sigma` over every residual of the data term (every channel with a weight).
    pub(super) fn log_sigma_sum(&self) -> f64 {
        self.views
            .iter()
            .flat_map(|view| view.inv_sigma.iter().flatten())
            .filter(|weight| **weight != 0.0)
            .map(|weight| -f64::from(*weight).ln())
            .sum()
    }

    /// The pixels with at least one used channel, over all views.
    pub(super) fn used_pixels(&self) -> usize {
        self.views.iter().map(|v| v.used_pixels).sum()
    }

    /// The data part of the normal equations at `x`: the pixel pass, in fixed chunks of
    /// [`NORMAL_CHUNK_PIXELS`] pixels on `threads` threads, each chunk summed serially in pixel
    /// order and the chunk partials combined in chunk order here. The chunking does not depend
    /// on `threads`, so the result is bitwise the same for any thread count. A raised `cancel`
    /// stops the pass between chunks with [`FitError::Cancelled`].
    pub(super) fn data_pass(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        active: &[bool],
        threads: usize,
        cancel: &AtomicBool,
    ) -> Result<NormalPart, FitError> {
        self.data_pass_chunked(model, x, active, threads, NORMAL_CHUNK_PIXELS, cancel)
    }

    /// [`Self::data_pass`] with chunks of `chunk_pixels` pixels (the pass uses
    /// [`NORMAL_CHUNK_PIXELS`]; a smaller chunk lets a test cross chunk boundaries inside a view).
    pub(super) fn data_pass_chunked(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        active: &[bool],
        threads: usize,
        chunk_pixels: usize,
        cancel: &AtomicBool,
    ) -> Result<NormalPart, FitError> {
        let np = model.n_params();
        let n = x.len();
        let gains: Vec<f64> = x[np..].iter().map(|g| g.exp()).collect();
        let pass = PixelPass {
            views: &self.views,
            gains: &gains,
            active,
            k: self.config.huber_k,
            np,
            n,
        };
        let parts = fold_pixel_jacobian(
            self.records,
            &x[..np],
            model.as_spectral(),
            &FoldPlan {
                chunk_pixels,
                threads,
                cancel,
            },
            &|| NormalPart::new(np, n),
            &|part: &mut NormalPart, px: PixelJacobian<'_>| pass.add(part, &px),
        )?;
        let mut total = NormalPart::new(np, n);
        for part in &parts {
            total.merge(part);
        }
        Ok(total)
    }

    /// The objective at `x` over the views marked `active`: the value of [`Normal::cost`] without
    /// the derivatives. The data term is summed in the same chunks and the same order as in
    /// [`Self::normal`], so the two agree to the bit.
    pub(super) fn cost(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        active: &[bool],
        ctx: &PriorContext<'_>,
        threads: usize,
        cancel: &AtomicBool,
    ) -> Result<f64, FitError> {
        #[cfg(test)]
        super::seam::count_cost();
        let np = model.n_params();
        let params = &x[..np];
        let frozen = Frozen {
            inner: model.as_spectral(),
            params,
        };
        let gains: Vec<f64> = x[np..].iter().map(|gain| gain.exp()).collect();
        let views = &self.views;
        let huber_k = self.config.huber_k;
        let parts = fold_pixel_jacobian(
            self.records,
            &[],
            &frozen,
            &FoldPlan {
                chunk_pixels: NORMAL_CHUNK_PIXELS,
                threads,
                cancel,
            },
            &|| 0.0_f64,
            &|sum: &mut f64, px: PixelJacobian<'_>| {
                let slot = px.view_slot;
                if !active[slot] {
                    return;
                }
                let inv_sigma = views[slot].inv_sigma[px.pixel];
                let observed = views[slot].obs[px.pixel];
                for channel in 0..3 {
                    let sigma_weight = f64::from(inv_sigma[channel]);
                    if sigma_weight == 0.0 {
                        continue;
                    }
                    let predicted = gains[slot] * px.rgb[channel];
                    let whitened = sigma_weight * (f64::from(observed[channel]) - predicted);
                    let magnitude = whitened.abs();
                    *sum += if magnitude <= huber_k {
                        0.5 * whitened * whitened
                    } else {
                        let linear = huber_k * magnitude;
                        let offset = 0.5 * huber_k * huber_k;
                        linear - offset
                    };
                }
            },
        )?;
        let mut data_cost = 0.0;
        for part in &parts {
            data_cost += part;
        }
        let mut prior = PriorTerms::default();
        self.add_gain_prior(
            x,
            np,
            active,
            ctx.pin_common_gain,
            GainPriorSink {
                hessian: None,
                gradient: None,
                cost: &mut prior.gain,
            },
        );
        let mut rows: Vec<PriorRow> = Vec::new();
        model.prior_rows(params, ctx, &mut rows)?;
        for row in &rows {
            prior.add(row.tag, 0.5 * row.value * row.value);
        }
        Ok(data_cost + prior.total())
    }

    /// The gradient and Gauss-Newton matrix at `x`, over the views marked `active`, with the
    /// pixel pass on up to `threads` threads (the answer does not depend on it).
    pub(super) fn normal(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        active: &[bool],
        ctx: &PriorContext<'_>,
        threads: usize,
        cancel: &AtomicBool,
    ) -> Result<Normal, FitError> {
        #[cfg(test)]
        super::seam::count_normal();
        let np = model.n_params();
        let unknowns = x.len();
        let params = &x[..np];
        let NormalPart {
            h: mut hessian,
            g: mut gradient,
            data_cost,
            chi2,
            chi2_robust,
            count,
            ..
        } = self.data_pass(model, x, active, threads, cancel)?;
        // Mirror the upper triangle.
        for j in 0..unknowns {
            for second in (j + 1)..unknowns {
                hessian[second * unknowns + j] = hessian[j * unknowns + second];
            }
        }
        let mut h_prior = vec![0.0; unknowns * unknowns];
        let mut prior = PriorTerms::default();
        self.add_gain_prior(
            x,
            np,
            active,
            ctx.pin_common_gain,
            GainPriorSink {
                hessian: Some(&mut h_prior),
                gradient: Some(&mut gradient),
                cost: &mut prior.gain,
            },
        );
        let mut rows: Vec<PriorRow> = Vec::new();
        model.prior_rows(params, ctx, &mut rows)?;
        for row in &rows {
            prior.add(row.tag, 0.5 * row.value * row.value);
            for &(i, value_i) in &row.entries {
                let gradient_term = row.value * value_i;
                gradient[i] += gradient_term;
                for &(j, value_j) in &row.entries {
                    let hessian_term = value_i * value_j;
                    h_prior[i * unknowns + j] += hessian_term;
                }
            }
        }
        for (total, extra) in hessian.iter_mut().zip(&h_prior) {
            *total += extra;
        }
        Ok(Normal {
            h: hessian,
            h_prior,
            g: gradient,
            cost: data_cost + prior.total(),
            data_cost,
            prior,
            chi2,
            chi2_robust,
            n_data: count,
        })
    }

    /// The constraint function of the color search at `x`: the plain data
    /// chi-square plus twice the cost of the gain prior (all views active, the common mode pinned
    /// by `config.fix_common_gain`), i.e. `-2 ln` of the likelihood with the calibration
    /// knowledge about the gains but without the priors of the spectral model.
    pub(super) fn constraint_value(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        cancel: &AtomicBool,
    ) -> Result<f64, FitError> {
        let np = model.n_params();
        let chi2 = self.data_chi2(model, x, cancel)?;
        let active = vec![true; self.view_count()];
        let mut cost = 0.0;
        self.add_gain_prior(
            x,
            np,
            &active,
            false,
            GainPriorSink {
                hessian: None,
                gradient: None,
                cost: &mut cost,
            },
        );
        Ok(2.0f64.mul_add(cost, chi2))
    }

    /// The prior terms alone at `params` and `log_gains` (all views active, the config's own gain
    /// prior), for a report of the objective at a given point.
    ///
    /// # Errors
    ///
    /// [`FitError::Numerical`] when the model's priors cannot be built.
    pub(super) fn prior_terms_at(
        &self,
        model: &dyn FitModel,
        params: &[f64],
        log_gains: &[f64],
        ctx: &PriorContext<'_>,
    ) -> Result<PriorTerms, FitError> {
        let np = params.len();
        let mut x = params.to_vec();
        x.extend_from_slice(log_gains);
        let mut terms = PriorTerms::default();
        let active = vec![true; self.view_count()];
        self.add_gain_prior(
            &x,
            np,
            &active,
            ctx.pin_common_gain,
            GainPriorSink {
                hessian: None,
                gradient: None,
                cost: &mut terms.gain,
            },
        );
        let mut rows: Vec<PriorRow> = Vec::new();
        model.prior_rows(params, ctx, &mut rows)?;
        for row in &rows {
            terms.add(row.tag, 0.5 * row.value * row.value);
        }
        Ok(terms)
    }

    /// The plain chi-square of the data term, `sum u^2`, at `x` over all views: the evaluation of
    /// a candidate without any derivative (the metamer verification). A raised `cancel` ends the
    /// sweep within one pixel with [`FitError::Cancelled`].
    pub(super) fn data_chi2(
        &self,
        model: &dyn FitModel,
        x: &[f64],
        cancel: &AtomicBool,
    ) -> Result<f64, FitError> {
        let np = model.n_params();
        let frozen = Frozen {
            inner: model.as_spectral(),
            params: &x[..np],
        };
        let gains: Vec<f64> = x[np..].iter().map(|gain| gain.exp()).collect();
        let mut chi2 = 0.0;
        for_each_pixel_jacobian(
            self.records,
            &[],
            &frozen,
            cancel,
            &mut |px: PixelJacobian<'_>| {
                let view = &self.views[px.view_slot];
                let inv_sigma = view.inv_sigma[px.pixel];
                let observed = view.obs[px.pixel];
                let gain = gains[px.view_slot];
                for channel in 0..3 {
                    let sigma_weight = f64::from(inv_sigma[channel]);
                    if sigma_weight != 0.0 {
                        let predicted = gain * px.rgb[channel];
                        let whitened = sigma_weight * (f64::from(observed[channel]) - predicted);
                        let square = whitened * whitened;
                        chi2 += square;
                    }
                }
            },
        )?;
        Ok(chi2)
    }

    /// The sigma of the common mode of the log-gains: [`FitConfig::gain_mean_sigma`], or the
    /// numerical pin [`GAIN_FIXED_SIGMA`] when [`FitConfig::fix_common_gain`] is set or `pin`
    /// asks for it (stage 2 of the staged fit).
    const fn common_gain_sigma(&self, pin: bool) -> f64 {
        if pin || self.config.fix_common_gain {
            GAIN_FIXED_SIGMA
        } else {
            self.config.gain_mean_sigma
        }
    }

    /// Adds the prior of the log-gains `x[np..]` to the Hessian `h`, the gradient `g` and the
    /// cost.
    ///
    /// The gains of the `active` views split into a common mode `m = mean(gamma)` with the prior
    /// `N(0, sigma_m^2)` and the deviations `gamma_v - m` with `N(0, sigma_d^2)` each:
    /// `0.5 (m^2 / sigma_m^2 + sum (gamma_v - m)^2 / sigma_d^2)`. The common gain is degenerate
    /// with a wavelength-flat absorption whenever the path length hardly varies across the
    /// pixels. The photo pipeline normalises every photo to its own white frame, so the common
    /// mode is 1 by construction. A view that is not active (held out) only keeps
    /// `N(0, sigma_d^2)` so the matrix stays regular.
    fn add_gain_prior(
        &self,
        x: &[f64],
        np: usize,
        active: &[bool],
        pin_common: bool,
        sink: GainPriorSink<'_>,
    ) {
        let GainPriorSink {
            mut hessian,
            mut gradient,
            cost,
        } = sink;
        #[cfg(test)]
        {
            if hessian.is_some() {
                super::seam::count_gain_prior_matrix();
            }
        }
        let unknowns = x.len();
        let deviation_precision = 1.0 / (self.config.gain_sigma * self.config.gain_sigma);
        let common_sigma = self.common_gain_sigma(pin_common);
        let common_precision = 1.0 / (common_sigma * common_sigma);
        let slots: Vec<usize> = (0..self.view_count())
            .filter(|&slot| active[slot])
            .collect();
        let inactive = active
            .iter()
            .enumerate()
            .take(self.view_count())
            .filter(|(_, on)| !**on);
        for (slot, _) in inactive {
            let index = np + slot;
            if let Some(hessian) = hessian.as_deref_mut() {
                hessian[index * unknowns + index] += deviation_precision;
            }
            if let Some(gradient) = gradient.as_deref_mut() {
                let gradient_term = x[index] * deviation_precision;
                gradient[index] += gradient_term;
            }
            let cost_term = 0.5 * x[index] * x[index] * deviation_precision;
            *cost += cost_term;
        }
        if slots.is_empty() {
            return;
        }
        let count = slots.len() as f64;
        let mean = slots.iter().map(|&slot| x[np + slot]).sum::<f64>() / count;
        let mean_cost = 0.5 * mean * mean * common_precision;
        *cost += mean_cost;
        for &slot in &slots {
            let deviation = x[np + slot] - mean;
            let deviation_cost = 0.5 * deviation * deviation * deviation_precision;
            *cost += deviation_cost;
            if let Some(gradient) = gradient.as_deref_mut() {
                let own_pull = deviation * deviation_precision;
                let common_pull = mean * common_precision / count;
                gradient[np + slot] += own_pull + common_pull;
            }
        }
        let Some(hessian) = hessian else {
            return;
        };
        let common = common_precision / (count * count) - deviation_precision / count;
        for &first in &slots {
            for &second in &slots {
                let diagonal = if first == second {
                    deviation_precision
                } else {
                    0.0
                };
                hessian[(np + first) * unknowns + np + second] += diagonal + common;
            }
        }
    }

    /// The Hessian of the gain prior alone at `n = np + views` parameters, all views active: the
    /// calibration knowledge about the gains that the metamer spread keeps (the model priors it
    /// leaves out).
    pub(super) fn gain_prior_hessian(&self, np: usize) -> Vec<f64> {
        let unknowns = np + self.view_count();
        let mut hessian = vec![0.0; unknowns * unknowns];
        let mut gradient = vec![0.0; unknowns];
        let mut cost = 0.0;
        let active = vec![true; self.view_count()];
        self.add_gain_prior(
            &vec![0.0; unknowns],
            np,
            &active,
            false,
            GainPriorSink {
                hessian: Some(&mut hessian),
                gradient: Some(&mut gradient),
                cost: &mut cost,
            },
        );
        hessian
    }

    /// The held-out statistics of the view in `slot` for the model parameters `params`. A raised
    /// `cancel` ends the sweep within one pixel with [`FitError::Cancelled`].
    pub(super) fn view_stats(
        &self,
        model: &dyn FitModel,
        params: &[f64],
        slot: usize,
        cancel: &AtomicBool,
    ) -> Result<ViewStats, FitError> {
        let frozen = Frozen {
            inner: model.as_spectral(),
            params,
        };
        let mut stats = ViewStats {
            pixels: 0,
            mean_obs: [0.0; 3],
            mean_pred: [0.0; 3],
            s_po: 0.0,
            s_pp: 0.0,
        };
        let view = &self.views[slot];
        // Only this view is evaluated: its pixels come in the same order as in a pass over all
        // views, so the sums are the same.
        for_each_pixel_jacobian_in_view(
            self.records,
            &[],
            &frozen,
            slot,
            cancel,
            &mut |px: PixelJacobian<'_>| {
                #[cfg(test)]
                super::seam::count_view_stats_pixel();
                let inv_sigma = view.inv_sigma[px.pixel];
                if inv_sigma.contains(&0.0) {
                    return;
                }
                let observed = view.obs[px.pixel];
                stats.pixels += 1;
                for channel in 0..3 {
                    let weight = f64::from(inv_sigma[channel]) * f64::from(inv_sigma[channel]);
                    stats.mean_obs[channel] += f64::from(observed[channel]);
                    stats.mean_pred[channel] += px.rgb[channel];
                    let cross = weight * px.rgb[channel] * f64::from(observed[channel]);
                    stats.s_po += cross;
                    let square = weight * px.rgb[channel] * px.rgb[channel];
                    stats.s_pp += square;
                }
            },
        )?;
        if stats.pixels > 0 {
            for c in 0..3 {
                stats.mean_obs[c] /= stats.pixels as f64;
                stats.mean_pred[c] /= stats.pixels as f64;
            }
        }
        Ok(stats)
    }
}
