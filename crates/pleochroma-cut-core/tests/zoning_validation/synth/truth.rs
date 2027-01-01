//! The color cases of the zoning validation, their ground truth and its projection onto the fit
//! basis.

use std::f64::consts::FRAC_PI_2;

use glam::DVec3;
use pleochroma::{
    color::body_color::{Illuminant, body_color, delta_e_2000},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
    },
};
use pleochroma_cut_core::rough_plan::colour_fit::solve::{
    ColourFit, FIT_BASIS_NM, SmoothBasisModel,
};

use super::{SIZES_MM, face_up_path_mm, illuminants};

// ---------------------------------------------------------------------------------------------
// Color cases and their ground truth
// ---------------------------------------------------------------------------------------------

/// The five color cases (plus [`Self::Banded`] for the benchmark).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColourCase {
    UniformPale,
    UniformSaturated,
    /// Base plus the half space `x >= offset`.
    Bicolour,
    /// A trigonal prism core (axis Z, apothem 2 mm) in a differently colored rim.
    WatermelonPrism,
    /// A 90 degree wedge about Z.
    Sector,
    /// The bicolor base with 700 cm^-1 lines (sigma 9 to 12 nm), narrower than anything the
    /// fit basis can represent: a model-class case, not part of [`Self::ALL`]. Its criterion is
    /// the projection of the truth onto the basis plus the RAW limit (see `recovery.rs`).
    NarrowLineBicolour,
    /// Base, half space, prism core and sector: three shaped zones (the benchmark).
    Banded,
}

impl ColourCase {
    /// The five cases, in order.
    pub const ALL: [Self; 5] = [
        Self::UniformPale,
        Self::UniformSaturated,
        Self::Bicolour,
        Self::WatermelonPrism,
        Self::Sector,
    ];

    /// A label for messages.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::UniformPale => "uniform pale",
            Self::UniformSaturated => "uniform saturated",
            Self::Bicolour => "bicolor",
            Self::WatermelonPrism => "watermelon prism",
            Self::Sector => "sector",
            Self::NarrowLineBicolour => "bicolor with 700 cm^-1 lines",
            Self::Banded => "banded (4 zones)",
        }
    }
}

/// The FWHM, in cm^-1, of the color-bearing bands of the truths: 2200 cm^-1 is a wavelength
/// sigma of 27 nm at 540 nm and 36 nm at 625 nm, inside the 25 to 50 nm of the crystal-field
/// absorptions of Cr3+, V3+, Fe2+/Ti4+ and Mn3+ (FWHM 2000 to 4000 cm^-1).
pub const PHYSICAL_FWHM_CM: f32 = 2200.0;
/// The FWHM, in cm^-1, of the lines of the narrow-line bicolor case (sigma 9 to 12 nm).
pub const NARROW_LINE_FWHM_CM: f32 = 700.0;

/// The three-band red/orange/green absorption of the bicolor base, scaled by `scale`, with
/// bands of `fwhm_cm` (cm^-1): peaks 0.04, 0.03 and 0.024 per mm at 580, 625 and 540 nm.
#[must_use]
pub fn three_band_zone(scale: f32, fwhm_cm: f32) -> ZoneAbsorption {
    band_zone(&[
        (580.0, fwhm_cm, 0.04 * scale),
        (625.0, fwhm_cm, 0.03 * scale),
        (540.0, fwhm_cm, 0.024 * scale),
    ])
}

/// A zone absorption from `(centre nm, FWHM cm^-1, peak per mm)` Gaussian energy bands
/// ([`AbsorptionBand::energy`]).
#[must_use]
pub fn band_zone(bands: &[(f32, f32, f32)]) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(
        bands
            .iter()
            .map(|&(centre, width, peak)| AbsorptionBand::energy(centre, width, peak))
            .collect(),
    ))
}

/// A wavelength-independent absorption of `per_mm` (a very wide band: flat to 0.1 percent over
/// 380 to 780 nm); `0` gives a clear zone.
#[must_use]
pub fn neutral_zone(per_mm: f32) -> ZoneAbsorption {
    if per_mm <= 0.0 {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(Vec::new()))
    } else {
        // Wavelength sigma in nm, centered on the furnace interval. The
        // energy-band constructor instead takes a FWHM in inverse cm.
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            580.0, 5000.0, per_mm,
        )]))
    }
}

