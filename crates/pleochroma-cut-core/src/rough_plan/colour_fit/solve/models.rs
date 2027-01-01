//! The spectral models of the fit, as [`SpectralModel`]s for the forward
//! evaluator plus what the solver needs on top (bounds, seeds, priors).
//!
//! * [`ChromophoreModel`] (A): per zone, the log-amounts of the selectable elements of a catalogue
//!   host. The absorption is the catalogue resolver's own: the amounts go into a `ColorRecipe`,
//!   `resolve` returns the band sets, and `ZoneAbsorption::alpha` evaluates them (the
//!   orientation mean for a pleochroic host, since the rig does not know the crystal axis). The
//!   resolver is not linear in the amounts (pair laws, valence splits, the 8 band budget), so the
//!   derivative is a central difference in the log-amount with a fixed step
//!   ([`CHROMOPHORE_FD_STEP`](chromophore::CHROMOPHORE_FD_STEP)), clamped at the bounds. Resolution is cached per parameter vector.
//! * [`SmoothBasisModel`] (B): per zone, the log-amplitudes of the fourteen bands of
//!   [`FIT_BASIS_NM`]; the derivative is analytic. The fitted spectrum is exported to the
//!   renderer (and the GPU, which carries at most eight bands per material) by a least-squares
//!   refit onto the seven-band body-color basis, see [`SmoothBasisModel`].
//!
//! Parameters are zone-major: zone `z` owns `params[z * per_zone .. (z + 1) * per_zone]`.
//!
//! # The priors of model B
//!
//! The camera sees three numbers per pixel and path length, so a fourteen-band spectrum has a
//! large null space: the priors only have to bound it, and must never decide the answer. Two
//! rules follow:
//!
//! 1. **The prior acts on the linear amplitudes `a_k = exp(theta_k)`, not on their logarithms.**
//!    A prior on the logarithms charges an empty band (log `-13.8`) so heavily that the
//!    optimiser prefers a wavelength-flat floor.
//! 2. **"Zero absorption" must be free.** A physical stone is transparent over most of the
//!    visible, so the magnitude prior is an exponential (L1) prior on `a_k`, whose cost vanishes
//!    at zero, not a Gaussian centred on 0.1 per mm.
//!
//! The smoothness prior is a Gaussian-process prior on the amplitude vector,
//! `cost = 1/2 a^T K^-1 a`, with the covariance `K_kl = sigma_a^2 k(|c_k - c_l| / ell)` over the
//! basis centres `c` (nm). The kernel is the **Matern 5/2** kernel
//! `k(r) = (1 + sqrt5 r + 5 r^2 / 3) exp(-sqrt5 r)`. The squared exponential is avoided: it
//! forbids, by construction, features narrower than `ell / sqrt2` (42 nm), and its `K` is
//! badly conditioned. Matern 5/2 is twice differentiable, keeps `K` well conditioned, and
//! still keeps the null space bounded.
//!
//! The scales matter as much as the kernel. `sigma_a` is the prior standard deviation of an
//! amplitude, and body-color amplitudes are 0.01 to 0.3 per mm, so a wide `sigma_a` bounds
//! nothing and the camera's null directions are set by noise. With `sigma_a = 0.3` per mm and
//! the L1 scale `b = 0.05` per mm, a saturated two-band truth costs about 9 and a camera
//! metamer with a red hump of 0.38 per mm about 29, so the data decides between them.
//!
//! A scale-free "shape" prior was rejected: along the directions the camera leaves free, the
//! magnitude prior then picks one broad hump with dead edges, and no smoothness measure pulls
//! that back without charging the validation truths far more than their budget. The null
//! space is a metamer statement, which the spread reports (see `predict`).
//!
//! With `L L^T = K^-1` (Cholesky) the cost is `1/2 |L^T a|^2`, so the prior rows are
//! `r_i = sum_{k >= i} L_ki a_k` with `dr_i / dtheta_k = L_ki a_k`. The exponential prior
//! `cost_k = a_k / b` has the row `r_k = sqrt(2 a_k / b)`, `dr_k / dtheta_k = r_k / 2`.

