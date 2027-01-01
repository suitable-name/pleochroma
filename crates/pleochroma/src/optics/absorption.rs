/// Beer–Lambert transmittance for a homogeneous body-color path.
///
/// Coefficient and length use reciprocal units (normally mm⁻¹ and mm). Unknown values
/// propagate as NaN. A non-positive coefficient or path is clear, including the case of
/// positive infinity over zero length. Positive infinite optical depth is opaque.
#[inline]
pub(crate) fn body_transmittance(alpha: f64, path: f64) -> f64 {
    #[cfg(test)]
    crate::color::body_color::work::record(crate::color::body_color::work::Work::Exponential);
    if alpha.is_nan() || path.is_nan() {
        return f64::NAN;
    }
    if alpha <= 0.0 || path <= 0.0 {
        return 1.0;
    }
    (-alpha * path).exp()
}

/// Domain in which an [`AbsorptionBand`] is Gaussian.
///
/// Chromophore bands are broadened by vibronic coupling and sit closer to Gaussian in
/// photon energy (wavenumber) than in wavelength; the two agree only for narrow bands.
/// Papers cite widths in cm^-1 or eV, which a wavelength-domain Gaussian cannot take
/// without distorting the line shape. The energy domain lets a band keep its source units.
///
/// Defaults to [`Self::GaussianWavelength`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BandShape {
    /// Gaussian in wavelength (nm): `peak * exp(-0.5 * ((lambda_nm - center_nm) /
    /// width_nm)^2)`, with `width_nm` a standard deviation in nanometers.
    #[default]
    GaussianWavelength,
    /// Gaussian in wavenumber (cm^-1), i.e. in photon energy: `peak * exp(-0.5 *
    /// ((nu - nu0) / width_nm)^2)` with `nu = 1e7 / lambda_nm` and `nu0 = 1e7 /
    /// center_nm`. Here [`width_nm`](AbsorptionBand::width_nm) is a standard deviation in
    /// cm^-1. The field keeps its name so the GPU band encoding is unchanged; use
    /// [`AbsorptionBand::energy`] to build such a band.
    GaussianEnergy,
}

/// A single Gaussian absorption band of a chromophore electronic transition.
///
/// The band adds to the absorption coefficient as a function of wavelength, or of photon
/// energy for [`BandShape::GaussianEnergy`]. Peak wavelength, width and peak intensity match
/// how chromophore data is published, and evaluation is cheap per channel in the ray loop.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AbsorptionBand {
    /// Band centre wavelength, nanometers.
    pub center_nm: f32,
    /// Gaussian width (standard deviation): nanometers for
    /// [`BandShape::GaussianWavelength`], cm^-1 for [`BandShape::GaussianEnergy`] -- see
    /// [`BandShape`]'s own doc comment.
    ///
    /// The name is historical: for an energy band the value is a standard deviation in
    /// wavenumbers, never a full width at half maximum and never nanometers. [`Self::energy`]
    /// takes the FWHM (the form papers publish) and stores `fwhm / 2.35482` here; stored band
    /// rows (`width_nm` in the color-variant files) and the GPU band encoding hold this same
    /// sigma, so the field keeps its name to keep both formats.
    pub width_nm: f32,
    /// Peak absorption coefficient at `center_nm`.
    pub peak: f32,
    /// Which domain this band is Gaussian in. Defaults to
    /// [`BandShape::GaussianWavelength`] via [`Self::new`].
    pub shape: BandShape,
}

impl AbsorptionBand {
    /// Builds a wavelength-domain band, the default [`BandShape`].
    #[must_use]
    pub const fn new(center_nm: f32, width_nm: f32, peak: f32) -> Self {
        Self {
            center_nm,
            width_nm,
            peak,
            shape: BandShape::GaussianWavelength,
        }
    }

