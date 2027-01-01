//! Physically based body color calculation from spectral absorption, illuminant curves,
//! and standard observer color matching functions.
//!
//! Provides [`body_color`], [`body_colors`], and [`delta_e_2000`] (CIEDE2000).

use glam::Vec3;

use crate::cast::f64_to_f32;

mod weights;
#[cfg(test)]
pub(crate) mod work;

pub use weights::InvalidSpectrum;
use weights::{IlluminantWeights, illuminant_weights};

use super::{
    gamut::project_to_gamut_bounded,
    space::{ColorSpace, TransferFunction},
};
use crate::optics::{
    absorption::{AbsorptionTensor, body_transmittance as transmittance},
    raytracer::{
        apply_von_kries_white_balance, compute_illuminant_white_balance,
        environment::{blackbody_spectrum, d65_relative_spectral_power},
    },
};

/// Standard illuminant for body color calculation.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Illuminant {
    /// CIE Standard Illuminant D65 (daylight reference).
    D65,
    /// Planckian blackbody at color temperature `T` in kelvin (e.g. 3200.0 K for incandescent).
    Planckian(f32),
    /// Long-wave ultraviolet lamp (peak at 365.0 nm, LW UV / blacklight).
    UvLongWave365,
    /// Short-wave ultraviolet lamp (peak at 254.0 nm, SW UV / mineralogical).
    UvShortWave254,
    /// One of the CIE 15:2018 LED illuminants (tabulated at 5 nm, linearly interpolated, peak
    /// normalised). Appended last so the earlier variants keep their serialised indices.
    /// See [`LedKind`](super::led::LedKind).
    Led(super::led::LedKind),
}

impl Illuminant {
    /// Relative spectral power at wavelength `lambda_nm`.
    #[must_use]
    pub fn spectral_power(self, lambda_nm: f64) -> f64 {
        // The UV lamps are tabulated here for their own band; the body-color integral
        // (380 to 780 nm) treats them as emitting no visible light. The tabulated spectra are
        // evaluated in f32; wavelengths are 380..780 nm.
        match self {
            Self::D65 => f64::from(d65_relative_spectral_power(f64_to_f32(lambda_nm))),
            Self::Planckian(t) => f64::from(blackbody_spectrum(f64_to_f32(lambda_nm), t)),
            Self::UvLongWave365 => {
                // Gaussian peak centered at 365 nm, FWHM 15 nm
                const SIGMA: f64 = 15.0 / 2.354_82;
                let diff = (lambda_nm - 365.0) / SIGMA;
                (-0.5 * diff * diff).exp()
            }
            Self::UvShortWave254 => {
                // Gaussian peak centered at 254 nm, FWHM 10 nm
                const SIGMA: f64 = 10.0 / 2.354_82;
                let diff = (lambda_nm - 254.0) / SIGMA;
                (-0.5 * diff * diff).exp()
            }
            Self::Led(kind) => kind.spectral_power(lambda_nm),
        }
    }
}

impl Illuminant {
    /// Whether the lamp emits (next to) nothing between 380 and 780 nm, the range the body
    /// color integrates over: the two ultraviolet lines.
    const fn emits_no_visible_light(self) -> bool {
        matches!(self, Self::UvLongWave365 | Self::UvShortWave254)
    }
}

/// The body color under a lamp that emits no visible light: black, with the white point at
/// zero, so a stone shows no swatch instead of a normalised tail of the lamp.
const fn unlit_body_color() -> BodyColor {
    BodyColor {
        xyz: [0.0; 3],
        lab: [0.0; 3],
        srgb: [0; 3],
        out_of_gamut: false,
    }
}

