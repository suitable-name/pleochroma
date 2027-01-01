//! [`SceneState::validate`]: what a valid scene is, for every peer that receives one.
//!
//! The checks that concern the scene and its material live here, next to the type, so a
//! scene decoded from the wire (or read from a job file) is refused where it enters. A
//! server's own limits (the picture size, the sample count, the bounce cap) are policy, not
//! validity, and stay with the server that enforces them.

use super::{MAX_PLANES, SceneState};
use crate::messages::envmap_asset::{ENVMAP_MAX_HEIGHT, ENVMAP_MAX_WIDTH};
use glam::Vec3;
use pleochroma::optics::{
    absorption::AbsorptionBand, dispersion::DispersionModel, materials::OpticalCharacter,
    raytracer::MAX_CAMERA_PAN,
};

/// The largest `SceneState::backdrop` (tray radiance at exposure 1) a scene may name.
///
/// The brightest plausible tray, a white tray (albedo 0.9) under the brightest Studio rig, is
/// about 8; 16 leaves a factor of two and still refuses a corrupt or hostile 1e30 emitter.
/// `0.0` (As Lit) is the floor.
pub const MAX_BACKDROP: f32 = 16.0;

/// The smallest refractive index accepted as plausible, checked at the sodium D line and at
/// both ends of the visible spectrum.
pub const MIN_PLAUSIBLE_RI: f32 = 1.0;

/// The largest refractive index accepted as plausible.
///
/// No real gem material exceeds about 2.9 (moissanite, rutile). The bound is looser so a
/// legitimate exotic material is not refused, yet a Sellmeier or Cauchy fit gone to NaN,
/// negative or far off is caught before it reaches the tracer.
pub const MAX_PLAUSIBLE_RI: f32 = 6.0;

/// The shortest facet-plane normal accepted; a shorter one is degenerate.
pub const MIN_PLANE_NORMAL_LENGTH: f32 = 1e-6;

/// The longest facet-plane normal accepted. A cut's normals are unit length; the bound keeps
/// every product and square the worker forms with one finite.
pub const MAX_PLANE_NORMAL_LENGTH: f32 = 1e6;

/// The largest facet-plane offset `d`, in either sign.
pub const MAX_PLANE_OFFSET: f32 = 1e6;

/// The largest camera orbit distance a scene may name.
pub const MAX_DISTANCE: f32 = 1e6;

/// The largest tone-mapping exposure multiplier a scene may name; `0.0` is the floor.
pub const MAX_EXPOSURE: f32 = 1e6;

/// The widest head-shadow radius, in degrees, a scene may name (the documented `0.0..=30.0`).
pub const MAX_HEAD_SHADOW_DEG: f32 = 30.0;

/// The longest material name a scene may carry, in bytes.
pub const MAX_MATERIAL_NAME_LEN: usize = 256;

/// The wavelengths, in nanometres, at which a dispersion curve must give a plausible index:
/// the sodium D line and both ends of the visible spectrum. A fit that looks fine at `n_d` can
/// still blow up at the edge of its range.
const CHECK_WAVELENGTHS_NM: [f32; 3] = [380.0, 589.3, 780.0];

impl SceneState {
    /// Refuses a scene no honest sender produces: a non-finite or out-of-range number, a
    /// degenerate plane or tool, a material the tracer would have to repair, or a lighting the
    /// scene's own flags cannot use.
    ///
    /// The request's own limits (picture size, sample counts, the bounce cap) are not part of
    /// this check.
    ///
    /// # Errors
    ///
    /// The first problem found, as a sentence naming the field.
    pub fn validate(&self) -> Result<(), String> {
        if self.stone_shadow && !self.lit_by_studio_backdrop() {
            return Err("Stone shadow needs a studio light with a backdrop.".to_owned());
        }
        if self.tray_reflection > 0.0 && !self.lit_by_studio_backdrop() {
            return Err("Tray reflection needs a studio light with a backdrop.".to_owned());
        }
        self.check_scalars()?;
        self.check_planes_and_tools()?;
        // Fluorescent emitters: at most `MAX_EMITTERS`, each with at most `MAX_BANDS`
        // excitation and emission bands, all values finite, quantum yields in [0, 1].
        self.fluorescence
            .validate()
            .map_err(|e| format!("scene.fluorescence is invalid: {e}"))?;
        self.check_material()?;
        self.check_environment()
    }