use std::sync::{Arc, Mutex, PoisonError};

use pleochroma::optics::absorption::{AbsorptionTensor, BODY_COLOR_BASIS_NM, body_color_bands};

use super::{
    FitConfig, FitError, ModelKind,
    basis_table::basis_row,
    linalg::{cholesky, inverse_spd, solve_spd},
};
use crate::rough_plan::colour_fit::forward::SpectralModel;

mod amplitude;
mod chromophore;

use amplitude::AmplitudeModel;
pub(super) use chromophore::ChromophoreModel;

/// Bounds of a basis log-amplitude of the smooth model: 1e-6 to 30 per mm.
const BASIS_LOG_MIN: f64 = -13.815_510_557_964_274;
const BASIS_LOG_MAX: f64 = 3.401_197_381_662_155_4;
/// The level of the tilted seeds of the smooth model, 0.1 per mm (`ln 0.1 = -ln 10`).
const SEED_LOG_LEVEL: f64 = -std::f64::consts::LN_10;

/// The largest amplitude of the amplitude-space view of model B, per mm (`exp(BASIS_LOG_MAX)`).
const AMPLITUDE_MAX: f64 = 30.0;

/// The basis of the smooth-basis fit: `(centre nm, width nm)` of fourteen Gaussians.
///
/// The Gaussians are 25 nm apart from 395 to 720 nm, each with a standard deviation of 15 nm
/// (FWHM 35 nm). The 395 nm band follows the 390 nm absorber tail of the saturated validation
/// truth. The width is the wavelength-domain standard deviation, converted to the wavenumber
/// standard deviation `width * 1e7 / centre^2` of an energy-domain band exactly as
/// `body_color_bands` does for the body-color basis.
///
/// The width is narrower than the spacing on purpose: a non-negative sum of Gaussians cannot
/// follow a feature narrower than its widest member, and at 25 nm the 395 nm band is wider than
/// the 390 nm absorber it has to follow. At 15 nm the ripple of a flat non-negative sum at the
/// spacing `h = 25 nm` is `2 exp(-2 pi^2 (15 / 25)^2) = 0.17 %`, the widest width under 0.2 %
/// that still resolves the absorber.
///
/// The fit needs its own table: the seven bands of `BODY_COLOR_BASIS_NM` belong to the
/// body-color slider and the GPU, and are too wide to follow a crystal-field band of 25 to
/// 35 nm. The GPU export refits onto them, see [`SmoothBasisModel`]; the `ExportRefit` warning
/// reports a noticeable change.
pub const FIT_BASIS_NM: [(f32, f32); 14] = [
    (395.0, 15.0),
    (420.0, 15.0),
    (445.0, 15.0),
    (470.0, 15.0),
    (495.0, 15.0),
    (520.0, 15.0),
    (545.0, 15.0),
    (570.0, 15.0),
    (595.0, 15.0),
    (620.0, 15.0),
    (645.0, 15.0),
    (670.0, 15.0),
    (695.0, 15.0),
    (720.0, 15.0),
];

/// The value of band `k` of `basis` at `lambda_nm` (unit peak), Gaussian in wavenumber.
pub(super) fn basis_value(basis: &[(f32, f32)], k: usize, lambda_nm: f64) -> f64 {
    let (centre, width) = basis[k];
    let sigma_nu = f64::from(width) * 1.0e7 / (f64::from(centre) * f64::from(centre));
    let delta_nm = f64::from(centre) - lambda_nm;
    let nu_diff = 1.0e7 * delta_nm / (lambda_nm * f64::from(centre));
    let t = nu_diff / sigma_nu;
    (-0.5 * t * t).exp()
}

