//! Physically based body color calculation from spectral absorption, illuminant curves,
//! and standard observer color matching functions.
//!
//! Provides [`body_color`], [`body_colors`], and [`delta_e_2000`] (CIEDE2000).

#![expect(
    clippy::suboptimal_flops,
    clippy::imprecise_flops,
    clippy::many_single_char_names,
    clippy::unreadable_literal,
    reason = "CIE and CIEDE2000 formulas are written as published, with their published constants"
)]

use glam::Vec3;

use super::{
    cie1931::cie_1931_cmf,
    gamut::project_to_gamut_bounded,
    space::{ColorSpace, TransferFunction},
};
use crate::optics::{
    absorption::AbsorptionTensor,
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
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the tabulated spectra are evaluated in f32; wavelengths are 380..780 nm"
    )]
    pub fn spectral_power(self, lambda_nm: f64) -> f64 {
        // The UV lamps are tabulated here for their own band; the body-color integral
        // (380 to 780 nm) treats them as emitting no visible light.
        match self {
            Self::D65 => f64::from(d65_relative_spectral_power(lambda_nm as f32)),
            Self::Planckian(t) => f64::from(blackbody_spectrum(lambda_nm as f32, t)),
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
#[must_use]
pub fn body_color(alpha_per_mm: impl Fn(f64) -> f64, path_mm: f64, ill: Illuminant) -> BodyColor {
    body_color_transmittance(|lambda| transmittance(alpha_per_mm(lambda), path_mm), ill)
}

/// Beer-Lambert transmittance of absorption `alpha_per_mm` over `path_mm`. A zero path
/// transmits everything whatever the coefficient (an infinite one included), and a NaN
/// coefficient counts as none. A NaN or infinite-NaN product (a NaN path, or 0 times infinity)
/// yields a NaN transmittance, which `integrate_weighted` counts as opaque.
fn transmittance(alpha_per_mm: f64, path_mm: f64) -> f64 {
    if path_mm == 0.0 {
        1.0
    } else {
        (-alpha_per_mm.max(0.0) * path_mm).exp()
    }
}

/// Evaluates body colors for an [`AbsorptionTensor`].
#[must_use]
#[expect(
    clippy::option_if_let_else,
    reason = "three-way split: biaxial, uniaxial dichroic, isotropic"
)]
#[expect(
    clippy::cast_possible_truncation,
    reason = "the absorption bands are evaluated in f32; wavelengths are 380..780 nm"
)]
pub fn body_colors(tensor: &AbsorptionTensor, path_mm: f64, ill: Illuminant) -> BodyColors {
    if ill.emits_no_visible_light() {
        let unlit = unlit_body_color();
        return BodyColors {
            unpolarised: unlit,
            o_ray: unlit,
            e_ray: unlit,
            beta_ray: tensor.beta_ray.as_ref().map(|_| unlit),
        };
    }
    // Each absorption spectrum is evaluated once per wavelength, and the illuminant times
    // the observer once, for every swatch below.
    let bands_alpha = |bands: &[crate::optics::absorption::AbsorptionBand]| -> Vec<f64> {
        (380..=780_i32)
            .map(|nm| {
                let lambda = f64::from(nm);
                f64::from(bands.iter().map(|b| b.evaluate(lambda as f32)).sum::<f32>())
            })
            .collect()
    };
    // An isotropic tensor whose two band sets are equal gives bit-identical o and e colors:
    // the e spectrum is not evaluated and the e color is the o color.
    let same_modes =
        tensor.beta_ray.is_none() && !tensor.is_pleochroic && tensor.e_ray == tensor.o_ray;
    let alpha_o = bands_alpha(&tensor.o_ray);
    let alpha_e = if same_modes {
        Vec::new()
    } else {
        bands_alpha(&tensor.e_ray)
    };
    let weights = illuminant_weights(|lambda| ill.spectral_power(lambda));
    let adaptation = display_adaptation(ill);
    let single = |alpha: &[f64]| {
        integrate_weighted(
            &weights,
            |i, _| transmittance(alpha[i], path_mm),
            adaptation,
        )
    };

    let o_col = single(&alpha_o);
    let e_col = if same_modes { o_col } else { single(&alpha_e) };

    let (beta_col, unpol_col) = if let Some(ref beta_bands) = tensor.beta_ray {
        let alpha_beta = bands_alpha(beta_bands);
        let b_col = single(&alpha_beta);

        // Biaxial unpolarised: mean of the three eigenmode transmittances. The mixing rule is
        // explained in docs/physics.md (section 3).
        let unpol = integrate_weighted(
            &weights,
            |i, _| {
                let to = transmittance(alpha_o[i], path_mm);
                let tb = transmittance(alpha_beta[i], path_mm);
                let te = transmittance(alpha_e[i], path_mm);
                (to + tb + te) / 3.0
            },
            adaptation,
        );
        (Some(b_col), unpol)
    } else if tensor.is_pleochroic {
        // Uniaxial dichroic: (2*T_o + T_e) / 3. The mixing rule is explained in
        // docs/physics.md (section 3).
        let unpol = integrate_weighted(
            &weights,
            |i, _| {
                let to = transmittance(alpha_o[i], path_mm);
                let te = transmittance(alpha_e[i], path_mm);
                (2.0 * to + te) / 3.0
            },
            adaptation,
        );
        (None, unpol)
    } else {
        // Isotropic: T_o
        (None, o_col)
    };

    BodyColors {
        unpolarised: unpol_col,
        o_ray: o_col,
        e_ray: e_col,
        beta_ray: beta_col,
    }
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
    if ill.emits_no_visible_light() {
        return unlit_body_color();
    }
    body_color_from_spectra(
        t_fn,
        |lambda| ill.spectral_power(lambda),
        display_adaptation(ill),
    )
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

/// Number of 1 nm samples from 380 to 780 nm.
const VISIBLE_SAMPLES: usize = 401;

/// The illuminant times the observer at each 1 nm sample from 380 to 780 nm, and their sums
/// (the illuminant's white).
struct IlluminantWeights {
    /// `[spd * x_bar, spd * y_bar, spd * z_bar]` per sample.
    samples: [[f64; 3]; VISIBLE_SAMPLES],
    /// The sample sums, in wavelength order.
    white: [f64; 3],
}

/// Tabulates `spd(lambda)` times the CIE 1931 observer from 380 to 780 nm.
fn illuminant_weights(spd: impl Fn(f64) -> f64) -> IlluminantWeights {
    let mut samples = [[0.0; 3]; VISIBLE_SAMPLES];
    let mut white = [0.0; 3];
    for (slot, wavelength_i) in samples.iter_mut().zip(380..=780) {
        let lambda = f64::from(wavelength_i);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the CMF table is evaluated in f32; wavelengths are 380..780 nm"
        )]
        let cmf = cie_1931_cmf(lambda as f32);
        let s = spd(lambda);
        *slot = [
            s * f64::from(cmf[0]),
            s * f64::from(cmf[1]),
            s * f64::from(cmf[2]),
        ];
        white[0] += slot[0];
        white[1] += slot[1];
        white[2] += slot[2];
    }
    IlluminantWeights { samples, white }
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

        sum_x += t * sample[0];
        sum_y += t * sample[1];
        sum_z += t * sample[2];
    }

    let [white_x, white_y, white_z] = weights.white;
    // An illuminant with no luminance (all zero, negative or NaN) has no white to normalise by.
    if white_y.is_nan() || white_y <= 1e-12 {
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
#[must_use]
pub fn body_color_from_spectra(
    t_fn: impl Fn(f64) -> f64,
    spd: impl Fn(f64) -> f64,
    display_adaptation: Option<Vec3>,
) -> BodyColor {
    integrate_weighted(
        &illuminant_weights(spd),
        |_, lambda| t_fn(lambda),
        display_adaptation,
    )
}

/// XYZ as displayed on an sRGB (D65) screen: with an adaptation scale the renderer's own
/// Bradford von Kries white balance is applied (the Incandescent preset for 3200 K); without
/// one (D65, the UV lines: no white point to adapt from) the XYZ is shown as it is.
fn display_xyz(xyz: [f64; 3], adaptation: Option<Vec3>) -> [f64; 3] {
    let Some(scale) = adaptation else {
        return xyz;
    };
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the renderer's white balance works in f32; XYZ values are in the normal float range"
    )]
    let adapted_input = Vec3::new(xyz[0] as f32, xyz[1] as f32, xyz[2] as f32);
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
            (KAPPA * t + 16.0) / 116.0
        }
    }

    let xr = f(xyz[0] / white[0].max(1e-9));
    let yr = f(xyz[1] / white[1].max(1e-9));
    let zr = f(xyz[2] / white[2].max(1e-9));

    let l = 116.0 * yr - 16.0;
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

    let r = srgb_to_linear(srgb[0].clamp(0.0, 1.0));
    let g = srgb_to_linear(srgb[1].clamp(0.0, 1.0));
    let b = srgb_to_linear(srgb[2].clamp(0.0, 1.0));

    let x = 0.4124564 * r + 0.3575761 * g + 0.1804375 * b;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = 0.0193339 * r + 0.1191920 * g + 0.9503041 * b;

    let d65_white = [0.95047, 1.0, 1.08883];
    xyz_to_lab([x, y, z], d65_white)
}