/// A computed body color in CIE XYZ, CIELAB, and sRGB, with out-of-gamut detection.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BodyColor {
    /// CIE 1931 XYZ tristimulus values normalized so that ideal transmitter (T ≡ 1) has Y = 1.0.
    pub xyz: [f64; 3],
    /// CIE L*a*b* coordinates under the chosen illuminant.
    pub lab: [f64; 3],
    /// 8-bit per channel display-referred sRGB triple.
    pub srgb: [u8; 3],
    /// Whether the color fell outside the sRGB gamut before gamut mapping.
    pub out_of_gamut: bool,
}

/// Body colors for all eigenmodes of an [`AbsorptionTensor`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BodyColors {
    /// Unpolarised transmitted color (mean of eigenmode transmittances).
    pub unpolarised: BodyColor,
    /// Ordinary ray / alpha-axis color.
    pub o_ray: BodyColor,
    /// Extraordinary ray / gamma-axis color.
    pub e_ray: BodyColor,
    /// Optional beta-ray color for trichroic biaxial materials.
    pub beta_ray: Option<BodyColor>,
}

/// Evaluates body color for a given spectral absorption function `alpha_per_mm(lambda)`
/// over path length `path_mm` under illuminant `ill` at 1 nm resolution (380 to 780 nm).
///
/// An illuminant that is not valid (a Planckian temperature that is not finite and positive)
/// gives NaN `xyz` and `lab`, not black; [`try_body_color`] refuses it with an error.
#[must_use]
pub fn body_color(alpha_per_mm: impl Fn(f64) -> f64, path_mm: f64, ill: Illuminant) -> BodyColor {
    body_color_transmittance(|lambda| transmittance(alpha_per_mm(lambda), path_mm), ill)
}

/// [`body_color`] that refuses an invalid illuminant.
///
/// # Errors
/// [`InvalidIlluminant`] for a Planckian temperature that is not finite and positive, or a
/// spectrum with a NaN, infinite or negative sample.
pub fn try_body_color(
    alpha_per_mm: impl Fn(f64) -> f64,
    path_mm: f64,
    ill: Illuminant,
) -> Result<BodyColor, InvalidIlluminant> {
    try_body_color_transmittance(|lambda| transmittance(alpha_per_mm(lambda), path_mm), ill)
}

/// Why an illuminant cannot be integrated.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InvalidIlluminant {
    /// A Planckian color temperature that is not finite and positive.
    Temperature(f32),
    /// A spectrum with a NaN, infinite or negative sample.
    Spectrum(InvalidSpectrum),
}

impl From<InvalidSpectrum> for InvalidIlluminant {
    fn from(error: InvalidSpectrum) -> Self {
        Self::Spectrum(error)
    }
}

impl std::fmt::Display for InvalidIlluminant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Temperature(t) => {
                write!(f, "the color temperature {t} K is not finite and positive")
            }
            Self::Spectrum(error) => std::fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for InvalidIlluminant {}

/// Refuses a Planckian lamp whose temperature is not finite and positive.
fn check_illuminant(ill: Illuminant) -> Result<(), InvalidIlluminant> {
    match ill {
        Illuminant::Planckian(t) if !(t.is_finite() && t > 0.0) => {
            Err(InvalidIlluminant::Temperature(t))
        }
        _ => Ok(()),
    }
}

/// The summed absorption of `bands` at one wavelength.
fn band_sum(bands: &[crate::optics::absorption::AbsorptionBand], lambda_nm: f32) -> f32 {
    #[cfg(test)]
    work::record(work::Work::BandSum);
    bands.iter().map(|b| b.evaluate(lambda_nm)).sum()
}

/// The absorption of `bands` at every sample from 380 to 780 nm, one band sum per wavelength.
fn axis_alpha(bands: &[crate::optics::absorption::AbsorptionBand]) -> Vec<f64> {
    (380..=780_i32)
        .map(|nm| {
            // The absorption bands are evaluated in f32; wavelengths are 380..780 nm.
            f64::from(band_sum(bands, f64_to_f32(f64::from(nm))))
        })
        .collect()
}

