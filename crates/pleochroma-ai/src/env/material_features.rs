//! Material information consumed by the analytical teacher.
//!
//! Absorption is sampled at every integer wavelength from 380 through 780 nm, the grid used by
//! `color::body_color::body_color_from_spectra` for the teacher's tone. Refraction uses the
//! D, F and C lines. The three absorption slots are not averaged: they are ordinary/alpha,
//! ordinary/beta and extraordinary/gamma, in the column order of `PrincipalFrame`. This is the
//! analytical material model, not the path tracer's spatial or stochastic physics.

use pleochroma::{
    color::principal_axes::PrincipalFrame,
    optics::{
        absorption::AbsorptionBand,
        materials::{AbsorptionUnit, CrystalSystem, GemMaterial, OpticalCharacter},
    },
    render_setup::{MaterialOverrides, apply_material_overrides},
};
use pleochroma_cut_core::{Design, ResolvedMaterial};
use serde::{Deserialize, Serialize, Serializer};
use std::sync::{Arc, OnceLock};

/// Number of wavelengths used by the teacher's tone integral, including both endpoints.
pub const MATERIAL_SPECTRUM_SAMPLES: usize = 401;
/// Five character flags, three routing flags, nine frame entries, nine indices, scale and unit.
pub const MATERIAL_HEADER_DIM: usize = 28;
/// Width of one source or target material's appended observation features.
pub const MATERIAL_FEATURE_DIM: usize = MATERIAL_HEADER_DIM + 3 * MATERIAL_SPECTRUM_SAMPLES;

const FRAME_START: usize = 8;
const INDICES_START: usize = 17;
const SCALE_INDEX: usize = 26;
const UNIT_INDEX: usize = 27;
const METRIC_LINES_NM: [f32; 3] = [589.3, 486.1, 656.3];

/// Immutable raw material samples for one resolved episode material.
///
/// The immutable capture is the cache identity: it contains the resolved spectra, oriented
/// principal frame, indices, and path scale. The cached token belongs to this capture and
/// uses the current layout's fixed transform. Clones share both raw samples and the token.
/// A serialized observation carries only the raw values, so reading a saved capture starts
/// with an empty cache. `Default` is an all-zero capture for synthetic observations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "MaterialFeaturesWire")]
pub struct MaterialFeatures {
    values: Arc<MaterialSamples>,
}

#[derive(Debug)]
struct MaterialSamples {
    raw: Box<[f32]>,
    normalized: OnceLock<Box<[f32]>>,
}

impl PartialEq for MaterialSamples {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl Serialize for MaterialSamples {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.raw.serialize(serializer)
    }
}

#[derive(Deserialize)]
struct MaterialFeaturesWire {
    values: Vec<f32>,
}

impl TryFrom<MaterialFeaturesWire> for MaterialFeatures {
    type Error = &'static str;

    fn try_from(wire: MaterialFeaturesWire) -> Result<Self, Self::Error> {
        let features = Self::from_raw(wire.values);
        features.validate()?;
        Ok(features)
    }
}

impl Default for MaterialFeatures {
    fn default() -> Self {
        Self::from_raw(vec![0.0; MATERIAL_FEATURE_DIM])
    }
}

impl MaterialFeatures {
    /// Width of a source or target material token suffix.
    pub const FEATURE_DIM: usize = MATERIAL_FEATURE_DIM;

    fn from_raw(values: Vec<f32>) -> Self {
        Self {
            values: Arc::new(MaterialSamples {
                raw: values.into_boxed_slice(),
                normalized: OnceLock::new(),
            }),
        }
    }

