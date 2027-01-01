//! Candidate packing. The d-line conventions follow metrics/{prepared,birefringent}.rs.
use super::{OpticalError, capacity::MAX_BANDS_PER_AXIS, fan::FanGeometry};
use crate::env::material_features::{
    absorption_slots, validate_absorption, validate_absorption_samples, validate_material,
};
use glam::{Mat3, Vec3};
use pleochroma::{
    color::{
        metrics::{FinishedStone, PROFILE_AZIMUTHS_DEG, camera_view_basis},
        principal_axes::PrincipalFrame,
    },
    optics::{
        materials::{CrystalSystem, GemMaterial},
        raytracer::FacetFinish,
    },
};
use pleochroma_cut_core::optimize::ObjectiveFidelity;

pub(super) fn validate(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
) -> Result<(), OpticalError> {
    let geometry = stone.geometry();
    if geometry
        .planes
        .iter()
        .any(|p| !p.d.is_finite() || Vec3::from_slice(&p.normal).try_normalize().is_none())
    {
        return Err(OpticalError::InvalidInput(
            "zero-normal or non-finite facet plane".into(),
        ));
    }
    for t in geometry.tools {
        t.validate()
            .map_err(|e| OpticalError::InvalidInput(e.to_string()))?;
    }
    if let Some(reason) =
        crate::gpu_solid::geometry_limit(geometry.planes.len(), geometry.tools.len())
    {
        return Err(OpticalError::Unsupported(reason));
    }
    super::tools::validate_packed(geometry.tools)?;
    validate_material(material).map_err(|detail| OpticalError::InvalidInput(detail.into()))?;
    for (name, bands) in ["o_ray", "beta_ray", "e_ray"]
        .into_iter()
        .zip(absorption_slots(material))
    {
        validate_absorption(bands)
            .map_err(|detail| OpticalError::InvalidInput(format!("absorption {name}: {detail}")))?;
        if bands.len() > MAX_BANDS_PER_AXIS {
            return Err(OpticalError::Unsupported(format!(
                "absorption {name} has more than {MAX_BANDS_PER_AXIS} bands"
            )));
        }
        validate_absorption_samples(bands)
            .map_err(|detail| OpticalError::InvalidInput(format!("absorption {name}: {detail}")))?;
    }
    Ok(())
}

/// The kernels' parameter block of one candidate: the material (indices 0 to 29) followed by
/// the stone's girdle half-width `fan.half_width()` (index 30), the scale of the interior
/// ray offset.
pub(super) fn material_params(material: &GemMaterial, fan: FanGeometry) -> Vec<f32> {
    let no = material.dispersion.evaluate(589.3);
    let ne = material.extraordinary_index_at(589.3, no);
    let c = material.c_axis.try_normalize().unwrap_or(Vec3::Y);
    let biaxial = material.biaxial_indicatrix(589.3);
    let anisotropic = material.crystal_system != CrystalSystem::Cubic
        && material.birefringence_delta.abs() > 1e-4;
    let kind = if !anisotropic {
        0.0
    } else if biaxial.is_some() {
        2.0
    } else {
        1.0
    };
    let (na, nb, ng, axes) = biaxial.map_or((no, no, ne, Mat3::IDENTITY), |b| {
        (b.n_alpha, b.n_beta, b.n_gamma, b.axes)
    });
    let principal = PrincipalFrame::for_pleochroic(material);
    let frame = PrincipalFrame::of_material(material);
    let mut data = vec![kind, no, ne, na, nb, ng];
    data.extend(c.to_array());
    data.extend(axes.to_cols_array());
    data.extend(frame.axes().to_cols_array());
    data.push(if principal.is_some() { 1.0 } else { 0.0 });
    data.push(if biaxial.is_some() { 2.0 } else { 1.0 });
    data.push(ne - no);
    data.push(fan.half_width());
    data
}

pub(super) fn validate_packed_material(
    material: &GemMaterial,
    fan: FanGeometry,
) -> Result<(), OpticalError> {
    let params = material_params(material, fan);
    if params.iter().any(|value| !value.is_finite()) {
        return Err(OpticalError::InvalidInput(
            "non-finite packed material or fan parameter".into(),
        ));
    }
    if params[1..6].iter().any(|n| !n.powi(4).is_finite()) {
        return Err(OpticalError::InvalidInput(
            "principal refractive index exceeds the device arithmetic range".into(),
        ));
    }
    Ok(())
}

pub(super) fn finishes(stone: FinishedStone<'_>) -> Vec<u32> {
    let finishes = stone.finishes();
    if !finishes.contains(&FacetFinish::Frosted) {
        return vec![0];
    }
    finishes
        .iter()
        .map(|f| u32::from(*f == FacetFinish::Frosted))
        .collect()
}

/// Tilt-indexed order is the CPU components_from_profiles f64 reduction order.
pub(super) fn poses(fidelity: ObjectiveFidelity) -> Vec<(f32, f32)> {
    let mut out = vec![(0.0, 90.0f32.to_radians())];
    if matches!(fidelity, ObjectiveFidelity::Full) {
        for azimuth in PROFILE_AZIMUTHS_DEG {
            for tilt in -90_i32..=90 {
                let yaw = if tilt < 0 {
                    (azimuth + 180.0).to_radians()
                } else {
                    azimuth.to_radians()
                };
                out.push((yaw, ((90 - tilt.abs()) as f32).to_radians()));
            }
        }
    }
    out
}

pub(super) fn pose_data(poses: &[(f32, f32)], fan: FanGeometry, faceup_first: bool) -> Vec<f32> {
    let (standoff, lateral) = fan.cuda_parameters();
    let mut out = Vec::with_capacity(poses.len() * 12);
    for (index, &(yaw, pitch)) in poses.iter().enumerate() {
        let (forward, right, up) = camera_view_basis(yaw, pitch);
        out.extend(forward.to_array());
        out.extend(right.to_array());
        out.extend(up.to_array());
        out.push(standoff);
        out.push(lateral);
        out.push(if faceup_first && index == 0 { 1.0 } else { 0.0 });
    }
    out
}

pub(super) fn cells() -> Vec<f32> {
    let mut out = Vec::new();
    for ix in 0..18 {
        for iz in 0..18 {
            let u_from_zero = ((ix as f32 + 0.5) / 18.0) * 2.0;
            let v_from_zero = ((iz as f32 + 0.5) / 18.0) * 2.0;
            let (u, v) = (u_from_zero - 1.0, v_from_zero - 1.0);
            let (u_squared, v_squared) = (u * u, v * v);
            if v_squared + u_squared <= 0.70 {
                out.extend([u, v]);
            }
        }
    }
    out
}