/// The transmittance of `alpha` over `path_mm` at every sample, one exponential per wavelength.
fn axis_transmittances(alpha: &[f64], path_mm: f64) -> Vec<f64> {
    alpha.iter().map(|&a| transmittance(a, path_mm)).collect()
}

/// Evaluates body colors for an [`AbsorptionTensor`].
///
/// Each band sum and each exponential is evaluated once per wavelength and axis, and the
/// illuminant times the observer once, for every swatch. An isotropic tensor has one axis
/// (the e ray is the o ray); a uniaxial dichroic one has two; a biaxial one three.
///
/// An invalid illuminant gives NaN `xyz` and `lab` in every ray ([`try_body_colors`] refuses
/// it).
#[must_use]
pub fn body_colors(tensor: &AbsorptionTensor, path_mm: f64, ill: Illuminant) -> BodyColors {
    try_body_colors(tensor, path_mm, ill).unwrap_or_else(|_| {
        let invalid = invalid_body_color();
        BodyColors {
            unpolarised: invalid,
            o_ray: invalid,
            e_ray: invalid,
            beta_ray: tensor.beta_ray.as_ref().map(|_| invalid),
        }
    })
}

/// [`body_colors`] that refuses an invalid illuminant.
///
/// # Errors
/// [`InvalidIlluminant`] for a Planckian temperature that is not finite and positive.
pub fn try_body_colors(
    tensor: &AbsorptionTensor,
    path_mm: f64,
    ill: Illuminant,
) -> Result<BodyColors, InvalidIlluminant> {
    if ill.emits_no_visible_light() {
        let unlit = unlit_body_color();
        return Ok(BodyColors {
            unpolarised: unlit,
            o_ray: unlit,
            e_ray: unlit,
            beta_ray: tensor.beta_ray.as_ref().map(|_| unlit),
        });
    }
    check_illuminant(ill)?;
    // Each absorption spectrum and each transmittance is tabulated once per wavelength and
    // axis, and the illuminant times the observer once, for every swatch below.
    // An isotropic tensor whose two band sets are equal gives bit-identical o and e colors:
    // the e spectrum is not evaluated and the e color is the o color.
    let same_modes = !tensor.pleochroic();
    let alpha_o = axis_alpha(&tensor.o_ray);
    let t_o = axis_transmittances(&alpha_o, path_mm);
    let t_e = if same_modes {
        Vec::new()
    } else {
        let alpha_e = axis_alpha(&tensor.e_ray);
        axis_transmittances(&alpha_e, path_mm)
    };
    let weights = illuminant_weights(|lambda| ill.spectral_power(lambda))?;
    let adaptation = display_adaptation(ill);
    let single = |table: &[f64]| integrate_weighted(&weights, |i, _| table[i], adaptation);

    let o_col = single(&t_o);
    let e_col = if same_modes { o_col } else { single(&t_e) };

    // Three-way split: biaxial, uniaxial dichroic, isotropic.
    let (beta_col, unpol_col) = match tensor.beta_ray.as_ref() {
        Some(beta_bands) => {
            let alpha_beta = axis_alpha(beta_bands);
            let t_beta = axis_transmittances(&alpha_beta, path_mm);
            let b_col = single(&t_beta);

            // Biaxial unpolarised: mean of the three eigenmode transmittances. The mixing rule
            // is explained in docs/physics.md (section 3).
            let unpol = integrate_weighted(
                &weights,
                |i, _| (t_o[i] + t_beta[i] + t_e[i]) / 3.0,
                adaptation,
            );
            (Some(b_col), unpol)
        }
        None if tensor.pleochroic() => {
            // Uniaxial dichroic: (2*T_o + T_e) / 3. The mixing rule is explained in
            // docs/physics.md (section 3).
            let unpol = integrate_weighted(
                &weights,
                |i, _| {
                    let two_to = 2.0 * t_o[i];
                    (two_to + t_e[i]) / 3.0
                },
                adaptation,
            );
            (None, unpol)
        }
        // Isotropic: T_o
        None => (None, o_col),
    };

    Ok(BodyColors {
        unpolarised: unpol_col,
        o_ray: o_col,
        e_ray: e_col,
        beta_ray: beta_col,
    })
}