    /// Captures the principal frame, optical modes and full teacher absorption grid.
    ///
    /// # Errors
    /// Returns a reason if material values are non-finite or physically invalid. Invalid
    /// input is rejected before the public optics helpers' defensive clamps can hide it.
    pub fn capture(material: &GemMaterial) -> Result<Self, &'static str> {
        validate_material(material)?;
        let mut values = vec![0.0; MATERIAL_FEATURE_DIM];
        let character = match material.optical_character {
            OpticalCharacter::Isotropic => 0,
            OpticalCharacter::UniaxialPositive => 1,
            OpticalCharacter::UniaxialNegative => 2,
            OpticalCharacter::BiaxialPositive => 3,
            OpticalCharacter::BiaxialNegative => 4,
        };
        values[character] = 1.0;
        // Match color::metrics::birefringent::is_anisotropic, which routes on crystal
        // symmetry and delta, not OpticalCharacter alone.
        values[5] = flag(
            material.crystal_system != CrystalSystem::Cubic
                && material.birefringence_delta.abs() > 1e-4,
        );
        values[6] = flag(material.absorption.is_pleochroic);
        // The histogram tone path explicitly distinguishes Some(beta) from None.
        values[7] = flag(material.absorption.beta_ray.is_some());
        values[FRAME_START..INDICES_START]
            .copy_from_slice(&PrincipalFrame::of_material(material).axes().to_cols_array());
        for (slot, lambda) in METRIC_LINES_NM.into_iter().enumerate() {
            let principal = principal_indices(material, lambda)?;
            let start = INDICES_START + 3 * slot;
            values[start..start + 3].copy_from_slice(&principal);
        }
        values[SCALE_INDEX] = material.absorption_path_scale;
        values[UNIT_INDEX] = flag(material.absorption_unit == AbsorptionUnit::PerMm);
        for (axis, bands) in absorption_slots(material).into_iter().enumerate() {
            validate_absorption(bands)?;
            for (offset, wavelength) in (380_u16..=780).enumerate() {
                let absorption = absorption_sample(bands, f32::from(wavelength))?;
                values[MATERIAL_HEADER_DIM + axis * MATERIAL_SPECTRUM_SAMPLES + offset] =
                    absorption;
            }
        }
        let features = Self::from_raw(values);
        features.validate()?;
        Ok(features)
    }

    /// Validates the fixed width and values, including after deserialization.
    ///
    /// # Errors
    /// Rejects wrong dimensions, non-finite values and negative coefficients or scale.
    pub fn validate(&self) -> Result<(), &'static str> {
        let values = &self.values.raw;
        if values.len() != MATERIAL_FEATURE_DIM {
            return Err("material feature width does not match the observation layout");
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err("material features contain a non-finite value");
        }
        if values[SCALE_INDEX] < 0.0
            || values[MATERIAL_HEADER_DIM..]
                .iter()
                .any(|&value| value < 0.0)
        {
            return Err("material absorption or path scale is negative");
        }
        Ok(())
    }

    /// Returns normalized features without clipping away spectral distinctions.
    ///
    /// Indices are divided by three; nonnegative absorption and path scale use `ln(1+x)`,
    /// which keeps large optical densities finite without collapsing them to one value.
    /// Frame components and flags are already unit-scaled.
    #[must_use]
    pub fn to_feature_vector(&self) -> Vec<f32> {
        self.normalized().to_vec()
    }

    pub(super) fn normalized(&self) -> &[f32] {
        self.values.normalized.get_or_init(|| {
            let mut features = self.values.raw.clone();
            for index in &mut features[INDICES_START..SCALE_INDEX] {
                *index /= 3.0;
            }
            features[SCALE_INDEX] = features[SCALE_INDEX].ln_1p();
            for absorption in &mut features[MATERIAL_HEADER_DIM..] {
                *absorption = absorption.ln_1p();
                #[cfg(test)]
                SPECTRAL_TRANSFORMS.with(|count| count.set(count.get() + 1));
            }
            features
        })
    }
}