/// The Matern 5/2 kernel at the scaled distance `r = |d| / ell`.
fn matern52(r: f64) -> f64 {
    let s = 5.0_f64.sqrt() * r;
    (1.0 + s + s * s / 3.0) * (-s).exp()
}

/// The lower Cholesky factor `L` (row-major, `BANDS x BANDS`) of the precision matrix
/// `K^-1` of the smoothness prior, `K_kl = sigma_a^2 matern52(|c_k - c_l| / ell_nm)` over the
/// centres of [`FIT_BASIS_NM`]. `None` when the parameters are not positive finite numbers or
/// `K` is numerically singular (a length of many band spacings); `FitConfig::validate` rejects
/// such a configuration, so the model never meets `None` in a running fit.
pub(super) fn smoothness_factor(sigma_a: f64, ell_nm: f64) -> Option<Vec<f64>> {
    if !(sigma_a.is_finite() && sigma_a > 0.0 && ell_nm.is_finite() && ell_nm > 0.0) {
        return None;
    }
    let n = FIT_BASIS_NM.len();
    let mut k = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..n {
            let d = f64::from(FIT_BASIS_NM[i].0 - FIT_BASIS_NM[j].0).abs();
            k[i * n + j] = sigma_a * sigma_a * matern52(d / ell_nm);
        }
    }
    let precision = inverse_spd(&k, n)?;
    cholesky(&precision, n)
}

/// Which prior a [`PriorRow`] belongs to (the report names the dominant term).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PriorTag {
    /// The Gaussian-process smoothness of the amplitudes of model B.
    Smoothness,
    /// The exponential (L1) magnitude prior of model B.
    Magnitude,
    /// The reweighted L1 prior of model A.
    L1,
    /// The pull of the zones towards the base zone.
    ZonePull,
}

/// One prior residual row: `value` and its derivative with respect to some parameters.
#[derive(Debug, Clone)]
pub(super) struct PriorRow {
    pub value: f64,
    pub entries: Vec<(usize, f64)>,
    pub tag: PriorTag,
}

/// What the priors depend on besides the parameters.
pub(super) struct PriorContext<'a> {
    pub config: &'a FitConfig,
    /// The reweighted L1 weights (one per parameter; only the chromophore model reads them).
    pub l1_weights: &'a [f64],
    /// Pin the common mode of the log-gains (stage 2 of the staged fit).
    pub pin_common_gain: bool,
    /// Whether the model's own priors (smoothness, magnitude, L1, zone pull) are in the
    /// objective. `false` leaves the data term and the gain prior alone: the data-only optimum
    /// of the constrained color search.
    pub model_priors: bool,
}

