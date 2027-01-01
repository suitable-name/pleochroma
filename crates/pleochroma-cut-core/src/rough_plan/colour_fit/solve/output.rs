//! The result types of the fit. Everything is plain data and serialisable; the `version` of the fit
//! is [`FIT_VERSION`], bumped whenever a field changes meaning.

use pleochroma::{
    color::body_color::Illuminant,
    optics::{absorption::AbsorptionTensor, zoning::ZoneAbsorption},
};
use serde::{Deserialize, Serialize};

use super::predict::face_up_width_mm;
use crate::rough_plan::locate::Rigid;

/// The version of the serialised fit.
///
/// - 1: every [`ZonePrediction`] was computed over twice the face-up path of the stone width it
///   names (`path_mm` holds the path used).
/// - 2: over the face-up path itself. A report of version 1 is read as one of version 2 by
///   `upgraded` of the fit.
pub const FIT_VERSION: u32 = 2;

/// The Birge ratio above which the covariance and the radii are inflated.
pub const BIRGE_THRESHOLD: f64 = 1.2;

/// The spectral model of a fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelKind {
    /// A: log-amounts of the host's catalogue chromophores.
    Chromophore,
    /// B: the fourteen-band fit basis with a smoothness prior.
    SmoothBasis,
}

impl ModelKind {
    /// A short name for reports.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Chromophore => "chromophore",
            Self::SmoothBasis => "smooth basis",
        }
    }
}

/// The predicted face-up color of a stone made of one zone, with its 1 sigma uncertainty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ZonePrediction {
    /// The zone (0 is the base zone).
    pub zone: usize,
    /// The stone width the color is predicted for, mm.
    pub size_mm: f64,
    /// The mean face-up light path used, mm.
    pub path_mm: f64,
    /// The illuminant.
    pub illuminant: Illuminant,
    /// The predicted CIELAB color (relative to the illuminant's own white).
    pub lab: [f64; 3],
    /// The 1 sigma standard deviation of each Lab component.
    pub lab_sigma: [f64; 3],
    /// The 1 sigma radius in CIEDE2000 units: the root mean square CIEDE2000 distance from the
    /// prediction over the posterior.
    pub delta_e_radius: f64,
    /// The metamer spread: the largest CIEDE2000 from `lab` among parameter vectors with
    /// `Delta chi2 <= 1` relative to the optimum, computed WITHOUT the smoothness and magnitude
    /// priors. Unlike `delta_e_radius` it does not hide directions the camera data cannot see; a
    /// spread above the accuracy target means the target is a metamer limit of the data, not an
    /// error of the fit. An estimate from a deterministic search, not a bound.
    ///
    /// The spread is the largest CIEDE2000 from `lab` among the verified end points of the
    /// constrained extremisation of `+-L*, +-a*, +-b*` and of the distance from the fit over
    /// `{chi2_data + 2 gain_prior <= optimum + Delta}` (`Delta` is 1, or the Birge ratio when
    /// that is above 1.2). Every end point is re-checked with the full nonlinear chi-square and
    /// non-negative on a 5 nm grid from 400 to 720 nm.
    ///
    /// 0 when the search did not run: for a model that was not chosen, and for a fit made by
    /// `fit_records_without_spread`.
    #[serde(default)]
    pub metamer_spread: f64,
    /// The same search with the quadratic-model candidates, before verification, for comparison
    /// with `metamer_spread`.
    #[serde(default)]
    pub metamer_spread_unverified: f64,
}

const fn one() -> f64 {
    1.0
}