#[cfg(test)]
std::thread_local! {
    static SPECTRAL_TRANSFORMS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const fn flag(value: bool) -> f32 {
    if value { 1.0 } else { 0.0 }
}

pub(crate) fn absorption_slots(material: &GemMaterial) -> [&[AbsorptionBand]; 3] {
    let tensor = &material.absorption;
    [
        &tensor.o_ray,
        tensor.beta_ray.as_deref().unwrap_or(&tensor.o_ray),
        &tensor.e_ray,
    ]
}

/// Validate physical inputs before either reference evaluation or native admission.
pub(crate) fn validate_material(material: &GemMaterial) -> Result<(), &'static str> {
    let c = material
        .c_axis
        .try_normalize()
        .ok_or("material c_axis is invalid")?;
    if let Some(alpha) = material.alpha_axis {
        let alpha = alpha
            .try_normalize()
            .ok_or("material alpha_axis is invalid")?;
        if alpha.cross(c).length_squared() == 0.0 {
            return Err("material alpha_axis must differ from the c_axis");
        }
    }
    if !material.birefringence_delta.is_finite() {
        return Err("material birefringence_delta is non-finite");
    }
    if material.biaxial_delta_beta_alpha.is_some_and(|delta| {
        !delta.is_finite() || delta < 0.0 || delta > material.birefringence_delta.abs()
    }) {
        return Err("material biaxial_delta_beta_alpha is outside the principal index span");
    }
    if !material.absorption_path_scale.is_finite() || material.absorption_path_scale < 0.0 {
        return Err("material absorption_path_scale must be finite and non-negative");
    }
    if !PrincipalFrame::of_material(material).axes().is_finite() {
        return Err("material principal frame is non-finite");
    }
    for wavelength in METRIC_LINES_NM {
        principal_indices(material, wavelength)?;
    }
    Ok(())
}

pub(crate) fn validate_absorption(bands: &[AbsorptionBand]) -> Result<(), &'static str> {
    for band in bands {
        if !band.center_nm.is_finite() || band.center_nm <= 0.0 {
            return Err("band center_nm must be finite and positive");
        }
        if !band.width_nm.is_finite() || band.width_nm <= 0.0 {
            return Err("band width_nm must be finite and positive");
        }
        if !band.peak.is_finite() || band.peak < 0.0 {
            return Err("band peak must be finite and non-negative");
        }
        if band.shape == pleochroma::optics::absorption::BandShape::GaussianEnergy
            && !(1.0e7 * band.center_nm).is_finite()
        {
            return Err("band center_nm exceeds the energy profile's arithmetic range");
        }
    }
    Ok(())
}

fn principal_indices(material: &GemMaterial, lambda: f32) -> Result<[f32; 3], &'static str> {
    let base = material.dispersion.evaluate(lambda);
    if !base.is_finite() || base <= 1.0 {
        return Err("material dispersion refractive index must exceed one");
    }
    let extra = material.extraordinary_index_at(lambda, base);
    if !extra.is_finite() || extra <= 1.0 {
        return Err("material extraordinary refractive index must exceed one");
    }
    if let Some(indicatrix) = material.biaxial_indicatrix(lambda) {
        let [a, b, g] = [indicatrix.n_alpha, indicatrix.n_beta, indicatrix.n_gamma];
        if !indicatrix.axes.is_finite()
            || ![a, b, g]
                .iter()
                .all(|index| index.is_finite() && *index > 1.0)
            || a > b
            || b > g
        {
            return Err("material biaxial principal refractive indices or axes are invalid");
        }
        Ok([a, b, g])
    } else {
        Ok([base, base, extra])
    }
}

/// Validate channel sums on the face-up spectral grid without hiding non-finite values.
fn absorption_sample(bands: &[AbsorptionBand], wavelength: f32) -> Result<f32, &'static str> {
    let alpha = bands
        .iter()
        .map(|band| band.evaluate(wavelength))
        .sum::<f32>();
    if alpha.is_finite() && alpha >= 0.0 {
        Ok(alpha)
    } else {
        Err("sampled absorption must be finite and non-negative")
    }
}

/// The sum of nonnegative peaks bounds every wavelength sum in the same float order.
pub(crate) fn validate_absorption_samples(bands: &[AbsorptionBand]) -> Result<(), &'static str> {
    if bands.iter().map(|band| band.peak).sum::<f32>().is_finite() {
        return Ok(());
    }
    for wavelength in 380_u16..=780 {
        absorption_sample(bands, f32::from(wavelength))?;
    }
    Ok(())
}

/// Applies the design's crystal orientation and physical size using production helpers.
///
/// `model_width` is the solved stone's measured width (`width_axis`), not the preform size.
/// Call this for each scored candidate, since that width changes with its angles. Inclusion
/// scattering and spatial zoning are outside the analytical objective and are not added here.
#[must_use]
pub fn material_for_design(
    design: &Design,
    material: &GemMaterial,
    model_width: Option<f64>,
) -> GemMaterial {
    let material = pleochroma_editor::stone_orientation::oriented_for_effects(
        material.clone(),
        &design.render_effects,
    );
    apply_material_overrides(
        material,
        &MaterialOverrides {
            inclusion_sigma_s: 0.0,
            c_axis_override: None,
            alpha_axis_override: None,
            edge_rounding_radius: 0.0,
            stone_width_mm: design.girdle_diameter_mm.unwrap_or(0.0) as f32,
        },
        model_width,
    )
}

