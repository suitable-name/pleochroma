//! CPU-only fluorescence: emitter data and the in-medium fluorescence vertex sampling.
//!
//! # Model
//!
//! A [`FluorescentEmitter`] is one chromophore's glow: the absorption bands that
//! populate it (`excitation`, the chromophore's own `alpha_c(lambda)`), its emission
//! lines, and its effective quantum yield `Phi`. A [`Fluorescence`] is the set of
//! emitters of one material, and travels **beside** the `GemMaterial` (never inside it):
//! an empty `Fluorescence` is "no fluorescence" and leaves every render bit-identical.
//!
//! The renderer works backward from the camera at the visible wavelength `lambda_em`.
//! The emission term of the radiative-transfer equation is
//!
//! ```text
//! L_em(lambda_em) = Int dt T(t) * Sum_c Phi_c f_c(lambda_em) Int_{300}^{lambda_em} alpha_c(l) (l / lambda_em) L_in(l) dl
//! ```
//!
//! (isotropic emission; `f_c` normalised to `Int f_c = 1`; the `l / lambda_em` factor is
//! the photon-energy ratio, so the Stokes shift loses its energy to heat and no more).
//! It is estimated by sampling a vertex: the pseudo-extinction
//! `mu_f(lambda_em) = Sum_c Phi_c f_c(lambda_em) A_c(lambda_em)` with
//! `A_c(lambda_em) = Int_{300}^{lambda_em} alpha_c` gives the rate of a vertex along the
//! path, the emitter is chosen proportional to `Phi_c f_c A_c`, the excitation wavelength
//! `lambda_ex` proportional to `alpha_c` on `[300, lambda_em)`, and the path then
//! continues at `lambda_ex` in a new, isotropic direction, weighted by
//! `lambda_ex / lambda_em`. See `optics::raytracer::transport` for the loop around it.
//!
//! The lazy per-emitter CDF stores the integrated band mass at 1 nm boundaries.
//! Partial cells and conditional draws use the same wavelength integral, including when
//! the Stokes limit truncates a cell. The proposal therefore cancels the excitation spectrum
//! in the vertex weight, leaving the photon-energy ratio.
//!
//! # Camera wavelength sampling
//!
//! A uniform `lambda_em` over 380-780 nm would almost never land on a 2 nm emission line
//! (ruby's R line is 0.5 % of the range), so a fluorescent scene draws `lambda_em` from a
//! 50/50 mixture of the uniform density and one proportional to `mu_f(lambda)`, and
//! multiplies the sample by `1 / (400 p(lambda))` ([`Fluorescence::camera_wavelength`]).
//! The mixture keeps a uniform part, so every wavelength stays reachable and the image
//! converges unbiased; it only spends more paths where the glow is.
//!
//! # Limits (documented, deliberate)
//!
//! - Emission lines narrower than [`MIN_EMISSION_FWHM_NM`] (1 nm) are widened to 1 nm,
//!   so the line is resolvable by the 1 nm spectral sampling; the line's total area
//!   (its weight) is unchanged.
//! - `lambda_ex < lambda_em` only (Stokes shift), at most one vertex per path, no delayed
//!   emission.

use crate::{
    cast::{f32_to_usize, f64_to_f32},
    optics::absorption::AbsorptionBand,
};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

mod excitation;

use excitation::Excitation;

/// Shortest wavelength an excitation can have: the lower end of the table and of every
/// spectral quantity a fluorescence path evaluates (D65 table, dispersion clamp).
pub const EXCITATION_MIN_NM: f32 = 300.0;
/// Longest wavelength a fluorescence path carries (the camera range's upper edge).
pub const EMISSION_MAX_NM: f32 = 780.0;
/// Emission lines are widened to at least this FWHM (nm) for sampling.
pub const MIN_EMISSION_FWHM_NM: f32 = 1.0;
/// Most emitters a valid [`Fluorescence`] has (see [`Fluorescence::validate`]).
pub const MAX_EMITTERS: usize = 16;
/// Most excitation bands, and most emission bands, one emitter has.
pub const MAX_BANDS: usize = 8;

/// `2 sqrt(2 ln 2)`: FWHM = this * sigma for a Gaussian.
const FWHM_TO_SIGMA: f32 = 2.354_82;
/// Number of 1 nm bins of the excitation table, `[300, 780]`: the span
/// `EMISSION_MAX_NM - EXCITATION_MIN_NM`, written out because a `const` cannot call the
/// cast helper (a unit test pins the two together).
const BINS: usize = 480;

