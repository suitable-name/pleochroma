//! The materials the tests of a pass's end share.

use pleochroma::optics::materials::GemMaterial;

/// A material that no tracer draws: its birefringence is not a number.
#[must_use]
pub fn broken() -> GemMaterial {
    let mut material = GemMaterial::diamond();
    material.name = "Broken".to_owned();
    material.birefringence_delta = f32::NAN;
    material
}

/// A valid stone that only the processor draws: color zones with an inclusion haze.
#[must_use]
pub fn hazy() -> GemMaterial {
    GemMaterial::by_name("Ametrine")
        .expect("Ametrine is a built-in material")
        .with_scattering(0.5, GemMaterial::DEFAULT_SCATTERING_G)
}