    /// The finite and range checks of the scene's own numbers.
    fn check_scalars(&self) -> Result<(), String> {
        for (name, v) in [
            ("yaw", self.yaw),
            ("camera_roll", self.camera_roll),
            ("pitch", self.pitch),
            ("light_yaw", self.light_yaw),
            ("light_pitch", self.light_pitch),
            ("exposure", self.exposure),
            ("backdrop", self.backdrop),
            ("surface_glare", self.surface_glare),
            ("head_shadow_deg", self.head_shadow_deg),
            ("tray_reflection", self.tray_reflection),
            ("hdr_orientation.yaw", self.hdr_orientation.yaw),
        ] {
            if !v.is_finite() {
                return Err(format!("scene.{name} must be finite (got {v})"));
            }
        }
        for (name, v) in [
            ("camera_pan[0]", self.camera_pan[0]),
            ("camera_pan[1]", self.camera_pan[1]),
        ] {
            if !v.is_finite() {
                return Err(format!("scene.{name} must be finite (got {v})"));
            }
            if v.abs() > MAX_CAMERA_PAN {
                return Err(format!(
                    "scene.{name} must be within +/-{MAX_CAMERA_PAN} (got {v})"
                ));
            }
        }
        // The stone pose: tilt, turn and spin in degrees. A finite value outside its range is
        // clamped when the pose is applied; a non-finite one is refused.
        if self.stone_pose.iter().any(|v| !v.is_finite()) {
            return Err(format!(
                "stone pose must be finite (got {:?})",
                self.stone_pose
            ));
        }
        // The tray's head-on reflectance `R0`: a fraction, 0 (matte tray) to 1 (mirror).
        if !(0.0..=1.0).contains(&self.tray_reflection) {
            return Err(format!(
                "scene.tray_reflection must be between 0 and 1 (got {})",
                self.tray_reflection
            ));
        }
        if !(0.0..=MAX_BACKDROP).contains(&self.backdrop) {
            return Err(format!(
                "scene.backdrop must be between 0 and {MAX_BACKDROP} (got {})",
                self.backdrop
            ));
        }
        if !self.distance.is_finite() || self.distance <= 0.0 || self.distance > MAX_DISTANCE {
            return Err(format!(
                "scene.distance must be positive and at most {MAX_DISTANCE} (got {})",
                self.distance
            ));
        }
        self.check_lighting_ranges()
    }

    /// The exposure, the surface glare and the head shadow, each within the range the scene's
    /// field documents.
    fn check_lighting_ranges(&self) -> Result<(), String> {
        if !(0.0..=MAX_EXPOSURE).contains(&self.exposure) {
            return Err(format!(
                "scene.exposure must be between 0 and {MAX_EXPOSURE} (got {})",
                self.exposure
            ));
        }
        if !(0.0..=1.0).contains(&self.surface_glare) {
            return Err(format!(
                "scene.surface_glare must be between 0 and 1 (got {})",
                self.surface_glare
            ));
        }
        if !(0.0..=MAX_HEAD_SHADOW_DEG).contains(&self.head_shadow_deg) {
            return Err(format!(
                "scene.head_shadow_deg must be between 0 and {MAX_HEAD_SHADOW_DEG} (got {})",
                self.head_shadow_deg
            ));
        }
        Ok(())
    }