    /// Builds an energy-domain band from a center wavelength in nanometers and a FULL WIDTH
    /// AT HALF MAXIMUM in cm^-1 (`fwhm_cm_inv`), the form chromophore papers usually publish.
    /// The standard deviation follows from `fwhm = 2 * sqrt(2 * ln(2)) * sigma`.
    ///
    /// # Converting an existing wavelength-domain width instead
    ///
    /// For a wavelength-domain standard deviation `sigma_lambda` (nm) at `center_nm`, the
    /// first-order equivalent energy-domain standard deviation is:
    ///
    /// ```text
    /// sigma_nu (cm^-1) ~= sigma_lambda (nm) * 1e7 / center_nm^2
    /// ```
    ///
    /// This holds only for `sigma_lambda << center_nm`. Set the fields directly when a raw
    /// energy-domain sigma is already known.
    #[must_use]
    pub const fn energy(center_nm: f32, fwhm_cm_inv: f32, peak: f32) -> Self {
        // fwhm = 2*sqrt(2*ln(2))*sigma  =>  sigma = fwhm / (2*sqrt(2*ln(2))).
        const FWHM_TO_SIGMA: f32 = 2.354_82; // 2*sqrt(2*ln(2))
        Self {
            center_nm,
            width_nm: fwhm_cm_inv / FWHM_TO_SIGMA,
            peak,
            shape: BandShape::GaussianEnergy,
        }
    }

    /// This band's own contribution to the absorption coefficient at `lambda_nm`.
    ///
    /// Precondition: `width_nm` is finite and above 0 (enforced by material validation in
    /// `materials/variants/validate.rs`); 0 gives NaN at the centre.
    #[must_use]
    pub fn evaluate(&self, lambda_nm: f32) -> f32 {
        self.peak * self.exponent(lambda_nm).exp()
    }

    /// The argument of the exponential in [`Self::evaluate`] at `lambda_nm`: the band's
    /// contribution is `peak * exp(exponent)`.
    ///
    /// Callers that evaluate several wavelengths at once take the exponential of the eight
    /// exponents together.
    ///
    /// Precondition: `width_nm` is finite and above 0 (enforced by material validation in
    /// `materials/variants/validate.rs`); 0 gives NaN at the centre.
    #[must_use]
    pub const fn exponent(&self, lambda_nm: f32) -> f32 {
        match self.shape {
            BandShape::GaussianWavelength => {
                let t = (lambda_nm - self.center_nm) / self.width_nm;
                -0.5 * t * t
            }
            BandShape::GaussianEnergy => {
                // Wavenumber difference `nu - nu0 = 1e7 * (center_nm - lambda_nm) /
                // (lambda_nm * center_nm)`: one division of a well-conditioned value. The
                // two-reciprocal form cancels catastrophically in f32, and a GPU `/` is only
                // 2.5 ULP accurate, so the CPU and WGSL results would diverge. Matches the
                // `band.shape == 1u` branch of `spectral_absorption` op for op.
                let delta_nm = self.center_nm - lambda_nm;
                let nu_diff = 1.0e7 * delta_nm / (lambda_nm * self.center_nm);
                let t = nu_diff / self.width_nm;
                -0.5 * t * t
            }
        }
    }
}

#[cfg(test)]
mod band_shape_tests {
    use super::*;

    /// `new` builds the wavelength-domain shape, so existing band data keeps its meaning.
    #[test]
    fn new_defaults_to_gaussian_wavelength() {
        let band = AbsorptionBand::new(550.0, 20.0, 2.0);
        assert_eq!(band.shape, BandShape::GaussianWavelength);
    }