/// One fitted model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelFit {
    /// The model.
    pub kind: ModelKind,
    /// The host id of a chromophore model.
    pub host_id: Option<String>,
    /// The name of every model parameter, zone-major.
    pub param_names: Vec<String>,
    /// The model parameters (natural logarithms of amounts or amplitudes), zone-major.
    pub params: Vec<f64>,
    /// The rig view index of every gain, in the order of the records.
    pub view_ids: Vec<usize>,
    /// The natural logarithm of every view's gain.
    pub log_gains: Vec<f64>,
    /// The posterior covariance of `[params, log_gains]`, row-major, `(np + views)^2` entries:
    /// the inverse of the Gauss-Newton matrix with the priors included.
    pub covariance: Vec<f64>,
    /// The fitted absorption of every zone as band sets in 1/mm (build [`ZoneAbsorption`] with
    /// [`ModelFit::zone_absorptions`]).
    pub zone_tensors: Vec<AbsorptionTensor>,
    /// The total objective (half the robust chi-square plus the priors).
    pub cost: f64,
    /// The robust (Huber) data term alone; `cost - data_cost` is the prior part.
    #[serde(default)]
    pub data_cost: f64,
    /// The prior part of `cost` by term, `(name, value)`: gain, smoothness, magnitude, l1,
    /// zone pull.
    #[serde(default)]
    pub prior_terms: Vec<(String, f64)>,
    /// The Birge ratio `chi2_robust / (erf(k / sqrt 2) (n_data - effective_params))` with the
    /// Huber-weighted chi-square (the plain ratio is `chi2 / (n_data - effective_params)`).
    /// When it exceeds
    /// [`BIRGE_THRESHOLD`] the covariance and the predictions' radii are inflated by it: the
    /// noise model was too small. 1 for a fit that was never scored.
    #[serde(default = "one")]
    pub birge_ratio: f64,
    /// The plain chi-square of the data term, `sum u^2` over the whitened residuals.
    pub chi2: f64,
    /// The number of residuals in the data term.
    pub n_data: usize,
    /// The effective number of parameters, `trace(H^-1 H_data)`.
    pub effective_params: f64,
    /// Akaike information criterion with the common noise scale of the comparison.
    pub aic: f64,
    /// Levenberg-Marquardt iterations of the winning start, summed over all its stages including
    /// the reweighted L1 rounds (so it can exceed the per-stage cap; see `iterations_per_stage`).
    pub iterations: usize,
    /// The iterations of each stage on its own: the multi-start's first stage (absent when a
    /// structured start won), the staged runs of the winner (three, or two when the common gain
    /// is fixed), one entry per reweighted L1 round (one entry for a warm start). Empty in fits
    /// saved before this field existed.
    #[serde(default)]
    pub iterations_per_stage: Vec<usize>,
    /// Whether the last run stopped on its tolerance: a step that lowered the objective by less
    /// than the tolerance, or a point where no step helps and the gradient is zero. A run that
    /// ended at the iteration limit, at a point where no step helps although the gradient is not
    /// zero, or on a non-finite objective is not converged (a [`WarningKind::NotConverged`]
    /// warning says which).
    pub converged: bool,
    /// The objective of every start after the first stage, in seed order.
    pub seed_costs: Vec<f64>,
    /// Names of parameters sitting on a bound.
    pub at_bound: Vec<String>,
    /// The predicted face-up colors: every zone, every size, every illuminant.
    pub predictions: Vec<ZonePrediction>,
}

impl ModelFit {
    /// The fitted zones as per-millimetre absorptions, ready for a `ZonedAbsorption`.
    #[must_use]
    pub fn zone_absorptions(&self) -> Vec<ZoneAbsorption> {
        self.zone_tensors
            .iter()
            .map(|tensor| ZoneAbsorption::per_mm(tensor.clone()))
            .collect()
    }

    /// The gain of every view (`exp` of the log-gain).
    #[must_use]
    pub fn gains(&self) -> Vec<f64> {
        self.log_gains.iter().map(|g| g.exp()).collect()
    }