    /// The facet planes, the concave tools, the frosted list and the render effects.
    fn check_planes_and_tools(&self) -> Result<(), String> {
        if self.planes.is_empty() {
            return Err("scene.planes must not be empty".to_string());
        }
        if self.planes.len() > MAX_PLANES {
            return Err(format!(
                "scene.planes has {} facet(s), exceeding the maximum of {MAX_PLANES}",
                self.planes.len()
            ));
        }
        for (i, plane) in self.planes.iter().enumerate() {
            let normal = Vec3::from_array(plane.normal);
            if !normal.is_finite() {
                return Err(format!(
                    "scene.planes[{i}].normal is non-finite: {:?}",
                    plane.normal
                ));
            }
            // `length()` squares the components: a component past about 1e19 overflows to
            // infinity, which the lower bound alone would let through (the worker then
            // normalises by it and gets zeros).
            let length = normal.length();
            if length <= MIN_PLANE_NORMAL_LENGTH {
                return Err(format!(
                    "scene.planes[{i}].normal is degenerate (near-zero length): {:?}",
                    plane.normal
                ));
            }
            if !length.is_finite() || length > MAX_PLANE_NORMAL_LENGTH {
                return Err(format!(
                    "scene.planes[{i}].normal is longer than {MAX_PLANE_NORMAL_LENGTH}: {:?}",
                    plane.normal
                ));
            }
            if !plane.d.is_finite() || plane.d.abs() > MAX_PLANE_OFFSET {
                return Err(format!(
                    "scene.planes[{i}].d must be finite and within +/-{MAX_PLANE_OFFSET}: {}",
                    plane.d
                ));
            }
        }

        // Concave tools. The count bound is the shared cap the kernel's tool scan is sized
        // for; each primitive uses the desktop's own validator.
        if self.tools.len() > pleochroma::geometry::MAX_TOOL_PRIMITIVES {
            return Err(format!(
                "scene.tools has {} primitive(s), exceeding the maximum of {}",
                self.tools.len(),
                pleochroma::geometry::MAX_TOOL_PRIMITIVES
            ));
        }
        for (i, tool) in self.tools.iter().enumerate() {
            tool.validate()
                .map_err(|e| format!("scene.tools[{i}] is invalid: {e}"))?;
        }
        // Frosted planes: at most one entry per plane, so the list is bounded. An index past
        // the planes names nothing and is not an error.
        if self.frosted_planes.len() > self.planes.len() {
            return Err(format!(
                "scene.frosted_planes has {} entries for {} facet(s)",
                self.frosted_planes.len(),
                self.planes.len()
            ));
        }
        // Render physics: inclusion and structure choices, facet surface words, the sender's
        // machine and the abraded edge.
        self.effects.validate(self.planes.len())
    }

    /// Everything the material carries: the name, the scalar properties, the scattering
    /// medium, the absorption bands and every dispersion curve.
    fn check_material(&self) -> Result<(), String> {
        let material = &self.material;
        if material.name.len() > MAX_MATERIAL_NAME_LEN {
            return Err(format!(
                "scene.material.name is longer than {MAX_MATERIAL_NAME_LEN} bytes"
            ));
        }
        if !material.c_axis.is_finite() {
            return Err(format!(
                "scene.material.c_axis is non-finite: {}",
                material.c_axis
            ));
        }
        if let Some(axis) = material.alpha_axis
            && !axis.is_finite()
        {
            return Err(format!("scene.material.alpha_axis is non-finite: {axis}"));
        }
        if !material.birefringence_delta.is_finite() {
            return Err(format!(
                "scene.material.birefringence_delta is non-finite: {}",
                material.birefringence_delta
            ));
        }
        if let Some(delta) = material.biaxial_delta_beta_alpha
            && !delta.is_finite()
        {
            return Err(format!(
                "scene.material.biaxial_delta_beta_alpha is non-finite: {delta}"
            ));
        }
        let biaxial_character = matches!(
            material.optical_character,
            OpticalCharacter::BiaxialPositive | OpticalCharacter::BiaxialNegative
        );
        if biaxial_character != material.biaxial_delta_beta_alpha.is_some() {
            return Err(
                "scene.material.optical_character and biaxial_delta_beta_alpha disagree: a \
                 biaxial material carries n_beta - n_alpha, any other does not"
                    .to_owned(),
            );
        }
        // This scale (see `GemMaterial::absorption_path_scale`) multiplies every interior
        // path length before Beer-Lambert absorption; zero or negative collapses or inverts
        // path lengths, NaN poisons every absorbed sample.
        if !material.absorption_path_scale.is_finite() || material.absorption_path_scale <= 0.0 {
            return Err(format!(
                "scene.material.absorption_path_scale must be finite and positive (got {})",
                material.absorption_path_scale
            ));
        }
        if !material.edge_rounding_radius.is_finite() || material.edge_rounding_radius < 0.0 {
            return Err(format!(
                "scene.material.edge_rounding_radius must be finite and not negative (got {})",
                material.edge_rounding_radius
            ));
        }
        // the curves come first. `GemMaterial::validate` refuses a non-finite
        // curve too (as one principal-index problem), and the field name is the better answer.
        check_curves(material)?;
        material
            .validate()
            .map_err(|e| format!("scene.material is invalid: {e}"))?;
        self.check_absorption()
    }