/// `x` floored to a table bin index; a negative value or `NaN` gives 0 and a huge value
/// saturates (callers clamp it into the table with `.min(..)`).
fn floor_to_bin(x: f32) -> usize {
    f32_to_usize(x.floor())
}

/// One Gaussian emission line or band.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EmissionBand {
    /// Centre wavelength, nm.
    pub centre_nm: f32,
    /// Full width at half maximum, nm (widened to [`MIN_EMISSION_FWHM_NM`] for sampling).
    pub fwhm_nm: f32,
    /// Relative weight (area share) of this band in its emitter's emission spectrum;
    /// the emitter normalises the weights to `Int f = 1`.
    pub weight: f32,
}

impl EmissionBand {
    /// Builds a band.
    #[must_use]
    pub const fn new(centre_nm: f32, fwhm_nm: f32, weight: f32) -> Self {
        Self {
            centre_nm,
            fwhm_nm,
            weight,
        }
    }
}

/// One fluorescent chromophore: what excites it, what it emits and how efficiently.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FluorescentEmitter {
    /// The chromophore's own absorption bands `alpha_c(lambda)` (per mm, the same unit
    /// as the material's absorption), scaled by its effective concentration: "what
    /// absorbs is what glows".
    pub excitation: Vec<AbsorptionBand>,
    /// Emission lines and bands, `f_c(lambda)`; the weights are normalised so that
    /// `Int f_c dlambda = 1`.
    pub emission: Vec<EmissionBand>,
    /// Effective quantum yield `Phi_eff` after quenching, `0..=1`.
    pub quantum_yield: f32,
}

impl FluorescentEmitter {
    /// Total excitation absorption `alpha_c(lambda_nm)` (analytic, per mm; negative band
    /// peaks are floored at zero).
    #[must_use]
    pub fn excitation_absorption(&self, lambda_nm: f32) -> f32 {
        self.excitation
            .iter()
            .map(|b| b.evaluate(lambda_nm))
            .sum::<f32>()
            .max(0.0)
    }

    /// The normalised emission spectrum `f_c(lambda_nm)` in 1/nm (analytic;
    /// lines narrower than [`MIN_EMISSION_FWHM_NM`] widened).
    #[must_use]
    pub fn emission_density(&self, lambda_nm: f32) -> f32 {
        self.emission_density_fn()(lambda_nm)
    }

    /// The emission spectrum as a function of wavelength, its lines built once.
    ///
    /// Gives the same bits as [`Self::emission_density`], which rebuilds the lines on each
    /// call; use this when evaluating many wavelengths.
    pub fn emission_density_fn(&self) -> impl Fn(f32) -> f32 + '_ {
        let lines = EmitterTable::lines(&self.emission);
        move |lambda_nm| lines.iter().map(|l| l.eval(lambda_nm)).sum()
    }
}

/// One normalised Gaussian line of an emission spectrum.
#[derive(Debug, Clone, Copy)]
struct Line {
    centre_nm: f32,
    inv_sigma: f32,
    /// `weight / (sigma sqrt(2 pi))`: the density at the centre, in 1/nm.
    amplitude: f32,
}

impl Line {
    fn eval(self, lambda_nm: f32) -> f32 {
        let z = (lambda_nm - self.centre_nm) * self.inv_sigma;
        self.amplitude * (-0.5 * z * z).exp()
    }
}

/// An emitter's precomputed sampling data.
#[derive(Debug, Clone)]
struct EmitterTable {
    quantum_yield: f32,
    lines: Vec<Line>,
    excitation: Excitation,
}

impl EmitterTable {
    /// The normalised, widened emission lines of `emission`.
    fn lines(emission: &[EmissionBand]) -> Vec<Line> {
        let total: f32 = emission
            .iter()
            .map(|b| b.weight.max(0.0))
            .filter(|w| w.is_finite())
            .sum();
        if total <= 0.0 {
            return Vec::new();
        }
        emission
            .iter()
            .filter(|b| b.weight > 0.0 && b.weight.is_finite())
            .map(|b| {
                let sigma = b.fwhm_nm.max(MIN_EMISSION_FWHM_NM) / FWHM_TO_SIGMA;
                Line {
                    centre_nm: b.centre_nm,
                    inv_sigma: 1.0 / sigma,
                    amplitude: (b.weight / total) / (sigma * (2.0 * std::f32::consts::PI).sqrt()),
                }
            })
            .collect()
    }

    fn build(emitter: &FluorescentEmitter) -> Self {
        Self {
            quantum_yield: emitter.quantum_yield.clamp(0.0, 1.0),
            lines: Self::lines(&emitter.emission),
            excitation: Excitation::new(&emitter.excitation),
        }
    }