/// The trigonal prism core of the watermelon case: axis Z through the origin, apothem 2 mm.
#[must_use]
pub const fn watermelon_prism() -> ZoneShape {
    ZoneShape::CoaxialPrism {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        n_sides: 3,
        r_in: 0.0,
        r_out: WATERMELON_APOTHEM_MM,
        phase: 0.0,
    }
}

/// The apothem of [`watermelon_prism`], mm.
pub const WATERMELON_APOTHEM_MM: f64 = 2.0;

/// The 90 degree wedge about Z of the sector case.
#[must_use]
pub const fn sector_wedge() -> ZoneShape {
    ZoneShape::Sector {
        axis_point: DVec3::ZERO,
        axis_dir: DVec3::Z,
        angle_from: 0.0,
        angle_to: FRAC_PI_2,
    }
}

/// The true absorption and zone geometry of a scene (mesh frame, mm, identity frame).
#[derive(Debug, Clone)]
pub struct Truth {
    pub case: Option<ColourCase>,
    /// The zone geometry with the spectra; `None` for a uniform stone.
    pub geometry: Option<ZonedAbsorption>,
    /// The spectrum of a uniform stone (zone 0).
    pub uniform: Option<ZoneAbsorption>,
}

impl Truth {
    /// The ground truth of `case`; `offset_mm` is the position of the bicolor boundary.
    #[must_use]
    pub fn new(case: ColourCase, offset_mm: f64) -> Self {
        let zoned = |base: ZoneAbsorption, zones: Vec<Zone>| {
            let mut z = ZonedAbsorption::new(base);
            z.zones = zones;
            Some(z)
        };
        let half_space = |absorption: ZoneAbsorption| Zone {
            shape: ZoneShape::HalfSpace {
                normal: DVec3::X,
                offset: offset_mm,
            },
            absorption,
        };
        let (geometry, uniform) = match case {
            ColourCase::UniformPale => (
                None,
                Some(band_zone(&[(545.0, 2600.0, 0.02), (390.0, 3500.0, 0.016)])),
            ),
            ColourCase::UniformSaturated => (
                None,
                Some(band_zone(&[(545.0, 2600.0, 0.2), (390.0, 3500.0, 0.16)])),
            ),
            ColourCase::Bicolour | ColourCase::NarrowLineBicolour => {
                let fwhm = if case == ColourCase::NarrowLineBicolour {
                    NARROW_LINE_FWHM_CM
                } else {
                    PHYSICAL_FWHM_CM
                };
                (
                    zoned(
                        three_band_zone(1.0, fwhm),
                        vec![half_space(band_zone(&[
                            (545.0, 2600.0, 0.2),
                            (390.0, 3500.0, 0.16),
                        ]))],
                    ),
                    None,
                )
            }
            ColourCase::WatermelonPrism => (
                zoned(
                    band_zone(&[(545.0, 2600.0, 0.1), (390.0, 3500.0, 0.08)]),
                    vec![Zone {
                        shape: watermelon_prism(),
                        absorption: three_band_zone(2.0, PHYSICAL_FWHM_CM),
                    }],
                ),
                None,
            ),
            ColourCase::Sector => (
                zoned(
                    band_zone(&[(545.0, 2600.0, 0.04), (390.0, 3500.0, 0.032)]),
                    vec![Zone {
                        shape: sector_wedge(),
                        absorption: three_band_zone(1.5, PHYSICAL_FWHM_CM),
                    }],
                ),
                None,
            ),
            ColourCase::Banded => (
                zoned(
                    band_zone(&[(545.0, 2600.0, 0.04), (390.0, 3500.0, 0.032)]),
                    vec![
                        half_space(band_zone(&[(545.0, 2600.0, 0.2), (390.0, 3500.0, 0.16)])),
                        Zone {
                            shape: watermelon_prism(),
                            absorption: three_band_zone(2.0, PHYSICAL_FWHM_CM),
                        },
                        Zone {
                            shape: sector_wedge(),
                            absorption: three_band_zone(1.0, PHYSICAL_FWHM_CM),
                        },
                    ],
                ),
                None,
            ),
        };
        Self {
            case: Some(case),
            geometry,
            uniform,
        }
    }