/// Evaluates body color from an explicit transmittance spectrum `t_fn(lambda)` (clamped to
/// `[0, 1]`).
///
/// `xyz` and `lab` are colorimetric under the illuminant itself (Lab is relative to the
/// illuminant's own white, as `color_change_delta_e` requires).
/// Only the display `srgb` is chromatically adapted: a Planckian illuminant is mapped to D65
/// exactly like the renderer's Incandescent preset white-balances (Bradford von Kries,
/// `compute_illuminant_white_balance`), so a colorless stone shows as white, not orange.
///
/// The two ultraviolet lamps emit no visible light: their body color is black
/// ([`unlit_body_color`]).
pub(crate) fn body_color_transmittance(t_fn: impl Fn(f64) -> f64, ill: Illuminant) -> BodyColor {
    try_body_color_transmittance(t_fn, ill).unwrap_or_else(|_| invalid_body_color())
}

fn try_body_color_transmittance(
    t_fn: impl Fn(f64) -> f64,
    ill: Illuminant,
) -> Result<BodyColor, InvalidIlluminant> {
    if ill.emits_no_visible_light() {
        return Ok(unlit_body_color());
    }
    check_illuminant(ill)?;
    Ok(try_body_color_from_spectra(
        t_fn,
        |lambda| ill.spectral_power(lambda),
        display_adaptation(ill),
    )?)
}

/// The display adaptation of `ill`: a Planckian lamp is adapted to the screen's D65.
fn display_adaptation(ill: Illuminant) -> Option<Vec3> {
    match ill {
        Illuminant::Planckian(temp_k) => Some(compute_illuminant_white_balance(temp_k)),
        // D65, the UV lines and the LED lamps are shown as they are: no adaptation. A
        // caller that wants the swatch adapted to the screen uses `body_color_from_spectra`
        // with its own `display_adaptation`.
        Illuminant::D65
        | Illuminant::UvLongWave365
        | Illuminant::UvShortWave254
        | Illuminant::Led(_) => None,
    }
}

/// The body color of an invalid illuminant: NaN XYZ and Lab, so it is told apart from the
/// black of a dark specimen or an unlit lamp ([`unlit_body_color`]).
const fn invalid_body_color() -> BodyColor {
    BodyColor {
        xyz: [f64::NAN; 3],
        lab: [f64::NAN; 3],
        srgb: [0; 3],
        out_of_gamut: false,
    }
}

/// The body color of the transmittance `t_at(sample_index, lambda)` (clamped to `[0, 1]`,
/// a NaN counts as 0) under tabulated illuminant `weights`.
fn integrate_weighted(
    weights: &IlluminantWeights,
    t_at: impl Fn(usize, f64) -> f64,
    display_adaptation: Option<Vec3>,
) -> BodyColor {
    let mut sum_x = 0.0;
    let mut sum_y = 0.0;
    let mut sum_z = 0.0;

    for (i, (sample, wavelength_i)) in weights.samples.iter().zip(380..=780).enumerate() {
        let raw = t_at(i, f64::from(wavelength_i));
        let t = if raw.is_nan() {
            0.0
        } else {
            raw.clamp(0.0, 1.0)
        };

        let weighted_x = t * sample[0];
        let weighted_y = t * sample[1];
        let weighted_z = t * sample[2];
        sum_x += weighted_x;
        sum_y += weighted_y;
        sum_z += weighted_z;
    }

    let [white_x, white_y, white_z] = weights.white;
    // An illuminant with no luminance (all zero) has no white to normalise by.
    if !white_y.is_finite() || white_y <= 1e-12 {
        return unlit_body_color();
    }
    let norm_y = white_y;
    let xyz = [sum_x / norm_y, sum_y / norm_y, sum_z / norm_y];
    let white_xyz = [white_x / norm_y, 1.0, white_z / norm_y];

    let lab = xyz_to_lab(xyz, white_xyz);
    let (srgb, out_of_gamut) = xyz_to_srgb(display_xyz(xyz, display_adaptation));

    BodyColor {
        xyz,
        lab,
        srgb,
        out_of_gamut,
    }
}