    /// An energy-domain band is symmetric in wavenumber, not wavelength. Points equally
    /// spaced in `nu` around `nu0` are unequally spaced in lambda, by the leading-order gap
    /// `2 * delta_nu^2 * 1e7 / nu0^3` (about 0.056 nm for `center_nm = 500`,
    /// `delta_nu = 150`). The f64 reference itself differs by ~3e-6 between the two
    /// points, so the response bound is `5e-6`, not exact equality.
    #[test]
    fn energy_domain_band_is_symmetric_in_wavenumber_not_wavelength() {
        let center_nm = 500.0f32;
        let band = AbsorptionBand::energy(center_nm, 400.0, 1.0);
        let nu0 = 1.0e7 / center_nm;
        let delta_nu = 150.0f32; // cm^-1
        let lambda_plus = 1.0e7 / (nu0 + delta_nu);
        let lambda_minus = 1.0e7 / (nu0 - delta_nu);

        // Equidistant in wavenumber: near-identical response within the bound above.
        let response_plus = band.evaluate(lambda_plus);
        let response_minus = band.evaluate(lambda_minus);
        assert!(
            (response_plus - response_minus).abs() < 5e-6,
            "wavenumber-symmetric points must give near-equal response (got {response_plus} vs \
             {response_minus})"
        );

        // The wavelength asymmetry is real but small; its size follows from the curvature.
        let actual_asymmetry_nm =
            ((lambda_plus - center_nm).abs() - (center_nm - lambda_minus).abs()).abs();
        let leading_order_asymmetry_nm = 2.0 * delta_nu * delta_nu * 1.0e7 / (nu0 * nu0 * nu0);
        assert!(
            (actual_asymmetry_nm - leading_order_asymmetry_nm).abs()
                < 0.05 * leading_order_asymmetry_nm,
            "wavelength asymmetry ({actual_asymmetry_nm} nm) must match the leading-order \
             estimate derived from this band's own center_nm/delta_nu \
             ({leading_order_asymmetry_nm} nm) to within 5%"
        );

        // Still a small fraction of center_nm: the near-center Taylor regime holds.
        assert!(
            actual_asymmetry_nm < 0.001 * center_nm,
            "test premise: the wavelength asymmetry ({actual_asymmetry_nm} nm) must stay a \
             tiny fraction of center_nm ({center_nm} nm) for the near-center approximation \
             above to hold"
        );
    }

    /// At the band center, both shapes must agree exactly: `lambda_nm == center_nm`
    /// gives `t == 0.0` for either formula (`nu == nu0` too), so both collapse to
    /// exactly `peak`.
    #[test]
    fn both_shapes_agree_at_band_center() {
        let wavelength_band = AbsorptionBand::new(620.0, 30.0, 1.5);
        let energy_band = AbsorptionBand::energy(620.0, 200.0, 1.5);
        assert_eq!(wavelength_band.evaluate(620.0), 1.5);
        assert!(
            (energy_band.evaluate(620.0) - 1.5).abs() < 1e-6,
            "energy-domain band must also read exactly `peak` at its own center"
        );
    }

    /// An energy band stores a wavenumber sigma, `fwhm / 2.35482`, and the stored
    /// row of the verdelite variant (`width_nm = 928.3` at 711.4 nm) is that sigma of the
    /// built-in Tourmaline's FWHM of 2186 cm^-1, so the convention is applied once, not twice.
    /// The half-maximum point lies half a FWHM from the centre in wavenumber.
    #[test]
    fn an_energy_band_stores_the_sigma_of_its_fwhm_once() {
        /// Half the FWHM of 2186 cm^-1, exactly.
        const HALF_FWHM_CM_INV: f32 = 1_093.0;
        let band = AbsorptionBand::energy(711.4, 2_186.0, 1.0);
        assert!(
            (band.width_nm - 928.3).abs() < 0.05,
            "sigma {}",
            band.width_nm
        );
        let nu0 = 1.0e7 / 711.4;
        let half_maximum_nm = 1.0e7 / (nu0 + HALF_FWHM_CM_INV);
        assert!(
            (band.evaluate(half_maximum_nm) - 0.5).abs() < 2e-3,
            "half maximum {}",
            band.evaluate(half_maximum_nm)
        );
    }

    /// The sign of the width does not matter: `t * t` is the same for `+w` and `-w`.
    #[test]
    fn a_negative_width_evaluates_like_the_positive_one() {
        for shape in [BandShape::GaussianWavelength, BandShape::GaussianEnergy] {
            let positive = AbsorptionBand {
                center_nm: 560.0,
                width_nm: 25.0,
                peak: 1.0,
                shape,
            };
            let negative = AbsorptionBand {
                width_nm: -25.0,
                ..positive
            };
            for lambda in [450.0_f32, 520.0, 560.0, 600.0, 700.0] {
                assert_eq!(
                    positive.evaluate(lambda).to_bits(),
                    negative.evaluate(lambda).to_bits(),
                    "{shape:?} at {lambda} nm"
                );
            }
        }
    }

