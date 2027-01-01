//! The illuminant times the observer, tabulated at 1 nm: the weights every body color is
//! integrated with.

use crate::{cast::f64_to_f32, color::cie1931::cie_1931_cmf};

/// Number of 1 nm samples from 380 to 780 nm.
pub(super) const VISIBLE_SAMPLES: usize = 401;

/// The illuminant times the observer at each 1 nm sample from 380 to 780 nm, and their sums
/// (the illuminant's white).
pub(super) struct IlluminantWeights {
    /// `[spd * x_bar, spd * y_bar, spd * z_bar]` per sample.
    pub(super) samples: [[f64; 3]; VISIBLE_SAMPLES],
    /// The sample sums, in wavelength order.
    pub(super) white: [f64; 3],
}

/// An illuminant sample that is not a usable spectral power: NaN, infinite or negative.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InvalidSpectrum {
    /// The wavelength of the first bad sample, in nanometres.
    pub lambda_nm: f64,
    /// The bad sample value.
    pub value: f64,
}

impl std::fmt::Display for InvalidSpectrum {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "the illuminant spectrum is {} at {} nm (it must be finite and not negative)",
            self.value, self.lambda_nm
        )
    }
}

impl std::error::Error for InvalidSpectrum {}

/// The two factors whose product is the power of two that brings `peak` into `[1, 2)`.
///
/// A power of two scales exactly (no rounding), so the weights of a spectrum that is already
/// of ordinary size keep their bits. Two factors keep each one in the normal range for
/// subnormal and huge peaks.
fn peak_scales(peak: f64) -> (f64, f64) {
    if peak <= 0.0 {
        return (1.0, 1.0);
    }
    let exponent = crate::cast::f64_to_i32(peak.log2().floor());
    let first = -(exponent / 2);
    (2.0_f64.powi(first), 2.0_f64.powi(-exponent - first))
}

/// Tabulates `spd(lambda)` times the CIE 1931 observer from 380 to 780 nm.
///
/// The samples are divided by their maximum (as a power of two) before they are accumulated,
/// so the white cannot overflow and the color does not depend on the spectrum's scale.
/// A NaN, infinite or negative sample is an [`InvalidSpectrum`]; an all-zero spectrum
/// is valid and has no white.
pub(super) fn illuminant_weights(
    spd: impl Fn(f64) -> f64,
) -> Result<IlluminantWeights, InvalidSpectrum> {
    #[cfg(test)]
    super::work::record(super::work::Work::IlluminantWeights);
    let mut power = [0.0_f64; VISIBLE_SAMPLES];
    let mut peak = 0.0_f64;
    for (slot, wavelength_i) in power.iter_mut().zip(380..=780) {
        let lambda = f64::from(wavelength_i);
        let s = spd(lambda);
        if !s.is_finite() || s < 0.0 {
            return Err(InvalidSpectrum {
                lambda_nm: lambda,
                value: s,
            });
        }
        *slot = s;
        peak = peak.max(s);
    }
    let (scale_a, scale_b) = peak_scales(peak);
    let mut samples = [[0.0; 3]; VISIBLE_SAMPLES];
    let mut white = [0.0; 3];
    for ((slot, wavelength_i), raw) in samples.iter_mut().zip(380..=780).zip(power) {
        let lambda = f64::from(wavelength_i);
        // The CMF table is evaluated in f32; wavelengths are 380..780 nm.
        let cmf = cie_1931_cmf(f64_to_f32(lambda));
        let s = raw * scale_a * scale_b;
        *slot = [
            s * f64::from(cmf[0]),
            s * f64::from(cmf[1]),
            s * f64::from(cmf[2]),
        ];
        white[0] += slot[0];
        white[1] += slot[1];
        white[2] += slot[2];
    }
    Ok(IlluminantWeights { samples, white })
}
