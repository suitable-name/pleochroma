//! Stable encodings of the authored design, physical material inputs and measurements.

use pleochroma::{
    color::metrics::FaceUpTone,
    optics::{absorption::AbsorptionBand, materials::GemMaterial},
};
use pleochroma_cut_core::{
    Design, ObjectiveComponents, ResolvedMaterial,
    native::{DesignExtras, design_to_string},
};
use serde::{Deserialize, Serialize};

use super::{super::error::EnvError, DigestWriter};

pub(super) fn digest(value: &impl Serialize) -> Result<String, EnvError> {
    let encoded = serde_json::to_vec(value).map_err(|error| {
        EnvError::UnsupportedDesign(format!("encode recovery identity: {error}"))
    })?;
    Ok(DigestWriter::digest_bytes(&encoded))
}

/// Digest of the design's native authoring fields, using the native format's float encodings.
///
/// # Errors
/// Returns an error when the authored design cannot be represented.
pub fn authored_design_identity(design: &Design) -> Result<String, EnvError> {
    let text = design_to_string(design, None, &DesignExtras::default())
        .map_err(|error| EnvError::UnsupportedDesign(format!("encode recovery design: {error}")))?;
    Ok(DigestWriter::digest_bytes(text.as_bytes()))
}

/// Mathematical inputs of one resolved material, independent of its catalogue display name.
///
/// # Errors
/// Returns an error when the input fields cannot be serialized.
pub fn resolved_material_identity(material: &ResolvedMaterial) -> Result<String, EnvError> {
    digest(&(
        "resolved-material-v1",
        material.n_d.to_bits(),
        material.critical_angle_deg.to_bits(),
        scoring_material_identity(&material.gem)?,
    ))
}

pub(super) fn scoring_material_identity(gem: &GemMaterial) -> Result<String, EnvError> {
    let band_ids = |bands: &[AbsorptionBand]| {
        bands
            .iter()
            .map(|band| {
                (
                    band.center_nm.to_bits(),
                    band.width_nm.to_bits(),
                    band.peak.to_bits(),
                    band.shape as u8,
                )
            })
            .collect::<Vec<_>>()
    };
    let dispersion = (380..=780)
        .map(|wavelength| gem.dispersion.evaluate(wavelength as f32).to_bits())
        .collect::<Vec<_>>();
    digest(&(
        "scoring-material-v1",
        gem.optical_character as u8,
        gem.crystal_system as u8,
        gem.c_axis.to_array().map(f32::to_bits),
        gem.alpha_axis.map(|axis| axis.to_array().map(f32::to_bits)),
        gem.birefringence_delta.to_bits(),
        gem.biaxial_delta_beta_alpha.map(f32::to_bits),
        gem.absorption_path_scale.to_bits(),
        (
            gem.scattering_sigma_s.to_bits(),
            gem.edge_rounding_radius.to_bits(),
        ),
        gem.absorption_unit as u8,
        gem.absorption.is_pleochroic,
        dispersion,
        [486.1, 589.3, 656.3].map(|wavelength| gem.dispersion.evaluate(wavelength).to_bits()),
        band_ids(&gem.absorption.o_ray),
        gem.absorption.beta_ray.as_deref().map(band_ids),
        band_ids(&gem.absorption.e_ray),
    ))
}

/// Persisted field names of [`ObjectiveComponents`] inside a saved evaluation.
pub(in crate::env) mod components_wire {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::ObjectiveComponents;

    #[derive(Serialize, Deserialize)]
    struct Components {
        #[serde(rename = "windowing_pct")]
        windowing: f32,
        #[serde(rename = "extinction_pct")]
        extinction: f32,
        #[serde(rename = "tilt_brilliance_pct")]
        tilt_brilliance: f32,
    }

    /// Serializes the components under their persisted names.
    ///
    /// # Errors
    /// Returns the serializer's error.
    pub(in crate::env) fn serialize<S: Serializer>(
        components: &ObjectiveComponents,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        Components {
            windowing: components.windowing_pct,
            extinction: components.extinction_pct,
            tilt_brilliance: components.tilt_brilliance_pct,
        }
        .serialize(serializer)
    }

    /// Deserializes the components from their persisted names.
    ///
    /// # Errors
    /// Returns the deserializer's error.
    pub(in crate::env) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<ObjectiveComponents, D::Error> {
        let components = Components::deserialize(deserializer)?;
        Ok(ObjectiveComponents {
            windowing_pct: components.windowing,
            extinction_pct: components.extinction,
            tilt_brilliance_pct: components.tilt_brilliance,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "FaceUpTone")]
pub(in crate::env) struct ToneWire {
    pub l_star: f32,
    pub chroma: f32,
    pub hue_deg: f32,
    pub srgb: [u8; 3],
    pub mean_path_units: f32,
    pub returned_fraction: f32,
}