/// A spectral model together with what the solver needs.
pub(super) trait FitModel: SpectralModel {
    /// `self` as the forward evaluator's trait object.
    fn as_spectral(&self) -> &dyn SpectralModel;
    /// Which model.
    fn kind(&self) -> ModelKind;
    /// The number of zones.
    fn zone_count(&self) -> usize;
    /// Parameters per zone.
    fn per_zone(&self) -> usize;
    /// Names of all parameters.
    fn param_names(&self) -> Vec<String>;
    /// Lower and upper bounds of all parameters.
    fn bounds(&self) -> (Vec<f64>, Vec<f64>);
    /// The `index`-th deterministic start.
    fn seed(&self, index: usize) -> Vec<f64>;
    /// Appends the prior residual rows at `params`.
    ///
    /// # Errors
    ///
    /// [`FitError::Numerical`] when a prior of the model cannot be built (`FitConfig::validate`
    /// refuses the configurations that would do that, so a running fit never meets it).
    fn prior_rows(
        &self,
        params: &[f64],
        ctx: &PriorContext<'_>,
        out: &mut Vec<PriorRow>,
    ) -> Result<(), FitError>;
    /// What the model's catalogue resolver did not apply as given at `params`, one sentence each
    /// and without repeats. Empty for a model without a resolver.
    fn resolver_notes(&self, _params: &[f64]) -> Vec<String> {
        Vec::new()
    }
    /// The reweighted L1 weights for the next round (all 1 for a model without L1).
    fn l1_weights(&self, params: &[f64]) -> Vec<f64>;
    /// The band sets of every zone at `params`.
    fn tensors(&self, params: &[f64]) -> Vec<AbsorptionTensor>;
    /// The step of a central difference in a parameter (for the derivative of derived
    /// quantities such as the color).
    fn fd_step(&self) -> f64;
    /// The host id, for a chromophore model.
    fn host(&self) -> Option<&str> {
        None
    }
    /// An independent copy (its own caches; the smooth model shares its configuration-keyed
    /// factor cache on purpose), for use on another thread.
    fn duplicate(&self) -> Box<dyn FitModel>;
    /// Extra deterministic starts derived from a fitted parameter vector, each a full model
    /// parameter vector. Empty for a model that has none.
    fn structured_starts(&self, _params: &[f64]) -> Vec<Vec<f64>> {
        Vec::new()
    }
    /// A parametrisation of the same absorption in which the data term is much closer to a
    /// quadratic, for the constrained color search; `None` when the model's own
    /// parameters are already the right ones. The returned model has the same zones and no
    /// priors, and `to_search_space`/`search_to_model_params` convert parameter vectors (without
    /// gains) between the two.
    fn search_space(&self) -> Option<Box<dyn FitModel>> {
        None
    }
    /// The parameters of [`search_space`](Self::search_space) for the model parameters `params`.
    fn to_search_space(&self, params: &[f64]) -> Vec<f64> {
        params.to_vec()
    }
    /// The model parameters for the search-space parameters `search`.
    fn search_to_model_params(&self, search: &[f64]) -> Vec<f64> {
        search.to_vec()
    }
}