    /// Checks the stored numbers of this model and that every prediction names a zone below
    /// `n_zones`.
    fn validate(&self, n_zones: usize) -> Result<(), String> {
        let lists: [&[f64]; 4] = [
            &self.params,
            &self.log_gains,
            &self.covariance,
            &self.seed_costs,
        ];
        let scalars = [
            self.cost,
            self.data_cost,
            self.birge_ratio,
            self.chi2,
            self.effective_params,
            self.aic,
        ];
        if !lists
            .iter()
            .flat_map(|list| list.iter())
            .all(|x| x.is_finite())
            || !scalars.iter().all(|x| x.is_finite())
            || !self.prior_terms.iter().all(|(_, value)| value.is_finite())
        {
            return Err("a stored number is not finite".to_owned());
        }
        let bands_finite = self.zone_tensors.iter().all(|tensor| {
            tensor
                .o_ray
                .iter()
                .chain(&tensor.e_ray)
                .chain(tensor.beta_ray.iter().flatten())
                .all(|band| {
                    band.center_nm.is_finite() && band.width_nm.is_finite() && band.peak.is_finite()
                })
        });
        if !bands_finite {
            return Err("a fitted absorption band is not finite".to_owned());
        }
        for prediction in &self.predictions {
            if prediction.zone >= n_zones {
                return Err(format!(
                    "a prediction names zone {} of {n_zones}",
                    prediction.zone
                ));
            }
            let numbers = prediction.lab.iter().chain(&prediction.lab_sigma).chain([
                &prediction.size_mm,
                &prediction.path_mm,
                &prediction.delta_e_radius,
                &prediction.metamer_spread,
                &prediction.metamer_spread_unverified,
            ]);
            if !numbers.into_iter().all(|x| x.is_finite()) {
                return Err("a prediction holds a number that is not finite".to_owned());
            }
        }
        Ok(())
    }
}

/// Why a model was chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChoiceReason {
    /// The caller named the model.
    UserPreference,
    /// Only one model was fitted (no host set).
    OnlyOneModel,
    /// The chromophore model is not significantly worse than the smooth basis.
    ChromophoreAcceptable,
    /// The chromophore model is significantly worse (likelihood ratio test), so the smooth basis
    /// was chosen.
    ChromophoreSignificantlyWorse,
}

/// The scores of one model in the comparison.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelScore {
    /// The model.
    pub kind: ModelKind,
    /// Plain chi-square of the data term.
    pub chi2: f64,
    /// Effective parameters.
    pub effective_params: f64,
    /// Akaike information criterion.
    pub aic: f64,
}

/// The likelihood ratio test of the chromophore model against the smooth basis.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LikelihoodRatio {
    /// `(chi2_A - chi2_B) / noise_scale2`.
    pub statistic: f64,
    /// Degrees of freedom: the difference of the effective parameters, at least 1.
    pub dof: f64,
    /// The chi-square quantile at the test level.
    pub critical: f64,
    /// Whether the statistic exceeds the quantile.
    pub chromophore_significantly_worse: bool,
}

/// The comparison of the fitted models.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelComparison {
    /// The scores, in the order of the `fits` of the fit.
    pub scores: Vec<ModelScore>,
    /// The common noise scale (a variance factor, at least 1): the data may be noisier than the
    /// noise model says.
    pub noise_scale2: f64,
    /// The likelihood ratio test, when both models were fitted.
    pub likelihood_ratio: Option<LikelihoodRatio>,
    /// The chosen model.
    pub chosen: ModelKind,
    /// Why.
    pub reason: ChoiceReason,
}

/// The result of the skin roughness search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoughnessReport {
    /// The chosen GGX roughness (alpha).
    pub roughness: f32,
    /// Every evaluated roughness with its objective, in evaluation order: the total objective
    /// plus the `ln sigma` of every residual, per residual.
    pub evaluations: Vec<(f32, f64)>,
}

/// The result of the alignment refinement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AlignmentReport {
    /// The alignment given.
    pub initial: Rigid,
    /// The alignment used for the final fit.
    pub refined: Rigid,
    /// The summed squared whitened residual before, on the pixels common to all traces.
    pub chi2_before: f64,
    /// And after.
    pub chi2_after: f64,
    /// The Gauss-Newton steps taken (accepted).
    pub steps: usize,
}