    /// `Phi f_c(lambda)`.
    fn yield_density(&self, lambda_nm: f32) -> f32 {
        self.quantum_yield * self.lines.iter().map(|l| l.eval(lambda_nm)).sum::<f32>()
    }

    /// `A_c(lambda) = Int_{300}^{lambda} alpha_c`.
    fn excitation_area(&self, lambda_nm: f32) -> f64 {
        self.excitation.area(lambda_nm)
    }
}

/// Everything a trace needs, per emitter, built once.
#[derive(Debug)]
struct Tables {
    emitters: Vec<EmitterTable>,
    /// The guide density for the camera wavelength: the cumulative distribution of
    /// `mu_f(lambda)` over the 1 nm bins of `[380, 780]` (401 nodes, `0 ..= 1`), empty when
    /// no emitter can fire anywhere in the visible range.
    guide_cdf: Vec<f32>,
}

/// Camera wavelengths span the visible range.
const CAMERA_MIN_NM: f32 = 380.0;
const CAMERA_SPAN_NM: f32 = 400.0;

/// Why a [`Fluorescence`] is refused by [`Fluorescence::validate`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[non_exhaustive]
pub enum FluorescenceError {
    /// More than [`MAX_EMITTERS`] emitters.
    TooManyEmitters {
        /// The number of emitters found.
        count: usize,
    },
    /// An emitter's quantum yield is not a finite number in `[0, 1]`.
    QuantumYieldOutOfRange {
        /// Index of the emitter.
        emitter: usize,
        /// The offending quantum yield.
        value: f32,
    },
    /// An emitter has more than [`MAX_BANDS`] excitation or emission bands.
    TooManyBands {
        /// Index of the emitter.
        emitter: usize,
    },
    /// An excitation band has a non-finite value, a width not above 0, or a negative peak.
    InvalidExcitationBand {
        /// Index of the emitter.
        emitter: usize,
        /// The offending band.
        band: AbsorptionBand,
    },
    /// An emission band has a non-finite value, a width not above 0, or a negative weight.
    InvalidEmissionBand {
        /// Index of the emitter.
        emitter: usize,
        /// The offending band.
        band: EmissionBand,
    },
}

impl std::fmt::Display for FluorescenceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyEmitters { count } => {
                write!(f, "fluorescence has {count} emitters (max {MAX_EMITTERS})")
            }
            Self::QuantumYieldOutOfRange { emitter, value } => write!(
                f,
                "fluorescence emitter {emitter}: quantum_yield {value} outside [0, 1]"
            ),
            Self::TooManyBands { emitter } => write!(
                f,
                "fluorescence emitter {emitter}: more than {MAX_BANDS} excitation or emission bands"
            ),
            Self::InvalidExcitationBand { emitter, band } => write!(
                f,
                "fluorescence emitter {emitter}: invalid excitation band {band:?}"
            ),
            Self::InvalidEmissionBand { emitter, band } => write!(
                f,
                "fluorescence emitter {emitter}: invalid emission band {band:?}"
            ),
        }
    }
}

impl std::error::Error for FluorescenceError {}

/// The wire form of [`Fluorescence`]: the emitters, nothing else (the cache is rebuilt).
#[derive(Serialize, Deserialize)]
struct FluorescenceWire {
    emitters: Vec<FluorescentEmitter>,
}

/// The fluorescent emitters of one material. Empty means "not fluorescent": every
/// trace with an empty `Fluorescence` is bit-identical to one without the feature.
///
/// Immutable after construction ([`Self::new`]), because it caches the sampling tables
/// the first trace builds. Serialises as `{ emitters }`.
#[derive(Serialize, Deserialize)]
#[serde(from = "FluorescenceWire", into = "FluorescenceWire")]
pub struct Fluorescence {
    emitters: Vec<FluorescentEmitter>,
    tables: OnceLock<Tables>,
}

impl Fluorescence {
    /// A `Fluorescence` of `emitters`.
    #[must_use]
    pub const fn new(emitters: Vec<FluorescentEmitter>) -> Self {
        Self {
            emitters,
            tables: OnceLock::new(),
        }
    }

