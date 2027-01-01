//! What the Stone tab shows for the effects of a render job's stone.

use crate::gui::is_c_axis_override_available;
use glam::Vec3;
use pleochroma::optics::{birefringence::turn_of_alpha_axis, materials::GemMaterial};
use pleochroma_cut_core::{
    CrystalAxis, EdgeAbrasionEffects, InclusionEffects, StoneRenderEffects, StructureEffects,
};
use pleochroma_net::scene::effects::SceneEffects;

/// The effects the Stone tab shows for a job.
///
/// Haze and edge rounding leave `material`: the render context carries them while the view
/// shows, so that a slider at 0 takes them away. A haze with an asymmetry of its own stays in
/// the material, because the slider always writes the default one.
pub(super) fn split_effects(
    material: &mut GemMaterial,
    scene: &SceneEffects,
    girdle_frosted: bool,
) -> StoneRenderEffects {
    let mut effects = StoneRenderEffects {
        girdle_frosted,
        edge_rounding_radius: f64::from(std::mem::take(&mut material.edge_rounding_radius)),
        structure: scene.structure.as_ref().map(StructureEffects::from_spec),
        edge_abrasion: EdgeAbrasionEffects::from_abrasion(&scene.edge.to_abrasion()),
        ..StoneRenderEffects::default()
    };
    if material.scattering_g.to_bits() == GemMaterial::DEFAULT_SCATTERING_G.to_bits() {
        effects.inclusion_sigma_s = f64::from(std::mem::take(&mut material.scattering_sigma_s));
    }
    // The axis stays in the material and the override stays off: off means "as the material has
    // it". The controls hold the job's directions, so switching it on does not turn the stone.
    let line = is_c_axis_override_available(material).then(|| {
        let axis = CrystalAxis::from_direction(material.c_axis.as_dvec3());
        effects.c_axis_tilt_deg = axis.tilt_deg();
        effects.c_axis_azimuth_deg = axis.azimuth_deg();
        axis.direction().as_vec3()
    });
    effects.c_axis_second_azimuth_deg = line
        .zip(material.alpha_axis)
        .map(|(line, alpha)| f64::from(turn_of_alpha_axis(line, alpha)));
    effects.inclusions = scene
        .inclusions
        .as_ref()
        .and_then(InclusionEffects::from_spec)
        .map(|mut chosen| {
            // The turn and the stored axis name the same line; the first change of a control
            // would otherwise drop the stored one.
            if chosen.turn_deg.is_none() {
                chosen.turn_deg = line.zip(scene.inclusion_second_axis).map(|(line, stored)| {
                    f64::from(turn_of_alpha_axis(line, Vec3::from_array(stored)))
                });
            }
            chosen
        });
    effects
}

#[cfg(test)]
mod tests;