    /// The absorption band lists: each within the GPU encoding's fixed-size array
    /// (`renderer::buffers::MAX_ABSORPTION_BANDS`, which would otherwise truncate silently the
    /// first time the GPU path encodes it), and every band's numbers usable.
    fn check_absorption(&self) -> Result<(), String> {
        let absorption = &self.material.absorption;
        for (mode_name, bands) in [("o_ray", &absorption.o_ray), ("e_ray", &absorption.e_ray)]
            .into_iter()
            .chain(
                absorption
                    .beta_ray
                    .as_ref()
                    .filter(|_| self.engine.is_ray())
                    .map(|bands| ("beta_ray", bands)),
            )
        {
            if bands.len() > pleochroma::renderer::buffers::MAX_ABSORPTION_BANDS {
                return Err(format!(
                    "scene.material.absorption.{mode_name} has {} band(s), exceeding the GPU \
                     encoding's cap of {} (see renderer::buffers::MAX_ABSORPTION_BANDS)",
                    bands.len(),
                    pleochroma::renderer::buffers::MAX_ABSORPTION_BANDS
                ));
            }
        }
        for (mode_name, bands) in [
            ("o_ray", Some(&absorption.o_ray)),
            ("e_ray", Some(&absorption.e_ray)),
            ("beta_ray", absorption.beta_ray.as_ref()),
        ] {
            for (i, band) in bands.into_iter().flatten().enumerate() {
                if !band_is_usable(band) {
                    return Err(format!(
                        "scene.material.absorption.{mode_name}[{i}] has a non-finite value, a \
                         centre or width that is not positive or a negative peak: {band:?}"
                    ));
                }
            }
        }
        Ok(())
    }

    /// The HDR environment, if any: its declared size must be non-empty and within the widest
    /// and tallest map the asset format may declare.
    ///
    /// A server that decodes the map has a tighter limit of its own (the decoded size). That
    /// limit is its policy and needs the decoder, so the server checks it itself before it
    /// asks for the bytes.
    fn check_environment(&self) -> Result<(), String> {
        let Some(hdr) = self.hdr() else {
            return Ok(());
        };
        if hdr.width == 0
            || hdr.height == 0
            || hdr.width > ENVMAP_MAX_WIDTH
            || hdr.height > ENVMAP_MAX_HEIGHT
        {
            return Err(format!(
                "scene.environment declares a {}x{} HDR map; it must be non-empty and within \
                 {ENVMAP_MAX_WIDTH}x{ENVMAP_MAX_HEIGHT} texels",
                hdr.width, hdr.height
            ));
        }
        Ok(())
    }
}

/// Whether a band can be evaluated: a finite positive centre and width (both are divided
/// by) and a finite peak that is not negative.
fn band_is_usable(band: &AbsorptionBand) -> bool {
    band.center_nm.is_finite()
        && band.center_nm > 0.0
        && band.width_nm.is_finite()
        && band.width_nm > 0.0
        && band.peak.is_finite()
        && band.peak >= 0.0
}

/// A dispersion curve must pass [`DispersionModel::validate`] and give a plausible index at
/// the three check wavelengths. `name` names the curve in the message.
/// Every dispersion curve of `material`, each named by its field in the refusal.
fn check_curves(material: &pleochroma::optics::materials::GemMaterial) -> Result<(), String> {
    check_curve("scene.material.dispersion", &material.dispersion)?;
    if let Some(curve) = &material.uniaxial_extraordinary_dispersion {
        check_curve("scene.material.uniaxial_extraordinary_dispersion", curve)?;
    }
    if let Some(curves) = &material.biaxial_principal_dispersion {
        for (i, curve) in curves.iter().enumerate() {
            check_curve(
                &format!("scene.material.biaxial_principal_dispersion[{i}]"),
                curve,
            )?;
        }
    }
    Ok(())
}

fn check_curve(name: &str, curve: &DispersionModel) -> Result<(), String> {
    curve
        .validate()
        .map_err(|e| format!("{name} is invalid: {e}"))?;
    for lambda_nm in CHECK_WAVELENGTHS_NM {
        let n = curve.evaluate(lambda_nm);
        if !n.is_finite() || !(MIN_PLAUSIBLE_RI..=MAX_PLAUSIBLE_RI).contains(&n) {
            return Err(format!(
                "{name}'s refractive index at {lambda_nm}nm is implausible: {n} (expected \
                 {MIN_PLAUSIBLE_RI}..={MAX_PLAUSIBLE_RI})"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