    /// The exponent of an energy band at its own center, evaluated at compile time
    /// (`exponent` is a `const fn`).
    const EXPONENT_AT_CENTER: f32 = AbsorptionBand::energy(620.0, 1_500.0, 0.7).exponent(620.0);

    /// The exponent is the Gaussian argument of each shape, written out
    /// here, and `evaluate` is `peak * exp(argument)` with the argument taken from this test's own
    /// expression (the WGSL-shaped reference), not from `exponent`; both bit for bit. `exponent`
    /// is a `const fn`, which `EXPONENT_AT_CENTER` checks at compile time.
    #[test]
    fn the_band_exponent_reproduces_evaluate() {
        assert_eq!(EXPONENT_AT_CENTER.to_bits(), (-0.0_f32).to_bits());
        let wavelength_band = AbsorptionBand::new(550.0, 20.0, 2.0);
        let energy_band = AbsorptionBand::energy(620.0, 1_500.0, 0.7);
        assert_eq!(wavelength_band.shape, BandShape::GaussianWavelength);
        assert_eq!(energy_band.shape, BandShape::GaussianEnergy);
        // The energy band's standard deviation in cm^-1, as `AbsorptionBand::energy` derives it.
        let sigma_cm_inv = 1_500.0_f32 / 2.354_82;
        for step in 0..=400u16 {
            let lambda = f32::from(step) + 380.0;
            let t = (lambda - 550.0) / 20.0;
            let wavelength_argument = -0.5 * t * t;
            assert_eq!(
                wavelength_band.exponent(lambda).to_bits(),
                wavelength_argument.to_bits(),
                "wavelength band at {lambda} nm"
            );
            assert_eq!(
                wavelength_band.evaluate(lambda).to_bits(),
                (2.0_f32 * wavelength_argument.exp()).to_bits(),
                "wavelength band evaluate at {lambda} nm"
            );
            let t = (1.0e7 * (620.0 - lambda) / (lambda * 620.0)) / sigma_cm_inv;
            let energy_argument = -0.5 * t * t;
            assert_eq!(
                energy_band.exponent(lambda).to_bits(),
                energy_argument.to_bits(),
                "energy band at {lambda} nm"
            );
            assert_eq!(
                energy_band.evaluate(lambda).to_bits(),
                (0.7_f32 * energy_argument.exp()).to_bits(),
                "energy band evaluate at {lambda} nm"
            );
        }
    }

    /// Converting a wavelength-domain band's width to the energy domain via the
    /// documented `sigma_nu ~= sigma_lambda * 1e7 / center_nm^2` formula must agree with
    /// the original wavelength-domain band to within 1% NEAR the center (a first-order
    /// Taylor approximation, so this is not exact away from the peak).
    #[test]
    fn converted_energy_width_agrees_with_wavelength_width_near_center() {
        let center_nm = 550.0f32;
        let sigma_lambda = 20.0f32;
        let peak = 2.0f32;
        let wavelength_band = AbsorptionBand::new(center_nm, sigma_lambda, peak);

        let sigma_nu = sigma_lambda * 1.0e7 / (center_nm * center_nm);
        let energy_band = AbsorptionBand {
            center_nm,
            width_nm: sigma_nu,
            peak,
            shape: BandShape::GaussianEnergy,
        };

        // "Near center": a small offset relative to the band width.
        let probe_nm = center_nm + 2.0;
        let expected = wavelength_band.evaluate(probe_nm);
        let actual = energy_band.evaluate(probe_nm);
        assert!(
            (actual - expected).abs() < 0.01 * expected,
            "converted energy-domain width must agree with the wavelength-domain band to \
             within 1% near center (expected {expected}, got {actual})"
        );
    }
}