/// Evaluates body color from an explicit transmittance spectrum `t_fn(lambda)` and an
/// explicit illuminant curve `spd(lambda)` (relative spectral power), at 1 nm from 380 to
/// 780 nm.
///
/// The entry for a caller that already has both curves in hand (the optical metrics'
/// face-up tone, whose transmittance is a mixture over path lengths and whose illuminant is
/// a lighting preset's own spectrum). `xyz` and `lab` are relative to the SPD's own white.
/// `display_adaptation` is the per-cone von Kries scale (see
/// `compute_illuminant_white_balance`) applied to the XYZ before the sRGB conversion:
/// `Some(scale)` adapts the swatch to the screen's D65, `None` shows the XYZ as it is (the
/// D65 presets and the UV lines, which have no white point to adapt from).
///
/// An SPD with a NaN, infinite or negative sample gives NaN `xyz` and `lab` (use
/// [`try_body_color_from_spectra`] to get the error); an all-zero SPD gives black.
#[must_use]
pub fn body_color_from_spectra(
    t_fn: impl Fn(f64) -> f64,
    spd: impl Fn(f64) -> f64,
    display_adaptation: Option<Vec3>,
) -> BodyColor {
    try_body_color_from_spectra(t_fn, spd, display_adaptation)
        .unwrap_or_else(|_| invalid_body_color())
}

/// [`body_color_from_spectra`] that reports an invalid illuminant spectrum (a NaN, infinite or
/// negative sample) as an error instead of a NaN color.
///
/// # Errors
/// [`InvalidSpectrum`] names the first bad sample.
pub fn try_body_color_from_spectra(
    t_fn: impl Fn(f64) -> f64,
    spd: impl Fn(f64) -> f64,
    display_adaptation: Option<Vec3>,
) -> Result<BodyColor, InvalidSpectrum> {
    Ok(integrate_weighted(
        &illuminant_weights(spd)?,
        |_, lambda| t_fn(lambda),
        display_adaptation,
    ))
}

/// XYZ as displayed on an sRGB (D65) screen: with an adaptation scale the renderer's own
/// Bradford von Kries white balance is applied (the Incandescent preset for 3200 K); without
/// one (D65, the UV lines: no white point to adapt from) the XYZ is shown as it is.
fn display_xyz(xyz: [f64; 3], adaptation: Option<Vec3>) -> [f64; 3] {
    let Some(scale) = adaptation else {
        return xyz;
    };
    // The renderer's white balance works in f32; XYZ values are in the normal float range.
    let adapted_input = Vec3::new(f64_to_f32(xyz[0]), f64_to_f32(xyz[1]), f64_to_f32(xyz[2]));
    let v = apply_von_kries_white_balance(adapted_input, scale);
    [f64::from(v.x), f64::from(v.y), f64::from(v.z)]
}

/// Converts CIE XYZ to CIE L*a*b* using standard white point.
#[must_use]
pub fn xyz_to_lab(xyz: [f64; 3], white: [f64; 3]) -> [f64; 3] {
    fn f(t: f64) -> f64 {
        const EPSILON: f64 = 216.0 / 24389.0; // (6/29)^3 ≈ 0.008856
        const KAPPA: f64 = 24389.0 / 27.0; // (29/3)^3 ≈ 903.3
        if t > EPSILON {
            t.cbrt()
        } else {
            let scaled = KAPPA * t;
            (scaled + 16.0) / 116.0
        }
    }

    let xr = f(xyz[0] / white[0].max(1e-9));
    let yr = f(xyz[1] / white[1].max(1e-9));
    let zr = f(xyz[2] / white[2].max(1e-9));

    let scaled_y = 116.0 * yr;
    let l = scaled_y - 16.0;
    let a = 500.0 * (xr - yr);
    let b = 200.0 * (yr - zr);

    [l, a, b]
}