/// One held-out view of the leave-one-view-out cross-validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LovoEntry {
    /// The rig view index.
    pub view: usize,
    /// The pixels the comparison used.
    pub pixels: usize,
    /// CIEDE2000 between the held-out view's mean color and the prediction of the fit of the remaining views,
    /// with the view's gain estimated from that view alone.
    pub delta_e: f64,
    /// The same with the gain the full fit found for the view.
    pub delta_e_full_fit_gain: f64,
    /// The gain used for `delta_e`.
    pub gain: f64,
}

/// The leave-one-view-out cross-validation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LovoReport {
    /// One entry per held-out view.
    pub entries: Vec<LovoEntry>,
    /// The median of `delta_e`.
    pub median_delta_e: f64,
    /// The maximum of `delta_e`.
    pub max_delta_e: f64,
}

/// The whitened residual of one view on its working grid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidualMap {
    /// The rig view index.
    pub view: usize,
    /// Working pixels across.
    pub width: usize,
    /// Working pixels down.
    pub height: usize,
    /// `(observed - gain * predicted) / sigma` per pixel and channel; zero where `valid` is
    /// false.
    pub whitened: Vec<[f32; 3]>,
    /// Whether the pixel entered the fit.
    pub valid: Vec<bool>,
    /// Moran's I of the worst channel (spatial autocorrelation of the residual).
    pub moran: f64,
    /// Root mean square of the whitened residual over the valid pixels and channels.
    pub rms: f64,
}

/// The kind of a warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WarningKind {
    /// Many pixels were dropped by the tracer.
    PixelsDropped,
    /// The tracer lost throughput at the depth limit.
    DepthLoss,
    /// The record compression was coarse.
    CompressionCoarse,
    /// A parameter sits on a bound.
    ParameterAtBound,
    /// A model did not reach its tolerance.
    NotConverged,
    /// A gain is far from 1.
    LargeGain,
    /// The preferred model was not available.
    PreferenceIgnored,
    /// Too few valid pixels in a view for the cross-validation.
    LovoSkipped,
    /// A view has no usable pixels.
    EmptyView,
    /// The fit's Birge ratio is above [`BIRGE_THRESHOLD`]: the photos scatter more than the
    /// noise model says, and the uncertainties were inflated accordingly.
    NoiseUnderestimated,
    /// The fitted spectrum of the smooth basis (14 bands) was refitted onto the 7-band GPU basis
    /// and the refit changes a face-up color noticeably. The message carries the largest
    /// CIEDE2000 and absorption difference.
    ExportRefit,
    /// The Gauss-Newton matrix of a model is singular: a direction of the parameters is
    /// determined by neither the data nor the priors, and its uncertainty was computed with a
    /// ridge added.
    CovarianceRegularised,
    /// The catalogue resolver did not apply the chromophore recipe as given at the fitted
    /// parameters (a treatment was skipped, an entry was ignored, or the recipe could not be
    /// resolved and the stone counts as clear). The message says what.
    ResolverNote,
}

/// A warning with its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FitWarning {
    /// The kind.
    pub kind: WarningKind,
    /// A sentence for the report.
    pub message: String,
}

/// The model of the skin a fit was made with.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum FitSurface {
    /// Every triangle polished.
    Polished,
    /// Frosted with this GGX alpha.
    Frosted {
        /// The GGX alpha.
        alpha: f32,
    },
    /// Frosted; the roughness was searched.
    FrostedSearched,
}

/// How a fit was made, for its report: what the window held when it started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FitSetupRecord {
    /// The rough's name.
    pub rough_name: String,
    /// The rig's name.
    pub rig_name: String,
    /// By rig view index.
    pub view_names: Vec<String>,
    /// One note for the mask of each fitted view.
    pub mask_notes: Vec<String>,
    /// The surface model.
    pub surface: FitSurface,
    /// How far behind the stone the backlight panel is, mm.
    pub panel_setback_mm: f64,
    /// The panel's side, mm.
    pub panel_size_mm: f64,
    /// The edge band in working pixels.
    pub edge_band_px: usize,
    /// Notes about filter spectra that cover only part of the range.
    pub coverage_notes: Vec<String>,
}