/// A gem material's absorption spectrum, expressed as a sum of Gaussian
/// [`AbsorptionBand`]s, one set per birefringent eigenmode (ordinary / extraordinary).
///
/// Gem color comes from narrow electronic transitions of transition-metal chromophores
/// (Cr3+, Fe2+/Ti4+, etc.). Three wide, fixed lobes on the sRGB primaries cannot form a
/// transmission window between two absorption peaks, e.g. ruby's red window, whatever the
/// RGB triple. The cited band sets per species are in `materials::GemMaterial::all_materials`.
///
/// `o_ray`/`e_ray` are separate band sets so each eigenmode absorbs independently.
///
/// `beta_ray` is an optional third band set for genuinely biaxial (trichroic) materials,
/// with three distinct principal absorption coefficients. `None` is the two-set uniaxial
/// representation used by `isotropic` and `uniaxial` materials.
/// Naming: `o_ray` -> `n_alpha`, `beta_ray` -> `n_beta`, `e_ray` -> `n_gamma`; see
/// `birefringence::AbsorptionTensor3::biaxial` for the world axis of each.
///
/// A tensor read through serde goes through [`Self::from_parts`], so `is_pleochroic` is `true`
/// whenever the band sets differ or `beta_ray` is present, whatever the stored flag says.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "AbsorptionTensorRaw")]
pub struct AbsorptionTensor {
    /// Absorption bands for the ordinary ray (uniaxial) / the `n_alpha` principal
    /// direction (biaxial, when `beta_ray` is `Some`).
    pub o_ray: Vec<AbsorptionBand>,
    /// Absorption bands for the extraordinary ray (uniaxial) / the `n_gamma` principal
    /// direction (biaxial, when `beta_ray` is `Some`).
    pub e_ray: Vec<AbsorptionBand>,
    /// The third, `n_beta`, principal direction's absorption bands, for a genuinely
    /// biaxial (trichroic) material; `None` for uniaxial/isotropic materials and for
    /// biaxial materials still using the two-set approximation. See [`Self::biaxial`].
    /// A `beta_ray` is read only on a biaxial host (`biaxial_delta_beta_alpha`);
    /// `GemMaterial::validate` refuses it on any other.
    pub beta_ray: Option<Vec<AbsorptionBand>>,
    /// The stored bit. `true` marks a tensor that is treated per axis even while its band sets
    /// are equal (made with [`Self::uniaxial`] or [`Self::biaxial`]). Read it only through
    /// [`Self::pleochroic`]; the bit alone can disagree with the band sets.
    pub is_pleochroic: bool,
}

/// The stored fields of an [`AbsorptionTensor`], in the same order, before the flag is derived.
#[derive(serde::Deserialize)]
struct AbsorptionTensorRaw {
    o_ray: Vec<AbsorptionBand>,
    e_ray: Vec<AbsorptionBand>,
    beta_ray: Option<Vec<AbsorptionBand>>,
    is_pleochroic: bool,
}

impl From<AbsorptionTensorRaw> for AbsorptionTensor {
    fn from(raw: AbsorptionTensorRaw) -> Self {
        Self::from_parts(raw.o_ray, raw.e_ray, raw.beta_ray, raw.is_pleochroic)
    }
}

impl AbsorptionTensor {
    /// A tensor of the given band sets whose `is_pleochroic` is `stored_flag`, forced to `true`
    /// when the sets differ or `beta_ray` is present (a tensor with different rays that claimed
    /// to be non-pleochroic would be read as the `o_ray` alone by some consumers and as both rays
    /// by others). The single place the flag is made to agree with the data; serde reads through
    /// it.
    #[must_use]
    pub fn from_parts(
        o_ray: Vec<AbsorptionBand>,
        e_ray: Vec<AbsorptionBand>,
        beta_ray: Option<Vec<AbsorptionBand>>,
        stored_flag: bool,
    ) -> Self {
        let is_pleochroic = stored_flag || beta_ray.is_some() || o_ray != e_ray;
        Self {
            o_ray,
            e_ray,
            beta_ray,
            is_pleochroic,
        }
    }

    /// Whether the eigenmodes absorb differently: the stored `is_pleochroic` bit, or band sets
    /// that differ, or a `beta_ray`. Every consumer asks this, never the field.
    #[must_use]
    pub fn pleochroic(&self) -> bool {
        self.is_pleochroic || self.beta_ray.is_some() || self.o_ray != self.e_ray
    }

    /// Whether any principal axis has a band, including a band with zero peak.
    #[must_use]
    pub fn has_bands(&self) -> bool {
        !self.o_ray.is_empty()
            || !self.e_ray.is_empty()
            || self
                .beta_ray
                .as_ref()
                .is_some_and(|bands| !bands.is_empty())
    }