/// Converts sRGB [0..1] to CIE L*a*b* under D65 illuminant.
///
/// The decode is the IEC 61966-2-1 sRGB transfer function (the same as `TransferFunction::Srgb`
/// in `color/space.rs`), the matrix is Lindbloom's sRGB-to-XYZ (D65) matrix, and the white is
/// D65 (0.95047, 1, 1.08883).
#[must_use]
pub fn srgb_to_lab(srgb: [f64; 3]) -> [f64; 3] {
    fn srgb_to_linear(c: f64) -> f64 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    let red = srgb_to_linear(srgb[0].clamp(0.0, 1.0));
    let green = srgb_to_linear(srgb[1].clamp(0.0, 1.0));
    let blue = srgb_to_linear(srgb[2].clamp(0.0, 1.0));

    let x_red = 0.412_456_4 * red;
    let x_green = 0.357_576_1 * green;
    let x_blue = 0.180_437_5 * blue;
    let y_red = 0.212_672_9 * red;
    let y_green = 0.715_152_2 * green;
    let y_blue = 0.072_175_0 * blue;
    let z_red = 0.019_333_9 * red;
    let z_green = 0.119_192_0 * green;
    let z_blue = 0.950_304_1 * blue;
    let cie_x = x_red + x_green + x_blue;
    let cie_y = y_red + y_green + y_blue;
    let cie_z = z_red + z_green + z_blue;

    let d65_white = [0.95047, 1.0, 1.08883];
    xyz_to_lab([cie_x, cie_y, cie_z], d65_white)
}

/// Converts CIE XYZ to sRGB and checks whether it fell out of gamut.
fn xyz_to_srgb(xyz: [f64; 3]) -> ([u8; 3], bool) {
    const GAMUT_EPS: f32 = 1e-3;
    fn to_byte(encoded: f32) -> u8 {
        crate::cast::f32_to_u8((encoded.clamp(0.0, 1.0) * 255.0).round())
    }
    // The color-space conversion works in f32; XYZ values are in the normal float range.
    let v = Vec3::new(f64_to_f32(xyz[0]), f64_to_f32(xyz[1]), f64_to_f32(xyz[2]));
    let raw = ColorSpace::Srgb.xyz_to_linear(v);
    let out_of_gamut = raw.x < -GAMUT_EPS
        || raw.y < -GAMUT_EPS
        || raw.z < -GAMUT_EPS
        || raw.x > 1.0 + GAMUT_EPS
        || raw.y > 1.0 + GAMUT_EPS
        || raw.z > 1.0 + GAMUT_EPS;

    let bounded = project_to_gamut_bounded(v, ColorSpace::Srgb, 1.0);
    let red = to_byte(TransferFunction::Srgb.encode(bounded.x));
    let green = to_byte(TransferFunction::Srgb.encode(bounded.y));
    let blue = to_byte(TransferFunction::Srgb.encode(bounded.z));

    ([red, green, blue], out_of_gamut)
}

/// CIEDE2000 color difference between two L*a*b* colors (Sharma, Wu, Dalal 2005).
///
/// Uses the parametric weights `k_L = k_C = k_H = 1`.
#[must_use]
pub fn delta_e_2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let [l, c, h, r_t] = delta_e_2000_terms(lab1, lab2);
    let l_sq = l * l;
    let c_sq = c * c;
    let h_sq = h * h;
    let cross = r_t * c * h;
    (l_sq + c_sq + h_sq + cross).sqrt()
}