/// Converts CIE XYZ to sRGB and checks whether it fell out of gamut.
fn xyz_to_srgb(xyz: [f64; 3]) -> ([u8; 3], bool) {
    const GAMUT_EPS: f32 = 1e-3;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the encoded value is clamped to 0..=1 and scaled by 255, so the rounded value is 0..=255"
    )]
    fn to_byte(encoded: f32) -> u8 {
        (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
    }
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the colour-space conversion works in f32; XYZ values are in the normal float range"
    )]
    let v = Vec3::new(xyz[0] as f32, xyz[1] as f32, xyz[2] as f32);
    let raw = ColorSpace::Srgb.xyz_to_linear(v);
    let out_of_gamut = raw.x < -GAMUT_EPS
        || raw.y < -GAMUT_EPS
        || raw.z < -GAMUT_EPS
        || raw.x > 1.0 + GAMUT_EPS
        || raw.y > 1.0 + GAMUT_EPS
        || raw.z > 1.0 + GAMUT_EPS;

    let bounded = project_to_gamut_bounded(v, ColorSpace::Srgb, 1.0);
    let r = to_byte(TransferFunction::Srgb.encode(bounded.x));
    let g = to_byte(TransferFunction::Srgb.encode(bounded.y));
    let b = to_byte(TransferFunction::Srgb.encode(bounded.z));

    ([r, g, b], out_of_gamut)
}