    /// The shared empty `Fluorescence`, for call sites that have none.
    #[must_use]
    pub fn none() -> &'static Self {
        static NONE: Fluorescence = Fluorescence::new(Vec::new());
        &NONE
    }

    /// The emitters.
    #[must_use]
    pub fn emitters(&self) -> &[FluorescentEmitter] {
        &self.emitters
    }

    /// `true` for "no fluorescence": no emitters at all. (An emitter with `Phi = 0` still
    /// counts: the scene then traces single-wavelength paths with a zero vertex rate.)
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.emitters.is_empty()
    }

    /// Checks the limits the net layer enforces: at most [`MAX_EMITTERS`] emitters of at
    /// most [`MAX_BANDS`] excitation and [`MAX_BANDS`] emission bands each, every value
    /// finite, `Phi` in `[0, 1]`, widths positive, peaks and weights non-negative.
    ///
    /// # Errors
    ///
    /// The first violation, as a [`FluorescenceError`].
    pub fn validate(&self) -> Result<(), FluorescenceError> {
        if self.emitters.len() > MAX_EMITTERS {
            return Err(FluorescenceError::TooManyEmitters {
                count: self.emitters.len(),
            });
        }
        for (i, e) in self.emitters.iter().enumerate() {
            if !(e.quantum_yield.is_finite() && (0.0..=1.0).contains(&e.quantum_yield)) {
                return Err(FluorescenceError::QuantumYieldOutOfRange {
                    emitter: i,
                    value: e.quantum_yield,
                });
            }
            if e.excitation.len() > MAX_BANDS || e.emission.len() > MAX_BANDS {
                return Err(FluorescenceError::TooManyBands { emitter: i });
            }
            for b in &e.excitation {
                let ok = [b.center_nm, b.width_nm, b.peak]
                    .iter()
                    .all(|v| v.is_finite())
                    && b.width_nm > 0.0
                    && b.peak >= 0.0
                    && b.center_nm > 0.0;
                if !ok {
                    return Err(FluorescenceError::InvalidExcitationBand {
                        emitter: i,
                        band: *b,
                    });
                }
            }
            for b in &e.emission {
                let ok = [b.centre_nm, b.fwhm_nm, b.weight]
                    .iter()
                    .all(|v| v.is_finite())
                    && b.fwhm_nm > 0.0
                    && b.weight >= 0.0
                    && b.centre_nm > 0.0;
                if !ok {
                    return Err(FluorescenceError::InvalidEmissionBand {
                        emitter: i,
                        band: *b,
                    });
                }
            }
        }
        Ok(())
    }

    fn tables(&self) -> &Tables {
        self.tables.get_or_init(|| {
            let emitters: Vec<EmitterTable> =
                self.emitters.iter().map(EmitterTable::build).collect();
            let mu = |i: usize| -> f64 {
                let lambda = CAMERA_MIN_NM + i as f32;
                emitters
                    .iter()
                    .map(|t| f64::from(t.yield_density(lambda)) * t.excitation_area(lambda))
                    .sum()
            };
            let bins = floor_to_bin(CAMERA_SPAN_NM);
            let mut cdf = Vec::with_capacity(bins + 1);
            cdf.push(0.0f64);
            let mut prev = mu(0);
            for i in 1..=bins {
                let next = mu(i);
                let last = cdf[i - 1];
                cdf.push(0.5f64.mul_add(prev + next, last));
                prev = next;
            }
            let total = cdf[bins];
            // f32 is the table precision; the normalised CDF is within 0..=1.
            let guide_cdf = if total > 0.0 && total.is_finite() {
                cdf.iter().map(|&c| f64_to_f32(c / total)).collect()
            } else {
                Vec::new()
            };
            Tables {
                emitters,
                guide_cdf,
            }
        })
    }

    /// Draws the camera wavelength `lambda_em` of a path from `hero_rand` in `[0, 1)`, and
    /// the weight `1 / (400 p(lambda_em))` the path's result must be multiplied by.
    ///
    /// `p` is the 50/50 mixture of the uniform density over 380-780 nm and the density
    /// proportional to the pseudo-extinction `mu_f` (module doc, "Camera wavelength
    /// sampling"); with no emitter able to fire it is uniform and the weight is exactly 1.
    #[must_use]
    pub fn camera_wavelength(&self, hero_rand: f32) -> (f32, f32) {
        let cdf = &self.tables().guide_cdf;
        let h = hero_rand.clamp(0.0, 1.0);
        if cdf.is_empty() {
            return (h.mul_add(CAMERA_SPAN_NM, CAMERA_MIN_NM), 1.0);
        }
        let lambda = if h < 0.5 {
            (2.0 * h).mul_add(CAMERA_SPAN_NM, CAMERA_MIN_NM)
        } else {
            let u = 2.0 * (h - 0.5);
            let bins = cdf.len() - 1;
            let i = cdf
                .partition_point(|&c| c <= u)
                .saturating_sub(1)
                .min(bins - 1);
            let span = cdf[i + 1] - cdf[i];
            let frac = if span > 0.0 {
                ((u - cdf[i]) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            CAMERA_MIN_NM + i as f32 + frac
        };
        let p = 0.5f32.mul_add(self.guide_density(lambda), 0.5 / CAMERA_SPAN_NM);
        (lambda, 1.0 / (CAMERA_SPAN_NM * p))
    }

    /// The guide density (per nm, integrating to 1 over 380-780 nm; 0 when no emitter can
    /// fire) at `lambda_nm`.
    fn guide_density(&self, lambda_nm: f32) -> f32 {
        let cdf = &self.tables().guide_cdf;
        if cdf.is_empty() {
            return 0.0;
        }
        let bins = cdf.len() - 1;
        let i = floor_to_bin((lambda_nm - CAMERA_MIN_NM).max(0.0)).min(bins - 1);
        cdf[i + 1] - cdf[i]
    }

    /// The fluorescence pseudo-extinction `mu_f(lambda_em) = Sum_c Phi_c f_c(lambda_em)
    /// A_c(lambda_em)` in 1/mm (the same unit as the material's absorption): the rate of
    /// a fluorescence vertex along a path at the camera wavelength `lambda_em`.
    #[must_use]
    pub fn pseudo_extinction(&self, lambda_em: f32) -> f32 {
        f64_to_f32(
            self.tables()
                .emitters
                .iter()
                .map(|t| f64::from(t.yield_density(lambda_em)) * t.excitation_area(lambda_em))
                .sum(),
        )
    }

    /// Picks the emitter (proportional to `Phi_c f_c A_c`, from `u_emitter`) and its
    /// excitation wavelength `lambda_ex` in `[300, lambda_em)` (proportional to
    /// `alpha_c`, from `u_lambda`). `None` when `mu_f(lambda_em)` is zero.
    #[must_use]
    pub fn sample_excitation(&self, lambda_em: f32, u_emitter: f32, u_lambda: f32) -> Option<f32> {
        let tables = self.tables();
        let weight =
            |t: &EmitterTable| f64::from(t.yield_density(lambda_em)) * t.excitation_area(lambda_em);
        let total: f64 = tables.emitters.iter().map(weight).sum();
        if total <= 0.0 || !total.is_finite() {
            return None;
        }
        let mut target = f64::from(u_emitter.clamp(0.0, 1.0)) * total;
        let mut chosen = None;
        for t in &tables.emitters {
            let w = weight(t);
            if w <= 0.0 {
                continue;
            }
            chosen = Some(t);
            if target < w {
                break;
            }
            target -= w;
        }
        chosen.map(|t| t.excitation.sample(lambda_em, u_lambda))
    }
}

impl Default for Fluorescence {
    fn default() -> Self {
        Self::new(Vec::new())
    }
}

impl Clone for Fluorescence {
    fn clone(&self) -> Self {
        Self::new(self.emitters.clone())
    }
}

impl PartialEq for Fluorescence {
    fn eq(&self, other: &Self) -> bool {
        self.emitters == other.emitters
    }
}

impl std::fmt::Debug for Fluorescence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The sampling-table cache is derived data and deliberately left out.
        f.debug_struct("Fluorescence")
            .field("emitters", &self.emitters)
            .finish_non_exhaustive()
    }
}