    /// A non-pleochroic material: the same band set applies to both eigenmodes (also
    /// used for isotropic/cubic materials, which have no o-ray/e-ray distinction).
    ///
    /// An empty `Vec` (the three colorless built-ins: Diamond, Moissanite, Cubic
    /// Zirconia) means zero absorption at every wavelength.
    #[must_use]
    pub fn isotropic(bands: Vec<AbsorptionBand>) -> Self {
        Self {
            o_ray: bands.clone(),
            e_ray: bands,
            beta_ray: None,
            is_pleochroic: false,
        }
    }

    /// A dichroic uniaxial material: separate ordinary-ray and extraordinary-ray band
    /// sets, no independent `beta_ray` (see [`Self`]'s doc comment).
    #[must_use]
    pub const fn uniaxial(o: Vec<AbsorptionBand>, e: Vec<AbsorptionBand>) -> Self {
        Self {
            o_ray: o,
            e_ray: e,
            beta_ray: None,
            is_pleochroic: true,
        }
    }

    /// A genuinely biaxial (trichroic) material: three independent band sets, one per
    /// principal direction. `alpha`/`beta`/`gamma` map to `o_ray`/`beta_ray`/`e_ray`
    /// respectively -- see [`Self`]'s doc comment for the world-axis convention.
    ///
    /// Degenerate case: `alpha == beta` produces a tensor identical to
    /// <code>[Self::uniaxial](alpha, gamma)</code> at every wavelength, since `beta_ray` then
    /// holds the same data as `o_ray` -- no special-cased collapse needed.
    #[must_use]
    pub const fn biaxial(
        alpha: Vec<AbsorptionBand>,
        beta: Vec<AbsorptionBand>,
        gamma: Vec<AbsorptionBand>,
    ) -> Self {
        Self {
            o_ray: alpha,
            e_ray: gamma,
            beta_ray: Some(beta),
            is_pleochroic: true,
        }
    }

    /// The same tensor with every band's peak multiplied by `factor`: a stone with `factor`
    /// times the chromophore concentration (absorption is linear in it), the shapes, centres
    /// and widths unchanged.
    ///
    /// The built-in materials use it for strength calibration, so each fitted band set stays
    /// as measured and the factor reads as one number in the entry.
    #[must_use]
    pub fn scaled(mut self, factor: f32) -> Self {
        for band in self
            .o_ray
            .iter_mut()
            .chain(self.e_ray.iter_mut())
            .chain(self.beta_ray.iter_mut().flatten())
        {
            band.peak *= factor;
        }
        self
    }
}

/// Builds a 3-band absorption set from an `[R, G, B]` peak-coefficient triple, using
/// band centres 620/540/450 nm, widths 55/45/45 nm.
///
/// Kept `pub` because
/// [`materials::GemMaterial::new_custom`](crate::optics::materials::GemMaterial::new_custom)
/// calls it for user-authored materials, where a plain `[R, G, B]` triple is the right input
/// since there is no chromophore spectroscopy to cite.
///
/// The three bands add as independent contributions, as real absorption spectra do, so
/// overlapping bands compound rather than blend.
#[must_use]
pub fn legacy_rgb_bands(rgb: [f32; 3]) -> Vec<AbsorptionBand> {
    vec![
        AbsorptionBand::new(620.0, 55.0, rgb[0]),
        AbsorptionBand::new(540.0, 45.0, rgb[1]),
        AbsorptionBand::new(450.0, 45.0, rgb[2]),
    ]
}

/// The fixed seven-band basis of the L*C*h body-color editor.
///
/// `(centre_nm, width_nm)` of seven wavelength-domain Gaussians (width is the standard
/// deviation, as for [`AbsorptionBand::new`]) spaced 40 nm apart across the visible range.
/// Seven leaves one of the GPU's `MAX_ABSORPTION_BANDS` (8) slots free.
pub const BODY_COLOR_BASIS_NM: [(f32, f32); 7] = [
    (420.0, 55.0),
    (460.0, 45.0),
    (500.0, 45.0),
    (540.0, 45.0),
    (580.0, 45.0),
    (620.0, 45.0),
    (660.0, 55.0),
];