impl FitSetupRecord {
    /// Whether the roughness and the panel numbers are finite.
    const fn numbers_are_finite(&self) -> bool {
        let alpha = match self.surface {
            FitSurface::Frosted { alpha } => alpha.is_finite(),
            FitSurface::Polished | FitSurface::FrostedSearched => true,
        };
        alpha && self.panel_setback_mm.is_finite() && self.panel_size_mm.is_finite()
    }
}

/// The result of a color fit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColourFit {
    /// [`FIT_VERSION`].
    pub version: u32,
    /// The zones: 1 (base) plus the shaped zones of the records.
    pub n_zones: usize,
    /// The fitted models: the chromophore model first (when a host was set), then the smooth
    /// basis.
    pub fits: Vec<ModelFit>,
    /// The index of the chosen model in `fits`.
    pub chosen_index: usize,
    /// The comparison.
    pub comparison: ModelComparison,
    /// The roughness search (only from the whole fit with a search configured).
    pub roughness: Option<RoughnessReport>,
    /// The alignment refinement (only from the whole fit with it enabled).
    pub alignment: Option<AlignmentReport>,
    /// The cross-validation of the chosen model.
    pub lovo: Option<LovoReport>,
    /// The residual maps of the chosen model, one per view. A report stored with a plan holds
    /// none ([`Self::without_residual_maps`]).
    pub residuals: Vec<ResidualMap>,
    /// The pixel-weighted mean of the views' Moran's I.
    pub structured_score: f64,
    /// The pixel-weighted root mean square whitened residual.
    pub residual_rms: f64,
    /// Whether the residual is structured enough to ask the user whether the stone is zoned.
    pub suggest_zoning: bool,
    /// Warnings.
    pub warnings: Vec<FitWarning>,
    /// How the fit was made. `None` for a fit whose maker did not say; a report stored before
    /// the field existed reads so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<FitSetupRecord>,
}

impl ColourFit {
    /// This report without its per-pixel residual maps: the form that is stored with a plan.
    ///
    /// The maps are a by-product of the fit and by far its largest part: as JSON a working
    /// pixel takes 20 to 40 bytes, so the maps of eight views of 384 pixels are 24 to 47 MB.
    /// The figures the report draws from them stay (`structured_score`, `residual_rms`,
    /// `suggest_zoning`). A reader that wants the maps of a stored report fits again.
    #[must_use]
    pub fn without_residual_maps(&self) -> Self {
        Self {
            version: self.version,
            n_zones: self.n_zones,
            fits: self.fits.clone(),
            chosen_index: self.chosen_index,
            comparison: self.comparison.clone(),
            roughness: self.roughness.clone(),
            alignment: self.alignment.clone(),
            lovo: self.lovo.clone(),
            residuals: Vec::new(),
            structured_score: self.structured_score,
            residual_rms: self.residual_rms,
            suggest_zoning: self.suggest_zoning,
            warnings: self.warnings.clone(),
            setup: self.setup.clone(),
        }
    }

    /// This report with the meaning its fields have at [`FIT_VERSION`]; a report of a newer
    /// version is returned as it is.
    ///
    /// Version 1 computed every predicted color over twice the face-up path of the stone width
    /// it names. The color, its uncertainty and `path_mm` belong together and are kept;
    /// `size_mm` becomes the width whose face-up path `path_mm` is (twice the stored width for
    /// a fit made with the settings of that time).
    #[must_use]
    pub fn upgraded(mut self) -> Self {
        if self.version < 2 {
            for model in &mut self.fits {
                for prediction in &mut model.predictions {
                    prediction.size_mm = face_up_width_mm(prediction.path_mm);
                }
            }
            self.version = 2;
        }
        self
    }