/// The CIEDE2000 terms `[dL'/S_L, dC'/S_C, dH'/S_H, R_T]` (k = 1) with
/// `dE00^2 = l^2 + c^2 + h^2 + R_T*c*h`.
///
/// Used by the solver to build a three-component least-squares residual whose squared norm is
/// exactly `dE00^2` (see [`delta_e_2000_residual`]).
#[must_use]
pub fn delta_e_2000_terms(lab1: [f64; 3], lab2: [f64; 3]) -> [f64; 4] {
    let l1 = lab1[0];
    let a1 = lab1[1];
    let b1 = lab1[2];

    let l2 = lab2[0];
    let a2 = lab2[1];
    let b2 = lab2[2];

    let a1_sq = a1 * a1;
    let b1_sq = b1 * b1;
    let a2_sq = a2 * a2;
    let b2_sq = b2 * b2;
    let c1_ab = (a1_sq + b1_sq).sqrt();
    let c2_ab = (a2_sq + b2_sq).sqrt();
    let c_bar_ab = f64::midpoint(c1_ab, c2_ab);

    let c_bar_ab_7 = c_bar_ab.powi(7);
    let g = 0.5 * (1.0 - (c_bar_ab_7 / (c_bar_ab_7 + 25.0_f64.powi(7))).sqrt());

    let a1_prime = (1.0 + g) * a1;
    let a2_prime = (1.0 + g) * a2;

    let a1_prime_sq = a1_prime * a1_prime;
    let a2_prime_sq = a2_prime * a2_prime;
    let c1_prime = (a1_prime_sq + b1_sq).sqrt();
    let c2_prime = (a2_prime_sq + b2_sq).sqrt();

    let h1_prime = if a1_prime.abs() < 1e-12 && b1.abs() < 1e-12 {
        0.0
    } else {
        let deg = b1.atan2(a1_prime).to_degrees();
        if deg < 0.0 { deg + 360.0 } else { deg }
    };

    let h2_prime = if a2_prime.abs() < 1e-12 && b2.abs() < 1e-12 {
        0.0
    } else {
        let deg = b2.atan2(a2_prime).to_degrees();
        if deg < 0.0 { deg + 360.0 } else { deg }
    };

    let d_lightness = l2 - l1;
    let d_chroma = c2_prime - c1_prime;

    let h_diff = (h2_prime - h1_prime).abs();
    let delta_h_deg = if c1_prime * c2_prime < 1e-12 {
        0.0
    } else if h_diff <= 180.0 {
        h2_prime - h1_prime
    } else if h2_prime - h1_prime > 180.0 {
        h2_prime - h1_prime - 360.0
    } else {
        h2_prime - h1_prime + 360.0
    };

    let d_hue = 2.0 * (c1_prime * c2_prime).sqrt() * (delta_h_deg.to_radians() * 0.5).sin();

    let l_bar_prime = f64::midpoint(l1, l2);
    let c_bar_prime = f64::midpoint(c1_prime, c2_prime);

    let h_bar_prime = if c1_prime * c2_prime < 1e-12 {
        h1_prime + h2_prime
    } else if h_diff <= 180.0 {
        f64::midpoint(h1_prime, h2_prime)
    } else if h1_prime + h2_prime < 360.0 {
        0.5 * (h1_prime + h2_prime + 360.0)
    } else {
        0.5 * (h1_prime + h2_prime - 360.0)
    };

    let term_offset_30 = 0.17 * (h_bar_prime - 30.0).to_radians().cos();
    let term_double_hue = 0.24 * (2.0 * h_bar_prime).to_radians().cos();
    let three_h = 3.0 * h_bar_prime;
    let term_triple_hue = 0.32 * (three_h + 6.0).to_radians().cos();
    let four_h = 4.0 * h_bar_prime;
    let term_quad_hue = 0.20 * (four_h - 63.0).to_radians().cos();
    let t = 1.0 - term_offset_30 + term_double_hue + term_triple_hue - term_quad_hue;

    let delta_theta = 30.0 * (-(((h_bar_prime - 275.0) / 25.0).powi(2))).exp();
    let c_bar_prime_7 = c_bar_prime.powi(7);
    let r_c = 2.0 * (c_bar_prime_7 / (c_bar_prime_7 + 25.0_f64.powi(7))).sqrt();

    let l_bar_minus_50_sq = (l_bar_prime - 50.0).powi(2);
    let s_l = 1.0 + (0.015 * l_bar_minus_50_sq) / (20.0 + l_bar_minus_50_sq).sqrt();
    let chroma_weight = 0.045 * c_bar_prime;
    let hue_weight = 0.015 * c_bar_prime * t;
    let s_c = 1.0 + chroma_weight;
    let s_h = 1.0 + hue_weight;

    let r_t = -(2.0 * delta_theta.to_radians()).sin() * r_c;

    let term_l = d_lightness / s_l;
    let term_c = d_chroma / s_c;
    let term_h = d_hue / s_h;

    [term_l, term_c, term_h, r_t]
}