    /// The same truth for a stone `factor` times as large: every length of the zone geometry
    /// (offsets, radii, axis points) is multiplied, the per-millimetre spectra stay.
    ///
    /// The geometry of [`Self::new`] is stated in millimetres for the stone of scale 1 (a mean
    /// radius of 7 mm); a stone of another size needs its zones at the same places of the stone.
    ///
    /// # Panics
    ///
    /// When `factor` is not finite and positive.
    #[must_use]
    pub fn scaled(&self, factor: f64) -> Self {
        assert!(
            factor.is_finite() && factor > 0.0,
            "a truth scale must be finite and positive, got {factor}"
        );
        Self {
            case: self.case,
            geometry: self.geometry.as_ref().map(|g| g.scaled(factor)),
            uniform: self.uniform.clone(),
        }
    }

    /// A wavelength-independent stone: `base_per_mm` everywhere, or, with `zone_per_mm`, that
    /// value on the half space `x >= offset_mm`. For the cross-check against the main tracer.
    #[must_use]
    pub fn neutral(base_per_mm: f32, zone_per_mm: Option<f32>, offset_mm: f64) -> Self {
        Self::single_band(base_per_mm, zone_per_mm, offset_mm, neutral_zone)
    }

    /// The original peaked spectrum, 5000 inverse cm FWHM at 550 nm.
    /// This also exercises the energy-band transport of the two tracers.
    #[must_use]
    pub fn energy_band(base_per_mm: f32, zone_per_mm: Option<f32>, offset_mm: f64) -> Self {
        Self::single_band(base_per_mm, zone_per_mm, offset_mm, |peak| {
            band_zone(&[(550.0, 5000.0, peak)])
        })
    }

    fn single_band(
        base_per_mm: f32,
        zone_per_mm: Option<f32>,
        offset_mm: f64,
        spectrum: fn(f32) -> ZoneAbsorption,
    ) -> Self {
        zone_per_mm.map_or_else(
            || Self {
                case: None,
                geometry: None,
                uniform: Some(spectrum(base_per_mm)),
            },
            |zone| {
                let mut z = ZonedAbsorption::new(spectrum(base_per_mm));
                z.zones.push(Zone {
                    shape: ZoneShape::HalfSpace {
                        normal: DVec3::X,
                        offset: offset_mm,
                    },
                    absorption: spectrum(zone),
                });
                Self {
                    case: None,
                    geometry: Some(z),
                    uniform: None,
                }
            },
        )
    }

    /// The number of zones, the base included.
    #[must_use]
    pub fn zone_count(&self) -> usize {
        self.geometry.as_ref().map_or(1, |g| 1 + g.zones.len())
    }

    /// The absorption of `zone` (0 is the base).
    ///
    /// # Panics
    ///
    /// For a zone that does not exist.
    #[must_use]
    pub fn zone(&self, zone: usize) -> &ZoneAbsorption {
        self.geometry.as_ref().map_or_else(
            || self.uniform.as_ref().expect("a uniform spectrum"),
            |g| g.zone_absorption(zone).expect("a zone of the truth"),
        )
    }

    /// The absorption coefficient of `zone` at `lambda_nm`, per mm.
    #[must_use]
    pub fn alpha(&self, zone: usize, lambda_nm: f64) -> f64 {
        self.zone(zone).alpha(lambda_nm, None).max(0.0)
    }

    /// The CIELAB color of a stone made of `zone` alone, `size_mm` wide, under `illuminant`:
    /// over the face-up path of a per-millimetre absorption ([`face_up_path_mm`]).
    #[must_use]
    pub fn face_up_lab(&self, zone: usize, size_mm: f64, illuminant: Illuminant) -> [f64; 3] {
        let path = face_up_path_mm(size_mm);
        body_color(|lambda| self.alpha(zone, lambda), path, illuminant).lab
    }
}

/// How far a fit's face-up color is from the truth for one zone, size and illuminant.
#[derive(Debug, Clone, Copy)]
pub struct FaceUpError {
    pub zone: usize,
    pub size_mm: f64,
    pub illuminant: Illuminant,
    pub delta_e: f64,
}

