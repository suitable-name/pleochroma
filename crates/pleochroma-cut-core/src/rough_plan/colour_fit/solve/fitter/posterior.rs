//! The posterior of a fitted model and the misfit of its exported spectrum.

use pleochroma::{
    color::body_color::{body_color, delta_e_2000},
    optics::{absorption::AbsorptionTensor, zoning::ZoneAbsorption},
};

use super::Fitted;
use crate::rough_plan::colour_fit::solve::{
    FitConfig, FitError,
    linalg::{inverse_spd_ridged, trace_product},
    models::FitModel,
    output::{BIRGE_THRESHOLD, FitWarning, WarningKind},
    predict::{face_up_path_mm, zone_lab},
};

/// The face-up color difference (CIEDE2000) from which the refit of the exported spectrum is
/// reported as a warning.
pub(super) const EXPORT_DELTA_E_NOTICE: f64 = 0.5;

/// `erf(x)` for `x >= 0` (Abramowitz and Stegun 7.1.26, absolute error below 1.5e-7).
fn erf(x: f64) -> f64 {
    // Horner scheme with every product rounded before the sum (no fused multiply-add).
    let scaled = 0.327_591_1 * x;
    let t = 1.0 / (1.0 + scaled);
    let fifth = t * 1.061_405_429;
    let fourth_sum = -1.453_152_027 + fifth;
    let fourth = t * fourth_sum;
    let third_sum = 1.421_413_741 + fourth;
    let third = t * third_sum;
    let second_sum = -0.284_496_736 + third;
    let second = t * second_sum;
    let first_sum = 0.254_829_592 + second;
    let poly = t * first_sum;
    let decay = poly * (-x * x).exp();
    1.0 - decay
}

/// The expectation of the Huber-weighted square `min(u^2, k |u|)` of a standard normal `u`:
/// `erf(k / sqrt 2)`. The Birge ratio of a Huber fit divides by it, so that it is 1 for honest
/// noise.
fn huber_expectation(k: f64) -> f64 {
    erf(k / std::f64::consts::SQRT_2)
}

/// The largest absorption difference (per mm, 5 nm grid from 400 to 700 nm) and the largest
/// face-up CIEDE2000 (every zone, size and illuminant of the prediction settings) between the
/// fitted spectra of `model` at `params` and the exported `tensors`.
pub(super) fn export_misfit(
    model: &dyn FitModel,
    params: &[f64],
    tensors: &[AbsorptionTensor],
    config: &FitConfig,
) -> (f64, f64) {
    let (mut worst_alpha, mut worst_de) = (0.0_f64, 0.0_f64);
    for (zone, tensor) in tensors.iter().enumerate() {
        let exported = ZoneAbsorption::per_mm(tensor.clone());
        for i in 0..=60 {
            let step = 5.0 * f64::from(i);
            let lambda = 400.0 + step;
            let difference =
                (model.alpha(zone, lambda, params) - exported.alpha(lambda, None)).abs();
            worst_alpha = worst_alpha.max(difference);
        }
        for size_mm in config.prediction.sizes() {
            let path_mm = face_up_path_mm(size_mm);
            for &illuminant in &config.prediction.illuminants {
                let fitted = zone_lab(model.as_spectral(), zone, params, path_mm, illuminant);
                let refit = body_color(
                    |lambda| exported.alpha(lambda, None).max(0.0),
                    path_mm,
                    illuminant,
                )
                .lab;
                let de = delta_e_2000(fitted, refit);
                if de.is_finite() {
                    worst_de = worst_de.max(de);
                }
            }
        }
    }
    (worst_alpha, worst_de)
}

/// What the covariance of a fitted model gives, before any search.
pub(super) struct Posterior {
    /// The covariance of `[params, log_gains]`, inflated by the Birge ratio when it is above
    /// [`BIRGE_THRESHOLD`].
    pub(super) covariance: Vec<f64>,
    /// The Gauss-Newton matrix of the data term alone.
    pub(super) data_h: Vec<f64>,
    /// `trace(H^-1 H_data)`.
    pub(super) effective_params: f64,
    /// See [`ModelFit::birge_ratio`](super::super::output::ModelFit::birge_ratio).
    pub(super) birge_ratio: f64,
    /// The `Delta chi2` of the metamer search: the Birge ratio when it is above
    /// [`BIRGE_THRESHOLD`], else 1.
    pub(super) threshold: f64,
    /// What the inversion had to say.
    pub(super) warnings: Vec<FitWarning>,
}