/// A 3-vector `r` with `|r|^2 = dE00(lab1, lab2)^2`, for Levenberg-Marquardt: the CIEDE2000
/// terms with the `R_T` cross term completed to a square.
#[must_use]
pub fn delta_e_2000_residual(lab1: [f64; 3], lab2: [f64; 3]) -> [f64; 3] {
    let [l, c, h, r_t] = delta_e_2000_terms(lab1, lab2);
    let half_cross = 0.5 * (r_t * h);
    let quarter_square = 0.25 * r_t * r_t;
    [
        l,
        half_cross + c,
        h * (1.0 - quarter_square).max(0.0).sqrt(),
    ]
}

/// CIE L*C*h(ab) to L*a*b*: `h` in degrees.
#[must_use]
pub fn lch_to_lab(lch: [f64; 3]) -> [f64; 3] {
    let h = lch[2].to_radians();
    [lch[0], lch[1] * h.cos(), lch[1] * h.sin()]
}

/// CIE L*a*b* to L*C*h(ab): `h` in degrees in `[0, 360)` (0 for a neutral color).
#[must_use]
pub fn lab_to_lch(lab: [f64; 3]) -> [f64; 3] {
    let c = lab[1].hypot(lab[2]);
    let mut h = lab[2].atan2(lab[1]).to_degrees();
    if h < 0.0 {
        h += 360.0;
    }
    if c < 1e-9 {
        h = 0.0;
    }
    [lab[0], c, h]
}

/// The D65 sRGB swatch of the seven-band body color at each path length.
///
/// Each channel is in `[0, 1]`. `amplitudes` are per millimetre (see
/// `optics::absorption::body_color_bands`); `paths_mm` are the path lengths in millimetres.
#[must_use]
pub fn body_color_swatches(amplitudes: &[f32; 7], paths_mm: &[f64]) -> Vec<[f32; 3]> {
    // The 401 band sums and the D65 weights are built once for the whole batch, then each
    // path costs only its exponentials.
    let bands = crate::optics::absorption::body_color_bands(*amplitudes);
    let alpha = axis_alpha(&bands);
    let ill = Illuminant::D65;
    let weights = illuminant_weights(|lambda| ill.spectral_power(lambda));
    let adaptation = display_adaptation(ill);
    paths_mm
        .iter()
        .map(|&path| {
            let c = weights.as_ref().map_or_else(
                |_| invalid_body_color(),
                |w| integrate_weighted(w, |i, _| transmittance(alpha[i], path), adaptation),
            );
            c.srgb.map(|v| f32::from(v) / 255.0)
        })
        .collect()
}

/// Color change between D65 and 3200 K incandescent: CIEDE2000 of the unpolarised colors.
#[must_use]
pub fn color_change_delta_e(d65: &BodyColors, incandescent_3200k: &BodyColors) -> f64 {
    delta_e_2000(d65.unpolarised.lab, incandescent_3200k.unpolarised.lab)
}

#[cfg(test)]
mod mixing_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod spectrum_tests;