/// Builds the absorption bands of [`BODY_COLOR_BASIS_NM`] for `amplitudes_per_mm` (peak
/// absorption coefficient per millimetre of each basis band).
///
/// Bands whose amplitude is zero (or negative / not finite) are left out, so an all-zero set
/// is the empty set: it renders exactly like a colorless stone.
#[must_use]
pub fn body_color_bands(amplitudes_per_mm: [f32; 7]) -> Vec<AbsorptionBand> {
    BODY_COLOR_BASIS_NM
        .iter()
        .zip(amplitudes_per_mm)
        .filter(|(_, a)| a.is_finite() && *a > 0.0)
        .map(|(&(centre, width), a)| {
            // The energy-domain sigma directly: `AbsorptionBand::energy` would divide a FWHM by
            // 2.35482 again, so a round trip through it costs a few ULP for nothing.
            AbsorptionBand {
                center_nm: centre,
                width_nm: width * 1.0e7 / (centre * centre),
                peak: a,
                shape: BandShape::GaussianEnergy,
            }
        })
        .collect()
}

/// The stored row of an explicit clear ray: `[centre_nm, width_nm, amplitude_per_mm]` with an
/// amplitude of exactly zero.
///
/// A pleochroic stone with one clear direction stores that direction as this one row, so no band
/// set of the tensor is empty while another is not (`VariantProblem::Empty`) and the clear ray
/// is exactly zero absorption, not a faint stand-in band. It is the only zero-amplitude row a
/// row reader accepts (`usable_row`, `GemMaterial::with_body_color_bands`): every other row of
/// amplitude zero is still dropped, and older files that wrote a faint stand-in band
/// (`1e-4` per millimetre) keep loading as the ordinary band they are.
pub const CLEAR_RAY_ROW: [f32; 3] = [550.0, 1000.0, 0.0];

/// Whether `row` is the explicit clear ray row [`CLEAR_RAY_ROW`] (bit for bit).
#[must_use]
pub fn is_clear_ray_row(row: &[f32; 3]) -> bool {
    row.iter()
        .zip(CLEAR_RAY_ROW)
        .all(|(a, b)| a.to_bits() == b.to_bits())
}

/// The band of the explicit clear ray row: zero absorption, an energy band so it round-trips
/// through the row form (`width > 500`).
#[must_use]
pub const fn clear_ray_band() -> AbsorptionBand {
    AbsorptionBand {
        center_nm: CLEAR_RAY_ROW[0],
        width_nm: CLEAR_RAY_ROW[1],
        peak: CLEAR_RAY_ROW[2],
        shape: BandShape::GaussianEnergy,
    }
}

#[cfg(test)]
mod scaled_tensor_tests {
    use super::*;

    /// Every ray's peaks scale, nothing else moves, and a biaxial tensor's beta ray scales too.
    #[test]
    fn scaled_multiplies_every_peak_of_every_ray_and_nothing_else() {
        let band = |c: f32, p: f32| AbsorptionBand::energy(c, 2_000.0, p);
        let t = AbsorptionTensor::biaxial(
            vec![band(400.0, 2.0)],
            vec![band(500.0, 4.0), band(600.0, 1.0)],
            vec![band(700.0, 8.0)],
        );
        let s = t.clone().scaled(0.5);
        let peaks = |t: &AbsorptionTensor| -> Vec<f32> {
            t.o_ray
                .iter()
                .chain(t.beta_ray.iter().flatten())
                .chain(&t.e_ray)
                .map(|b| b.peak)
                .collect()
        };
        assert_eq!(peaks(&s), [1.0, 2.0, 0.5, 4.0]);
        let shape = |t: &AbsorptionTensor| -> Vec<(f32, f32, BandShape)> {
            t.o_ray
                .iter()
                .chain(t.beta_ray.iter().flatten())
                .chain(&t.e_ray)
                .map(|b| (b.center_nm, b.width_nm, b.shape))
                .collect()
        };
        assert_eq!(shape(&s), shape(&t));
        assert_eq!(s.is_pleochroic, t.is_pleochroic);
        assert_eq!(t.clone().scaled(1.0), t);
    }