/// CIEDE2000 between the fitted and the true face-up color of every zone at 7 and 12 mm under
/// D65 and A.
///
/// # Panics
///
/// When the fit holds no prediction for a combination (the default `PredictionConfig` has all).
#[must_use]
pub fn face_up_errors(fit: &ColourFit, truth: &Truth) -> Vec<FaceUpError> {
    let mut out = Vec::new();
    for zone in 0..truth.zone_count() {
        for size_mm in SIZES_MM {
            for illuminant in illuminants() {
                let prediction = fit
                    .prediction(zone, size_mm, illuminant)
                    .expect("the default prediction config covers 7 and 12 mm under D65 and A");
                out.push(FaceUpError {
                    zone,
                    size_mm,
                    illuminant,
                    delta_e: delta_e_2000(
                        truth.face_up_lab(zone, size_mm, illuminant),
                        prediction.lab,
                    ),
                });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The truth projected onto the fit basis (model class)
// ---------------------------------------------------------------------------------------------

/// The non-negative amplitudes (per mm) of [`FIT_BASIS_NM`] that best fit `zone`'s absorption.
///
/// "Best" is in the least-squares sense on the 5 nm grid from 400 to 700 nm for `zone` of the
/// truth: the same grid and norm as the solver's own projection, so this is the closest spectrum
/// the fit can reach. Cyclic coordinate descent on the 14 amplitudes, at most 20 000 sweeps
/// (deterministic).
#[must_use]
pub fn projected_amplitudes(truth: &Truth, zone: usize) -> Vec<f64> {
    let bands = FIT_BASIS_NM.len();
    let grid: Vec<f64> = (0..=60)
        .map(|i| 5.0_f64.mul_add(f64::from(i), 400.0))
        .collect();
    let target: Vec<f64> = grid.iter().map(|&l| truth.alpha(zone, l)).collect();
    let table: Vec<Vec<f64>> = (0..bands)
        .map(|k| {
            grid.iter()
                .map(|&l| SmoothBasisModel::basis(k, l))
                .collect()
        })
        .collect();
    let norms: Vec<f64> = table
        .iter()
        .map(|column| column.iter().map(|v| v * v).sum::<f64>())
        .collect();
    let mut amplitude = vec![0.0_f64; bands];
    let mut residual = target;
    for _ in 0..20_000 {
        let mut largest_step = 0.0_f64;
        for k in 0..bands {
            let gradient: f64 = table[k].iter().zip(&residual).map(|(b, r)| b * r).sum();
            let updated = (amplitude[k] + gradient / norms[k]).max(0.0);
            let step = updated - amplitude[k];
            if step != 0.0 {
                for (r, b) in residual.iter_mut().zip(&table[k]) {
                    *r -= step * b;
                }
                amplitude[k] = updated;
            }
            largest_step = largest_step.max(step.abs());
        }
        if largest_step < 1e-13 {
            break;
        }
    }
    amplitude
}

/// The absorption, per mm, of `amplitudes` on [`FIT_BASIS_NM`] at `lambda_nm`.
#[must_use]
pub fn projected_alpha(amplitudes: &[f64], lambda_nm: f64) -> f64 {
    amplitudes
        .iter()
        .enumerate()
        .map(|(k, a)| a * SmoothBasisModel::basis(k, lambda_nm))
        .sum()
}

/// The largest difference, per mm, between the truth of `zone` and its projection onto
/// [`FIT_BASIS_NM`] on the 5 nm grid from 400 to 700 nm.
#[must_use]
pub fn projection_max_alpha_error(truth: &Truth, zone: usize) -> f64 {
    let amplitudes = projected_amplitudes(truth, zone);
    (0..=60)
        .map(|i| {
            let lambda = 5.0_f64.mul_add(f64::from(i), 400.0);
            (truth.alpha(zone, lambda) - projected_alpha(&amplitudes, lambda)).abs()
        })
        .fold(0.0, f64::max)
}

/// The error a perfect fit of the model class would still make, as CIEDE2000.
///
/// It is measured between the true face-up color of every zone at 7 and 12 mm under D65 and A
/// and the color of the truth's best representation on [`FIT_BASIS_NM`]. Same order as
/// [`face_up_errors`]. A case
/// whose projection error is not far below the criterion tests the model class, not the solver.
#[must_use]
pub fn projection_errors(truth: &Truth) -> Vec<FaceUpError> {
    let mut out = Vec::new();
    for zone in 0..truth.zone_count() {
        let amplitudes = projected_amplitudes(truth, zone);
        for size_mm in SIZES_MM {
            let path = face_up_path_mm(size_mm);
            for illuminant in illuminants() {
                let projected = body_color(
                    |lambda| projected_alpha(&amplitudes, lambda),
                    path,
                    illuminant,
                )
                .lab;
                out.push(FaceUpError {
                    zone,
                    size_mm,
                    illuminant,
                    delta_e: delta_e_2000(truth.face_up_lab(zone, size_mm, illuminant), projected),
                });
            }
        }
    }
    out
}