/// Pull of every zone towards the base zone ("same family"): one row per parameter of each
/// later zone.
fn zone_pull_rows(
    per_zone: usize,
    zones: usize,
    params: &[f64],
    sigma: Option<f64>,
    out: &mut Vec<PriorRow>,
) {
    let Some(sigma) = sigma.filter(|s| s.is_finite() && *s > 0.0) else {
        return;
    };
    for z in 1..zones {
        for k in 0..per_zone {
            let (a, b) = (z * per_zone + k, k);
            out.push(PriorRow {
                value: (params[a] - params[b]) / sigma,
                entries: vec![(a, 1.0 / sigma), (b, -1.0 / sigma)],
                tag: PriorTag::ZonePull,
            });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// B: the smooth basis
// ---------------------------------------------------------------------------------------------

/// Model B: fourteen log-amplitudes per zone on [`FIT_BASIS_NM`].
///
/// The fitted absorption of a zone is `sum_k exp(theta_k) b_k(lambda)`. The renderer and the GPU
/// carry at most eight bands per material, so [`FitModel::tensors`] does not hand the fourteen
/// bands over: it refits the fitted spectrum onto the seven bands of the body-color basis
/// (`BODY_COLOR_BASIS_NM`) by non-negative least squares on a 5 nm grid from 400 to 700 nm, and
/// the fitter reports the face-up color difference of that refit as a
/// [`WarningKind::ExportRefit`](super::WarningKind::ExportRefit) when it is noticeable.
#[derive(Debug, Clone)]
pub struct SmoothBasisModel {
    zones: usize,
    /// The smoothness factor of the last `(sigma, length)` asked for, shared by the duplicates of
    /// the model: the 14 x 14 inverse and Cholesky are done once, not per normal pass.
    factor: Arc<Mutex<Option<CachedFactor>>>,
}

/// The smoothness factor with the two parameters (as bit patterns) it was computed for.
#[derive(Debug)]
struct CachedFactor {
    key: (u64, u64),
    factor: Option<Arc<Vec<f64>>>,
}

/// The number of bands of the body-color basis, which is what the GPU export carries.
const EXPORT_BANDS: usize = BODY_COLOR_BASIS_NM.len();

impl SmoothBasisModel {
    /// The basis bands per zone.
    pub const BANDS: usize = FIT_BASIS_NM.len();

    /// A model with `zones` zones (at least 1).
    #[must_use]
    pub fn new(zones: usize) -> Self {
        Self {
            zones: zones.max(1),
            factor: Arc::new(Mutex::new(None)),
        }
    }

    /// [`smoothness_factor`] for the two parameters, computed once per distinct pair.
    fn cached_smoothness_factor(&self, sigma_a: f64, ell_nm: f64) -> Option<Arc<Vec<f64>>> {
        let key = (sigma_a.to_bits(), ell_nm.to_bits());
        let mut guard = self.factor.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = guard.as_ref()
            && entry.key == key
        {
            return entry.factor.clone();
        }
        let factor = smoothness_factor(sigma_a, ell_nm).map(Arc::new);
        *guard = Some(CachedFactor {
            key,
            factor: factor.clone(),
        });
        factor
    }

    /// The value of basis band `k` at `lambda_nm` (unit peak). At a whole number of nanometers
    /// from 380 to 780 (the wavelengths of the body-color integral) the value is read from a table
    /// that holds exactly what the formula gives.
    #[must_use]
    pub fn basis(k: usize, lambda_nm: f64) -> f64 {
        basis_row(lambda_nm).map_or_else(|| basis_value(&FIT_BASIS_NM, k, lambda_nm), |row| row[k])
    }
}

impl SpectralModel for SmoothBasisModel {
    fn n_params(&self) -> usize {
        self.zones * Self::BANDS
    }

    fn alpha(&self, zone: usize, lambda_nm: f64, params: &[f64]) -> f64 {
        let block = &params[zone * Self::BANDS..(zone + 1) * Self::BANDS];
        let mut sum = 0.0;
        for (k, theta) in block.iter().enumerate() {
            let term = theta.exp() * Self::basis(k, lambda_nm);
            sum += term;
        }
        sum
    }

    fn dalpha(&self, zone: usize, lambda_nm: f64, params: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        for k in 0..Self::BANDS {
            let at = zone * Self::BANDS + k;
            out[at] = params[at].exp() * Self::basis(k, lambda_nm);
        }
    }
}

impl FitModel for SmoothBasisModel {
    fn as_spectral(&self) -> &dyn SpectralModel {
        self
    }

    fn kind(&self) -> ModelKind {
        ModelKind::SmoothBasis
    }

    fn zone_count(&self) -> usize {
        self.zones
    }

    fn per_zone(&self) -> usize {
        Self::BANDS
    }

    fn param_names(&self) -> Vec<String> {
        let mut names = Vec::with_capacity(self.n_params());
        for z in 0..self.zones {
            for &(centre, _) in &FIT_BASIS_NM {
                names.push(format!("zone {z} band {centre:.0} nm"));
            }
        }
        names
    }

    fn bounds(&self) -> (Vec<f64>, Vec<f64>) {
        (
            vec![BASIS_LOG_MIN; self.n_params()],
            vec![BASIS_LOG_MAX; self.n_params()],
        )
    }

    fn seed(&self, index: usize) -> Vec<f64> {
        // Four flat spectra of different strength, then four tilted ones (red-heavy and
        // blue-heavy absorbers at two strengths). A tilt is a log-linear slope per 40 nm about
        // 540 nm, so it means the same on any basis.
        const LEVELS: [f64; 4] = [0.05, 0.2, 0.01, 0.5];
        const TILTS: [f64; 4] = [0.6, -0.6, 0.3, -0.3];
        // The eight kinds repeat every eight starts; a later round shifts the levels and steepens
        // the tilts so that a start beyond the eighth is a new one (round 0 is unchanged).
        let round = (index / 8) as f64;
        let level_shift = 0.4 * round;
        let tilt_factor = 0.25_f64.mul_add(round, 1.0);
        let mut block = [0.0_f64; Self::BANDS];
        for (k, value) in block.iter_mut().enumerate() {
            *value = if index % 8 < 4 {
                LEVELS[index % 4].ln() + level_shift
            } else {
                SEED_LOG_LEVEL
                    + level_shift
                    + TILTS[index % 4] * tilt_factor * (f64::from(FIT_BASIS_NM[k].0) - 540.0) / 40.0
            };
        }
        let mut out = Vec::with_capacity(self.n_params());
        for _ in 0..self.zones {
            out.extend_from_slice(&block);
        }
        out
    }

    /// The priors of the module notes: per zone, the rows `r_i = sum_{k >= i} L_ki a_k` of the
    /// Gaussian-process smoothness prior on the amplitudes `a = exp(theta)`, the rows
    /// `sqrt(2 a_k / b)` of the exponential magnitude prior (`b = magnitude_scale`), plus the
    /// optional zone pull.
    fn prior_rows(
        &self,
        params: &[f64],
        ctx: &PriorContext<'_>,
        out: &mut Vec<PriorRow>,
    ) -> Result<(), FitError> {
        if !ctx.model_priors {
            return Ok(());
        }
        let n = Self::BANDS;
        // `FitConfig::validate` has checked that the factor exists; a configuration that skipped
        // it fails here instead of running without the smoothness prior.
        let l = self
            .cached_smoothness_factor(ctx.config.smoothness_sigma, ctx.config.smoothness_length_nm)
            .ok_or(FitError::Numerical(
                "the smoothness prior of the smooth basis cannot be built",
            ))?;
        let scale = ctx.config.magnitude_scale;
        for z in 0..self.zones {
            let base = z * n;
            let amplitude: Vec<f64> = (0..n).map(|k| params[base + k].exp()).collect();
            for i in 0..n {
                let mut value = 0.0;
                let mut entries = Vec::with_capacity(n - i);
                for k in i..n {
                    let coefficient = l[k * n + i];
                    let contribution = coefficient * amplitude[k];
                    value += contribution;
                    entries.push((base + k, contribution));
                }
                out.push(PriorRow {
                    value,
                    entries,
                    tag: PriorTag::Smoothness,
                });
            }
            for (k, band_amplitude) in amplitude.iter().enumerate() {
                let value = (2.0 * band_amplitude / scale).sqrt();
                out.push(PriorRow {
                    value,
                    entries: vec![(base + k, 0.5 * value)],
                    tag: PriorTag::Magnitude,
                });
            }
        }
        zone_pull_rows(
            Self::BANDS,
            self.zones,
            params,
            ctx.config.zone_pull_sigma,
            out,
        );
        Ok(())
    }

    fn l1_weights(&self, params: &[f64]) -> Vec<f64> {
        vec![1.0; params.len()]
    }

    /// The fitted spectra on the seven bands of the body-color basis (the most a material can
    /// carry on the GPU): the least-squares refit of [`SmoothBasisModel`]'s notes. A refit
    /// amplitude at the lower bound of the fit (1e-6 per mm) is "no band" and is left out.
    fn tensors(&self, params: &[f64]) -> Vec<AbsorptionTensor> {
        let (theta, _) = project_onto(&BODY_COLOR_BASIS_NM, self.zones, &|zone, lambda| {
            self.alpha(zone, lambda, params)
        });
        (0..self.zones)
            .map(|z| {
                let mut amplitudes = [0.0_f32; EXPORT_BANDS];
                for (k, a) in amplitudes.iter_mut().enumerate() {
                    let t = theta[z * EXPORT_BANDS + k];
                    if t > BASIS_LOG_MIN + 1e-9 {
                        // The band amplitude per mm is small and positive; the export bands
                        // are f32.
                        *a = pleochroma::cast::f64_to_f32(t.exp());
                    }
                }
                AbsorptionTensor::isotropic(body_color_bands(amplitudes))
            })
            .collect()
    }

    fn fd_step(&self) -> f64 {
        1e-3
    }

    fn duplicate(&self) -> Box<dyn FitModel> {
        Box::new(self.clone())
    }

    /// Two starts from a fitted vector:
    ///
    /// * (a) the wavelength-flat component of every zone's absorption removed: the absorption at
    ///   the basis centres minus its minimum over the centres, floored at [`START_FLOOR`];
    /// * (b) one band per zone, centred on the zone's most absorbed camera channel (the one of
    ///   [`CHANNEL_NM`] where the fitted absorption is largest), with a Gaussian profile of the
    ///   basis width and the fitted level there (at least [`START_LEVEL`]).
    fn structured_starts(&self, params: &[f64]) -> Vec<Vec<f64>> {
        let mut flat_removed = params.to_vec();
        let mut single_band = params.to_vec();
        for zone in 0..self.zones {
            let at_centres: Vec<f64> = FIT_BASIS_NM
                .iter()
                .map(|&(centre, _)| self.alpha(zone, f64::from(centre), params))
                .collect();
            let flat = at_centres.iter().copied().fold(f64::INFINITY, f64::min);
            for (k, a) in at_centres.iter().enumerate() {
                flat_removed[zone * Self::BANDS + k] = (a - flat)
                    .max(START_FLOOR)
                    .ln()
                    .clamp(BASIS_LOG_MIN, BASIS_LOG_MAX);
            }
            let mut channel = CHANNEL_NM[0];
            for &candidate in &CHANNEL_NM[1..] {
                if self.alpha(zone, candidate, params) > self.alpha(zone, channel, params) {
                    channel = candidate;
                }
            }
            let level = self.alpha(zone, channel, params).max(START_LEVEL);
            for (k, &(centre, width)) in FIT_BASIS_NM.iter().enumerate() {
                let t = (channel - f64::from(centre)) / f64::from(width);
                single_band[zone * Self::BANDS + k] = (level * (-0.5 * t * t).exp())
                    .max(START_FLOOR)
                    .ln()
                    .clamp(BASIS_LOG_MIN, BASIS_LOG_MAX);
            }
        }
        vec![flat_removed, single_band]
    }

    /// Model B in amplitude space ([`AmplitudeModel`]): the absorption is linear in the
    /// amplitudes, so the data term (a sum of `exp(-tau)` with `tau` linear in them) is close to
    /// quadratic there, and "zero absorption" is a point of the box instead of `-13.8` in a
    /// logarithm.
    fn search_space(&self) -> Option<Box<dyn FitModel>> {
        Some(Box::new(AmplitudeModel { zones: self.zones }))
    }

    fn to_search_space(&self, params: &[f64]) -> Vec<f64> {
        params.iter().map(|theta| theta.exp()).collect()
    }

    fn search_to_model_params(&self, search: &[f64]) -> Vec<f64> {
        search
            .iter()
            .map(|a| a.max(0.0).ln().clamp(BASIS_LOG_MIN, BASIS_LOG_MAX))
            .collect()
    }
}

/// The smallest amplitude of a structured start, per mm.
const START_FLOOR: f64 = 1e-4;
/// The smallest level of the single-band start, per mm.
const START_LEVEL: f64 = 0.02;
/// Representative wavelengths of the red, green and blue camera channels, nm.
const CHANNEL_NM: [f64; 3] = [610.0, 540.0, 460.0];

impl SmoothBasisModel {
    /// The log-amplitudes of the fit basis ([`FIT_BASIS_NM`]) that best represent the absorption
    /// `alpha(zone, lambda)` (per mm) in the least-squares sense on a 5 nm grid from 400 to
    /// 700 nm, and the largest absolute misfit on that grid (per mm). The truth of a synthetic
    /// photo is not exactly in the basis, so the priors "at the truth" are those of this
    /// projection.
    pub(super) fn project(zones: usize, alpha: &dyn Fn(usize, f64) -> f64) -> (Vec<f64>, f64) {
        project_onto(&FIT_BASIS_NM, zones, alpha)
    }
}

/// The log-amplitudes of `basis` that best represent `alpha(zone, lambda)` per zone, in the
/// least-squares sense on a 5 nm grid from 400 to 700 nm (Levenberg-Marquardt on the logarithms
/// from the absorption at the band centres), and the largest absolute misfit on that grid.
/// `theta` is zone-major with `basis.len()` entries per zone.
fn project_onto(
    basis: &[(f32, f32)],
    zones: usize,
    alpha: &dyn Fn(usize, f64) -> f64,
) -> (Vec<f64>, f64) {
    let grid: Vec<f64> = (0..=60)
        .map(|i| {
            let step = 5.0 * f64::from(i);
            400.0 + step
        })
        .collect();
    let bands = basis.len();
    // The basis on the grid, once: `table[i * bands + k]`.
    let table: Vec<f64> = grid
        .iter()
        .flat_map(|&l| (0..bands).map(move |k| basis_value(basis, k, l)))
        .collect();
    let mut out = Vec::with_capacity(zones * bands);
    let mut worst = 0.0_f64;
    for zone in 0..zones {
        let target: Vec<f64> = grid.iter().map(|&l| alpha(zone, l)).collect();
        let model_at = |theta: &[f64]| -> Vec<f64> {
            (0..grid.len())
                .map(|i| {
                    (0..bands)
                        .map(|k| theta[k].exp() * table[i * bands + k])
                        .sum::<f64>()
                })
                .collect()
        };
        let sse = |theta: &[f64]| -> f64 {
            model_at(theta)
                .iter()
                .zip(&target)
                .map(|(m, t)| (m - t) * (m - t))
                .sum()
        };
        let mut theta: Vec<f64> = basis
            .iter()
            .map(|&(c, _)| {
                alpha(zone, f64::from(c))
                    .max(START_FLOOR)
                    .ln()
                    .clamp(BASIS_LOG_MIN, BASIS_LOG_MAX)
            })
            .collect();
        let mut cost = sse(&theta);
        let mut mu = 1e-3_f64;
        for _ in 0..80 {
            let predicted = model_at(&theta);
            let mut jtj = vec![0.0; bands * bands];
            let mut jtr = vec![0.0; bands];
            for i in 0..grid.len() {
                let r = predicted[i] - target[i];
                let row: Vec<f64> = (0..bands)
                    .map(|k| theta[k].exp() * table[i * bands + k])
                    .collect();
                for a in 0..bands {
                    let residual_term = row[a] * r;
                    jtr[a] += residual_term;
                    for b in 0..bands {
                        let normal_term = row[a] * row[b];
                        jtj[a * bands + b] += normal_term;
                    }
                }
            }
            let mut accepted = false;
            for _ in 0..12 {
                let mut a = jtj.clone();
                for d in 0..bands {
                    let damping = mu * jtj[d * bands + d].max(1e-12);
                    a[d * bands + d] += damping + 1e-12;
                }
                let rhs: Vec<f64> = jtr.iter().map(|v| -v).collect();
                if let Some(delta) = solve_spd(&a, bands, &rhs) {
                    let trial: Vec<f64> = theta
                        .iter()
                        .zip(&delta)
                        .map(|(t, d)| (t + d).clamp(BASIS_LOG_MIN, BASIS_LOG_MAX))
                        .collect();
                    let trial_cost = sse(&trial);
                    if trial_cost <= cost {
                        theta = trial;
                        cost = trial_cost;
                        mu = (mu / 3.0).max(1e-9);
                        accepted = true;
                        break;
                    }
                }
                mu *= 4.0;
            }
            if !accepted {
                break;
            }
        }
        let fitted = model_at(&theta);
        for (m, t) in fitted.iter().zip(&target) {
            worst = worst.max((m - t).abs());
        }
        out.extend_from_slice(&theta);
    }
    (out, worst)
}