    /// A tensor read from a file with different rays, or a `beta_ray`, is pleochroic whatever
    /// its stored flag says; equal rays keep the stored flag.
    #[test]
    fn a_tensor_read_from_a_file_agrees_with_its_band_sets() {
        let band = |c: f32, p: f32| AbsorptionBand::energy(c, 2_000.0, p);
        let read = |t: &AbsorptionTensor| -> AbsorptionTensor {
            toml::from_str(&toml::to_string(t).expect("serialises")).expect("reads")
        };
        let mut differing =
            AbsorptionTensor::uniaxial(vec![band(500.0, 1.0)], vec![band(600.0, 2.0)]);
        differing.is_pleochroic = false;
        assert!(read(&differing).is_pleochroic);
        let mut with_beta = AbsorptionTensor::biaxial(
            vec![band(500.0, 1.0)],
            vec![band(500.0, 1.0)],
            vec![band(500.0, 1.0)],
        );
        with_beta.is_pleochroic = false;
        assert!(read(&with_beta).is_pleochroic);
        let isotropic = AbsorptionTensor::isotropic(vec![band(500.0, 1.0)]);
        assert!(!read(&isotropic).is_pleochroic);
        let equal_but_pleochroic =
            AbsorptionTensor::uniaxial(vec![band(500.0, 1.0)], vec![band(500.0, 1.0)]);
        assert!(read(&equal_but_pleochroic).is_pleochroic);
    }

    /// `pleochroic()` follows the data, whatever the stored bit says.
    #[test]
    fn pleochroic_follows_the_data_whatever_the_stored_bit_says() {
        let band = |c: f32, p: f32| AbsorptionBand::energy(c, 2_000.0, p);
        let mut odd = AbsorptionTensor::isotropic(vec![band(500.0, 1.0)]);
        odd.e_ray = vec![band(600.0, 2.0)];
        assert!(!odd.is_pleochroic, "the stored bit is stale");
        assert!(odd.pleochroic());
        let mut beta = AbsorptionTensor::isotropic(vec![band(500.0, 1.0)]);
        beta.beta_ray = Some(vec![band(500.0, 1.0)]);
        assert!(beta.pleochroic());
        assert!(!AbsorptionTensor::isotropic(vec![band(500.0, 1.0)]).pleochroic());
        let per_axis = AbsorptionTensor::uniaxial(vec![band(500.0, 1.0)], vec![band(500.0, 1.0)]);
        assert!(per_axis.pleochroic());
    }
}

#[cfg(test)]
mod body_color_basis_tests {
    use super::*;
    use crate::{
        cast::f64_to_f32,
        color::body_color::{Illuminant, body_color},
    };

    /// `AbsorptionBand::evaluate` takes f32 nm; wavelengths are 380..=780.
    fn alpha(bands: &[AbsorptionBand]) -> impl Fn(f64) -> f64 + '_ {
        move |l| f64::from(bands.iter().map(|b| b.evaluate(f64_to_f32(l))).sum::<f32>())
    }

    #[test]
    fn all_zero_amplitudes_make_no_bands_and_render_like_an_empty_set() {
        let bands = body_color_bands([0.0; 7]);
        assert_eq!(bands, Vec::<AbsorptionBand>::new());
        let a = body_color(alpha(&bands), 5.0, Illuminant::D65);
        let none: Vec<AbsorptionBand> = Vec::new();
        let b = body_color(alpha(&none), 5.0, Illuminant::D65);
        assert_eq!(a, b);
        assert_eq!(a.srgb, [255, 255, 255]);
    }

    #[test]
    fn only_positive_finite_amplitudes_become_bands() {
        let bands = body_color_bands([0.0, 0.5, -1.0, f32::NAN, 0.0, 2.0, 0.0]);
        assert_eq!(bands.len(), 2);
        assert_eq!(bands[0].center_nm, 460.0);
        assert_eq!(bands[1].center_nm, 620.0);
        assert_eq!(bands[1].peak, 2.0);
    }

    #[test]
    fn basis_fits_the_gpu_band_budget() {
        assert!(BODY_COLOR_BASIS_NM.len() < 8);
    }
}