impl From<FluorescenceWire> for Fluorescence {
    fn from(wire: FluorescenceWire) -> Self {
        Self::new(wire.emitters)
    }
}

impl From<Fluorescence> for FluorescenceWire {
    fn from(fluorescence: Fluorescence) -> Self {
        Self {
            emitters: fluorescence.emitters,
        }
    }
}

/// A fluorescence vertex the transport decided to take.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FluorescenceVertex {
    /// Excitation wavelength the path continues at, nm.
    pub lambda_ex: f32,
    /// Photon-energy ratio `lambda_ex / lambda_em` (`< 1`): the path weight factor that
    /// conserves energy across the Stokes shift.
    pub energy_ratio: f32,
}

/// Samples the emitter and excitation wavelength of a vertex at camera wavelength
/// `lambda_em` and returns it with the energy ratio. `None` if no emitter can fire at
/// `lambda_em`.
pub(crate) fn sample_vertex(
    fluorescence: &Fluorescence,
    lambda_em: f32,
    u_emitter: f32,
    u_lambda: f32,
) -> Option<FluorescenceVertex> {
    let excitation_nm = fluorescence.sample_excitation(lambda_em, u_emitter, u_lambda)?;
    Some(FluorescenceVertex {
        lambda_ex: excitation_nm,
        energy_ratio: excitation_nm / lambda_em,
    })
}

#[cfg(test)]
mod tests;