/// The source/target material with the same orientation and size that scoring uses.
#[must_use]
pub fn resolved_material_for_design(
    design: &Design,
    material: &ResolvedMaterial,
    model_width: Option<f64>,
) -> ResolvedMaterial {
    ResolvedMaterial {
        gem: material_for_design(design, &material.gem, model_width),
        n_d: material.n_d,
        critical_angle_deg: material.critical_angle_deg,
    }
}

/// Effects in a stone that the analytical training objective does not evaluate.
///
/// The material can still supply refraction and homogeneous tone supervision. The notes keep
/// such a case from being reported as full render-physics coverage.
#[must_use]
pub fn material_scope_notes(design: &Design, material: &GemMaterial) -> Vec<&'static str> {
    let mut notes = Vec::new();
    if material.zoning.is_some() {
        notes.push("spatial color zoning is not evaluated by the analytical training objective");
    }
    if material.inclusions.is_some()
        || design.render_effects.inclusions.is_some()
        || design.render_effects.structure.is_some()
    {
        notes.push("oriented inclusions and structural color are not evaluated by the analytical training objective");
    }
    if material.scattering_sigma_s > 0.0 || design.render_effects.inclusion_sigma_s > 0.0 {
        notes.push("volume scattering is not evaluated by the analytical training objective");
    }
    if material.edge_rounding_radius > 0.0 || design.render_effects.edge_rounding_radius > 0.0 {
        notes.push("facet-edge rounding is not evaluated by the analytical training objective");
    }
    if design.render_effects.edge_abrasion.width > 0.0 {
        notes.push("edge abrasion is not evaluated by the analytical training objective");
    }
    if design.has_surface() {
        notes.push("surface polish grades, scratch directions and roughness are not evaluated by the analytical training objective; authored binary frosting is evaluated");
    }
    notes
}

#[cfg(test)]
#[path = "material_features_tests.rs"]
mod tests;

#[cfg(test)]
mod admission_tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn material_admission_rejects_malformed_orientation_deltas_and_scale() {
        let baseline = GemMaterial::sapphire();
        validate_material(&baseline).expect("catalog fixture");
        let mut candidate = baseline.clone();
        candidate.c_axis = Vec3::ZERO;
        assert!(
            validate_material(&candidate)
                .unwrap_err()
                .contains("c_axis")
        );
        candidate = baseline.clone();
        candidate.alpha_axis = Some(Vec3::splat(f32::NAN));
        assert!(
            validate_material(&candidate)
                .unwrap_err()
                .contains("alpha_axis")
        );
        candidate = baseline.clone();
        candidate.biaxial_delta_beta_alpha = Some(-1.0);
        assert!(
            validate_material(&candidate)
                .unwrap_err()
                .contains("biaxial_delta_beta_alpha")
        );
        for scale in [f32::NAN, f32::INFINITY, -1.0] {
            candidate = baseline.clone();
            candidate.absorption_path_scale = scale;
            assert!(
                validate_material(&candidate)
                    .unwrap_err()
                    .contains("absorption_path_scale")
            );
        }
    }

    #[test]
    fn material_admission_distinguishes_zero_alpha_and_overflowing_channels() {
        let zero = [AbsorptionBand::new(555.0, 10.0, 0.0)];
        validate_absorption(&zero).unwrap();
        validate_absorption_samples(&zero).unwrap();
        assert_eq!(
            absorption_sample(&zero, 555.0).unwrap().to_bits(),
            0.0_f32.to_bits()
        );
        let overlap = [
            AbsorptionBand::new(555.0, 10.0, f32::MAX),
            AbsorptionBand::new(555.0, 10.0, f32::MAX),
        ];
        assert!(validate_absorption_samples(&overlap).is_err());
        let mut bad_width = zero;
        bad_width[0].width_nm = f32::INFINITY;
        assert!(
            validate_absorption(&bad_width)
                .unwrap_err()
                .contains("width_nm")
        );
    }
}