/// The posterior of a fitted model.
///
/// The Birge ratio `R = chi2_robust / (erf(k / sqrt 2) (n_data - effective_params))` (the
/// Huber-weighted chi-square, so that a few outliers the loss already down-weights do not widen
/// the covariance) inflates the covariance by `R` when it exceeds [`BIRGE_THRESHOLD`] (the noise
/// model was too small; protects real photos too).
///
/// # Errors
///
/// [`FitError::Numerical`] when the Gauss-Newton matrix cannot be inverted even with a ridge.
pub(super) fn posterior(
    model: &dyn FitModel,
    fitted: &Fitted,
    config: &FitConfig,
    nv: usize,
) -> Result<Posterior, FitError> {
    let n = model.n_params() + nv;
    let mut warnings = Vec::new();
    let (mut covariance, ridge) = inverse_spd_ridged(&fitted.normal.h, n);
    if !ridge.is_finite() {
        return Err(FitError::Numerical(
            "the posterior covariance could not be computed",
        ));
    }
    if ridge > 0.0 {
        warnings.push(FitWarning {
            kind: WarningKind::CovarianceRegularised,
            message: format!(
                "the {} model leaves a direction undetermined: its uncertainties were computed \
                 with a ridge of {ridge:.1e} added and are underestimates along it",
                model.kind().name()
            ),
        });
    }
    let data_h: Vec<f64> = fitted
        .normal
        .h
        .iter()
        .zip(&fitted.normal.h_prior)
        .map(|(h, p)| h - p)
        .collect();
    let effective_params = trace_product(&covariance, &data_h, n);
    let dof = (fitted.normal.n_data as f64 - effective_params).max(1.0);
    let birge_ratio = fitted.normal.chi2_robust / (huber_expectation(config.huber_k) * dof);
    let inflate = birge_ratio.is_finite() && birge_ratio > BIRGE_THRESHOLD;
    if inflate {
        for value in &mut covariance {
            *value *= birge_ratio;
        }
    }
    let threshold = if inflate { birge_ratio } else { 1.0 };
    Ok(Posterior {
        covariance,
        data_h,
        effective_params,
        birge_ratio,
        threshold,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rough_plan::colour_fit::{
        forward::SpectralModel,
        solve::{
            SmoothBasisModel,
            lm::LmStop,
            problem::{Normal, PriorTerms},
        },
    };

    /// A converged fit of the one-zone basis model over two views with the Gauss-Newton matrix `h`.
    fn fitted_with(model: &SmoothBasisModel, h: Vec<f64>) -> Fitted {
        let n = model.n_params() + 2;
        Fitted {
            x: vec![0.0; n],
            normal: Normal {
                h,
                h_prior: vec![0.0; n * n],
                g: vec![0.0; n],
                cost: 1.0,
                data_cost: 1.0,
                prior: PriorTerms::default(),
                chi2: 1.0,
                chi2_robust: 1.0,
                n_data: 100,
            },
            iterations: 1,
            iterations_per_stage: vec![1],
            converged: true,
            stop: LmStop::Tolerance,
            seed_costs: vec![1.0],
            l1: Vec::new(),
        }
    }

    /// A ridge that had to be added to invert the Gauss-Newton matrix is a
    /// `CovarianceRegularised` warning (not discarded), and a matrix that cannot be inverted
    /// even with a ridge is `Numerical`, not zero variances printed as zero uncertainty.
    #[test]
    fn a_ridged_covariance_warns_and_an_uninvertible_one_fails() {
        let model = SmoothBasisModel::new(1);
        let n = model.n_params() + 2;
        let config = FitConfig::default();
        let singular = fitted_with(&model, vec![0.0; n * n]);
        let post = posterior(&model, &singular, &config, 2).expect("a ridge makes it invertible");
        assert!(
            post.warnings
                .iter()
                .any(|w| w.kind == WarningKind::CovarianceRegularised),
            "{:?}",
            post.warnings
        );
        let mut identity = vec![0.0; n * n];
        for i in 0..n {
            identity[i * n + i] = 1.0;
        }
        let clean = fitted_with(&model, identity);
        let post = posterior(&model, &clean, &config, 2).expect("an identity inverts");
        assert!(post.warnings.is_empty(), "{:?}", post.warnings);
        let broken = fitted_with(&model, vec![f64::NAN; n * n]);
        assert!(matches!(
            posterior(&model, &broken, &config, 2).err(),
            Some(FitError::Numerical(_))
        ));
    }
}