    /// Checks that this report is consistent enough for its accessors to work: a report read from
    /// a file may be damaged or edited.
    ///
    /// The rules: `fits` is not empty; `chosen_index` is a valid index of `fits`;
    /// `comparison.scores` has one entry per fit; `n_zones` is at least 1; every prediction names
    /// a zone below `n_zones`; every stored number is finite.
    ///
    /// # Errors
    ///
    /// The text names the first rule that failed.
    pub fn validate(&self) -> Result<(), String> {
        if self.fits.is_empty() {
            return Err("the report holds no fitted model".to_owned());
        }
        if self.chosen_index >= self.fits.len() {
            return Err(format!(
                "the chosen model {} is not among the {} fitted models",
                self.chosen_index,
                self.fits.len()
            ));
        }
        if self.comparison.scores.len() != self.fits.len() {
            return Err(format!(
                "the comparison scores {} models but {} were fitted",
                self.comparison.scores.len(),
                self.fits.len()
            ));
        }
        if self.n_zones < 1 {
            return Err("the report has no zone".to_owned());
        }
        for (index, model) in self.fits.iter().enumerate() {
            model
                .validate(self.n_zones)
                .map_err(|rule| format!("model {index}: {rule}"))?;
        }
        let comparison_numbers = self
            .comparison
            .scores
            .iter()
            .flat_map(|score| [score.chi2, score.effective_params, score.aic])
            .chain([
                self.comparison.noise_scale2,
                self.structured_score,
                self.residual_rms,
            ]);
        if !comparison_numbers.into_iter().all(f64::is_finite) {
            return Err("the comparison or a residual figure is not finite".to_owned());
        }
        if let Some(ratio) = &self.comparison.likelihood_ratio
            && !(ratio.statistic.is_finite() && ratio.dof.is_finite() && ratio.critical.is_finite())
        {
            return Err("the likelihood ratio is not finite".to_owned());
        }
        if let Some(roughness) = &self.roughness
            && !(roughness.roughness.is_finite()
                && roughness
                    .evaluations
                    .iter()
                    .all(|(alpha, cost)| alpha.is_finite() && cost.is_finite()))
        {
            return Err("the roughness search holds a number that is not finite".to_owned());
        }
        if let Some(lovo) = &self.lovo
            && !(lovo.median_delta_e.is_finite()
                && lovo.max_delta_e.is_finite()
                && lovo.entries.iter().all(|entry| {
                    entry.delta_e.is_finite()
                        && entry.delta_e_full_fit_gain.is_finite()
                        && entry.gain.is_finite()
                }))
        {
            return Err("the cross-validation holds a number that is not finite".to_owned());
        }
        if let Some(alignment) = &self.alignment
            && !(alignment.chi2_before.is_finite() && alignment.chi2_after.is_finite())
        {
            return Err("the alignment report holds a number that is not finite".to_owned());
        }
        if self
            .residuals
            .iter()
            .any(|map| !map.moran.is_finite() || !map.rms.is_finite())
        {
            return Err("a residual map holds a figure that is not finite".to_owned());
        }
        if let Some(setup) = &self.setup
            && !setup.numbers_are_finite()
        {
            return Err("a number of the fit's setup is not finite".to_owned());
        }
        Ok(())
    }

    /// The chosen model's fit.
    ///
    /// # Panics
    ///
    /// When `chosen_index` is not an index of `fits`; a report that passed [`Self::validate`]
    /// cannot do that.
    #[must_use]
    pub fn chosen_fit(&self) -> &ModelFit {
        &self.fits[self.chosen_index]
    }

    /// The chosen model's zones as per-millimetre absorptions.
    ///
    /// # Panics
    ///
    /// As [`Self::chosen_fit`].
    #[must_use]
    pub fn zone_absorptions(&self) -> Vec<ZoneAbsorption> {
        self.chosen_fit().zone_absorptions()
    }

    /// The chosen model's prediction for `zone`, `size_mm` (within 1e-9) and `illuminant`.
    ///
    /// # Panics
    ///
    /// As [`Self::chosen_fit`].
    #[must_use]
    pub fn prediction(
        &self,
        zone: usize,
        size_mm: f64,
        illuminant: Illuminant,
    ) -> Option<&ZonePrediction> {
        self.chosen_fit().predictions.iter().find(|p| {
            p.zone == zone && (p.size_mm - size_mm).abs() < 1e-9 && p.illuminant == illuminant
        })
    }
}