/// CIEDE2000 color difference between two L*a*b* colors (Sharma, Wu, Dalal 2005).
///
/// Uses the parametric weights `k_L = k_C = k_H = 1`.
#[must_use]
pub fn delta_e_2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let [l, c, h, r_t] = delta_e_2000_terms(lab1, lab2);
    (l * l + c * c + h * h + r_t * c * h).sqrt()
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

    let c1_ab = (a1 * a1 + b1 * b1).sqrt();
    let c2_ab = (a2 * a2 + b2 * b2).sqrt();
    let c_bar_ab = f64::midpoint(c1_ab, c2_ab);

    let c_bar_ab_7 = c_bar_ab.powi(7);
    let g = 0.5 * (1.0 - (c_bar_ab_7 / (c_bar_ab_7 + 25.0_f64.powi(7))).sqrt());

    let a1_prime = (1.0 + g) * a1;
    let a2_prime = (1.0 + g) * a2;

    let c1_prime = (a1_prime * a1_prime + b1 * b1).sqrt();
    let c2_prime = (a2_prime * a2_prime + b2 * b2).sqrt();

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

    let t = 1.0 - 0.17 * (h_bar_prime - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_bar_prime).to_radians().cos()
        + 0.32 * (3.0 * h_bar_prime + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_bar_prime - 63.0).to_radians().cos();

    let delta_theta = 30.0 * (-(((h_bar_prime - 275.0) / 25.0).powi(2))).exp();
    let c_bar_prime_7 = c_bar_prime.powi(7);
    let r_c = 2.0 * (c_bar_prime_7 / (c_bar_prime_7 + 25.0_f64.powi(7))).sqrt();

    let l_bar_minus_50_sq = (l_bar_prime - 50.0).powi(2);
    let s_l = 1.0 + (0.015 * l_bar_minus_50_sq) / (20.0 + l_bar_minus_50_sq).sqrt();
    let s_c = 1.0 + 0.045 * c_bar_prime;
    let s_h = 1.0 + 0.015 * c_bar_prime * t;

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
    [
        l,
        0.5 * (r_t * h) + c,
        h * (1.0 - 0.25 * r_t * r_t).max(0.0).sqrt(),
    ]
}

/// CIE L*C*h(ab) to L*a*b*: `h` in degrees.
#[must_use]
pub fn lch_to_lab(lch: [f64; 3]) -> [f64; 3] {
    let h = lch[2].to_radians();
    [lch[0], lch[1] * h.cos(), lch[1] * h.sin()]
}

/// CIE L*a*b* to L*C*h(ab): `h` in degrees in `[0, 360)` (0 for a neutral colour).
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
    let bands = crate::optics::absorption::body_color_bands(*amplitudes);
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the absorption bands are evaluated in f32; wavelengths are 380..780 nm"
    )]
    let alpha = |lambda: f64| -> f64 {
        f64::from(bands.iter().map(|b| b.evaluate(lambda as f32)).sum::<f32>())
    };
    paths_mm
        .iter()
        .map(|&path| {
            let c = body_color(alpha, path, Illuminant::D65);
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
mod tests {
    use super::*;

    #[test]
    fn ciede2000_identical_is_zero() {
        let lab = [50.0, 10.0, -20.0];
        assert_eq!(delta_e_2000(lab, lab), 0.0);
    }

    #[test]
    fn ciede2000_sharma_2005_full_test_set() {
        // (L1, a1, b1, L2, a2, b2, dE00): Sharma, Wu, Dalal (2005), Table 1, pairs 1-34.
        const SHARMA: [[f64; 7]; 34] = [
            [50.0, 2.6772, -79.7751, 50.0, 0.0, -82.7485, 2.0425],
            [50.0, 3.1571, -77.2803, 50.0, 0.0, -82.7485, 2.8615],
            [50.0, 2.8361, -74.0200, 50.0, 0.0, -82.7485, 3.4412],
            [50.0, -1.3802, -84.2814, 50.0, 0.0, -82.7485, 1.0000],
            [50.0, -1.1848, -84.8006, 50.0, 0.0, -82.7485, 1.0000],
            [50.0, -0.9009, -85.5211, 50.0, 0.0, -82.7485, 1.0000],
            [50.0, 0.0, 0.0, 50.0, -1.0, 2.0, 2.3669],
            [50.0, -1.0, 2.0, 50.0, 0.0, 0.0, 2.3669],
            [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0009, 7.1792],
            [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0010, 7.1792],
            [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0011, 7.2195],
            [50.0, 2.49, -0.0010, 50.0, -2.49, 0.0012, 7.2195],
            [50.0, -0.0010, 2.49, 50.0, 0.0009, -2.49, 4.8045],
            [50.0, -0.0010, 2.49, 50.0, 0.0010, -2.49, 4.8045],
            [50.0, -0.0010, 2.49, 50.0, 0.0011, -2.49, 4.7461],
            [50.0, 2.5, 0.0, 50.0, 0.0, -2.5, 4.3065],
            [50.0, 2.5, 0.0, 73.0, 25.0, -18.0, 27.1492],
            [50.0, 2.5, 0.0, 61.0, -5.0, 29.0, 22.8977],
            [50.0, 2.5, 0.0, 56.0, -27.0, -3.0, 31.9030],
            [50.0, 2.5, 0.0, 58.0, 24.0, 15.0, 19.4535],
            [50.0, 2.5, 0.0, 50.0, 3.1736, 0.5854, 1.0000],
            [50.0, 2.5, 0.0, 50.0, 3.2972, 0.0, 1.0000],
            [50.0, 2.5, 0.0, 50.0, 1.8634, 0.5757, 1.0000],
            [50.0, 2.5, 0.0, 50.0, 3.2592, 0.3350, 1.0000],
            [
                60.2574, -34.0099, 36.2677, 60.4626, -34.1751, 39.4387, 1.2644,
            ],
            [
                63.0109, -31.0961, -5.8663, 62.8187, -29.7946, -4.0864, 1.2630,
            ],
            [61.2901, 3.7196, -5.3901, 61.4292, 2.2480, -4.9620, 1.8731],
            [35.0831, -44.1164, 3.7933, 35.0232, -40.0716, 1.5901, 1.8645],
            [
                22.7233, 20.0904, -46.6940, 23.0331, 14.9730, -42.5619, 2.0373,
            ],
            [36.4612, 47.8580, 18.3852, 36.2715, 50.5065, 21.2231, 1.4146],
            [90.8027, -2.0831, 1.4410, 91.1528, -1.6435, 0.0447, 1.4441],
            [90.9257, -0.5406, -0.9208, 88.6381, -0.8985, -0.7239, 1.5381],
            [6.7747, -0.2908, -2.4247, 5.8714, -0.0985, -2.2286, 0.6377],
            [2.0776, 0.0795, -1.1350, 0.9033, -0.0636, -0.5514, 0.9082],
        ];
        for (i, r) in SHARMA.iter().enumerate() {
            let de = delta_e_2000([r[0], r[1], r[2]], [r[3], r[4], r[5]]);
            let de_swapped = delta_e_2000([r[3], r[4], r[5]], [r[0], r[1], r[2]]);
            assert!(
                (de - r[6]).abs() < 1e-4,
                "pair {}: expected {}, got {de}",
                i + 1,
                r[6]
            );
            assert!(
                (de - de_swapped).abs() < 1e-9,
                "pair {} not symmetric",
                i + 1
            );
            // The least-squares residual used by the solver squares to the same value.
            let res = delta_e_2000_residual([r[0], r[1], r[2]], [r[3], r[4], r[5]]);
            let n = res.iter().map(|x| x * x).sum::<f64>().sqrt();
            assert!(
                (n - de).abs() < 1e-9,
                "pair {}: residual norm {n} vs {de}",
                i + 1
            );
        }
    }

    #[test]
    fn planckian_swatch_is_adapted_to_d65_for_display_but_lab_is_under_own_white() {
        // A colorless stone under 3200 K: Lab relative to its own white is neutral and the
        // displayed sRGB is white (an un-adapted XYZ would render orange).
        let col = body_color(|_| 0.0, 5.0, Illuminant::Planckian(3200.0));
        assert!(
            col.lab[1].abs() < 0.5 && col.lab[2].abs() < 0.5,
            "{:?}",
            col.lab
        );
        assert!(
            col.srgb.iter().all(|&c| c >= 253),
            "colorless stone under 3200 K must display white, got {:?}",
            col.srgb
        );
        // The raw XYZ stays colorimetric (a 3200 K white is not the D65 white).
        assert!(
            col.xyz[0] > col.xyz[2],
            "3200 K white is orange in XYZ: {:?}",
            col.xyz
        );
        // D65 is untouched.
        assert_eq!(
            body_color(|_| 0.0, 5.0, Illuminant::D65).srgb,
            [255, 255, 255]
        );
    }

    #[test]
    fn planckian_display_matches_the_renderers_incandescent_white_balance() {
        use crate::optics::raytracer::{
            apply_von_kries_white_balance, compute_illuminant_white_balance,
        };
        let alpha = |l: f64| {
            if (560.0..620.0).contains(&l) {
                0.4
            } else {
                0.02
            }
        };
        let col = body_color(alpha, 5.0, Illuminant::Planckian(3200.0));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the renderer's white balance works in f32; XYZ values are in the normal float range"
        )]
        let xyz = Vec3::new(col.xyz[0] as f32, col.xyz[1] as f32, col.xyz[2] as f32);
        let adapted = apply_von_kries_white_balance(xyz, compute_illuminant_white_balance(3200.0));
        let (srgb, _) = xyz_to_srgb([
            f64::from(adapted.x),
            f64::from(adapted.y),
            f64::from(adapted.z),
        ]);
        assert_eq!(col.srgb, srgb);
    }

    fn colour_bits(c: &BodyColor) -> ([u64; 3], [u64; 3], [u8; 3], bool) {
        (
            c.xyz.map(f64::to_bits),
            c.lab.map(f64::to_bits),
            c.srgb,
            c.out_of_gamut,
        )
    }

    #[test]
    fn body_color_from_spectra_is_the_old_function() {
        let alpha = |l: f64| -> f64 {
            if (560.0..620.0).contains(&l) {
                0.4
            } else {
                0.02
            }
        };
        let t = |l: f64| (-alpha(l) * 5.0f64).exp();

        let planck = Illuminant::Planckian(3200.0);
        let old = body_color(alpha, 5.0, planck);
        let new = body_color_from_spectra(
            t,
            |l| planck.spectral_power(l),
            Some(compute_illuminant_white_balance(3200.0)),
        );
        assert_eq!(colour_bits(&old), colour_bits(&new));

        let old_d65 = body_color(alpha, 5.0, Illuminant::D65);
        let new_d65 = body_color_from_spectra(t, |l| Illuminant::D65.spectral_power(l), None);
        assert_eq!(colour_bits(&old_d65), colour_bits(&new_d65));
    }

    #[test]
    fn ideal_transmitter_is_white() {
        let col = body_color(|_| 0.0, 5.0, Illuminant::D65);
        assert!((col.lab[0] - 100.0).abs() < 0.1);
        assert!(col.lab[1].abs() < 0.5);
        assert!(col.lab[2].abs() < 0.5);
        assert_eq!(col.srgb, [255, 255, 255]);
        assert!(!col.out_of_gamut);
    }

    #[test]
    fn a_nan_transmittance_counts_as_opaque_and_stays_finite() {
        let col =
            body_color_transmittance(|l| if l > 550.0 { f64::NAN } else { 1.0 }, Illuminant::D65);
        assert!(col.xyz.iter().chain(&col.lab).all(|v| v.is_finite()));
    }

    #[test]
    fn an_infinite_absorption_over_no_path_is_transparent() {
        let col = body_color(|_| f64::INFINITY, 0.0, Illuminant::D65);
        assert!(col.xyz.iter().all(|v| v.is_finite()));
        assert_eq!(col.srgb, [255, 255, 255]);
    }

    #[test]
    fn the_ultraviolet_lamps_give_a_defined_black_swatch() {
        for ill in [Illuminant::UvLongWave365, Illuminant::UvShortWave254] {
            let col = body_color(|_| 0.0, 5.0, ill);
            assert_eq!(col, unlit_body_color());
        }
    }

    #[test]
    fn body_colors_match_the_single_spectrum_entry() {
        use crate::optics::absorption::AbsorptionTensor;
        let tensor = AbsorptionTensor {
            o_ray: Vec::new(),
            e_ray: Vec::new(),
            beta_ray: None,
            is_pleochroic: false,
        };
        let colors = body_colors(&tensor, 5.0, Illuminant::D65);
        let clear = body_color(|_| 0.0, 5.0, Illuminant::D65);
        assert_eq!(colour_bits(&colors.o_ray), colour_bits(&clear));
        assert_eq!(colour_bits(&colors.unpolarised), colour_bits(&clear));
    }

    #[test]
    fn an_illuminant_without_luminance_gives_the_unlit_swatch() {
        let col = body_color_from_spectra(|_| 1.0, |_| 0.0, None);
        assert_eq!(col, unlit_body_color());
    }

    #[test]
    fn a_nan_path_is_opaque_black_with_a_finite_lab() {
        let col = body_color(|_| 0.1, f64::NAN, Illuminant::D65);
        assert_eq!(col.srgb, [0, 0, 0]);
        assert!(col.xyz.iter().chain(&col.lab).all(|v| v.is_finite()));
    }

    #[test]
    fn a_narrow_green_transmittance_is_out_of_the_srgb_gamut() {
        let col = body_color_transmittance(
            |l| {
                if (515.0..=525.0).contains(&l) {
                    1.0
                } else {
                    0.0
                }
            },
            Illuminant::D65,
        );
        assert!(col.out_of_gamut, "{col:?}");
    }

    #[test]
    fn total_absorber_is_black() {
        let col = body_color(|_| 1000.0, 5.0, Illuminant::D65);
        assert!(col.lab[0] < 0.1);
        assert_eq!(col.srgb, [0, 0, 0]);
    }

    #[test]
    fn planckian_illuminant_runs() {
        let col = body_color(|_| 0.0, 5.0, Illuminant::Planckian(3200.0));
        assert!((col.lab[0] - 100.0).abs() < 0.1);
    }

    #[test]
    fn lch_lab_round_trip_and_hue_range() {
        for lab in [[50.0, 20.0, -30.0], [70.0, -40.0, 10.0], [30.0, 0.0, 0.0]] {
            let back = lch_to_lab(lab_to_lch(lab));
            for k in 0..3 {
                assert!((back[k] - lab[k]).abs() < 1e-9, "{lab:?} -> {back:?}");
            }
        }
        let lch = lab_to_lch([50.0, 0.0, -10.0]);
        assert!((lch[2] - 270.0).abs() < 1e-9 && (lch[1] - 10.0).abs() < 1e-9);
        assert_eq!(lab_to_lch([50.0, 0.0, 0.0])[2], 0.0);
    }

    #[test]
    fn swatches_darken_with_path_and_clear_is_white() {
        let s = body_color_swatches(&[0.0, 0.0, 0.0, 0.0, 0.1, 0.3, 0.2], &[3.0, 5.0, 10.0]);
        assert_eq!(s.len(), 3);
        let lum = |c: &[f32; 3]| c[0] + c[1] + c[2];
        assert!(lum(&s[0]) > lum(&s[1]) && lum(&s[1]) > lum(&s[2]));
        assert_eq!(
            body_color_swatches(&[0.0; 7], &[5.0]),
            vec![[1.0, 1.0, 1.0]]
        );
    }

    #[test]
    fn srgb_to_lab_pure_white() {
        let lab = srgb_to_lab([1.0, 1.0, 1.0]);
        assert!((lab[0] - 100.0).abs() < 0.1);
        assert!(lab[1].abs() < 0.5);
        assert!(lab[2].abs() < 0.5);
    }
}
