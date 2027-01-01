//! One polished interface of an isotropic stone, for the one Stokes vector of a chain.
//!
//! Nothing here is a formula of its own: the plane of incidence, the frame rotation, the
//! refraction, the total internal reflection phase and the Fresnel amplitudes are the crate's,
//! and the calls are composed in the order the path cache composes them for its channels.

use glam::Vec3;

use super::super::stone_arena::{refract_into, refract_out};
use crate::optics::{
    polarization::{MuellerMatrix, StokesVector},
    raytracer::{
        signed_frame_rotation_psi, tir_phase_delta,
        uniaxial_fresnel::frame::{incidence_cross, incidence_s_axis},
    },
    tables::{fresnel_amplitudes, reflection_amplitudes},
};

/// The two media and angles of one hit of a polished surface.
#[derive(Clone, Copy, Debug)]
pub(super) struct InterfaceHit {
    /// The index of the medium the light arrives in.
    n1: f32,
    /// The index of the medium behind the surface.
    n2: f32,
    cos_i: f32,
    sin_i: f32,
    /// The cosine of the refracted angle; `None` where the light is totally reflected.
    cos_t: Option<f32>,
}

impl InterfaceHit {
    /// Light with the unit wave normal `k_hat` meeting a stone of refractive index `index`
    /// from outside, at a surface with the outward unit normal `outward`; with it the
    /// direction of the refracted light.
    pub(super) fn entering(k_hat: Vec3, outward: Vec3, index: f32) -> (Self, Option<Vec3>) {
        let cos_i = (-k_hat).dot(outward).clamp(0.0, 1.0);
        let through = refract_into(k_hat, outward, cos_i, index);
        let hit = Self {
            n1: 1.0,
            n2: index,
            cos_i,
            sin_i: incidence_cross(k_hat, outward).length(),
            cos_t: through.map(|(_, cos_t)| cos_t),
        };
        (hit, through.map(|(dir, _)| dir))
    }

    /// [`Self::entering`] for light inside the stone that meets the surface; the direction is
    /// `None` where the light is totally reflected.
    pub(super) fn leaving(k_hat: Vec3, outward: Vec3, index: f32) -> (Self, Option<Vec3>) {
        let cos_i = k_hat.dot(outward).clamp(0.0, 1.0);
        let through = refract_out(index, k_hat, outward, cos_i);
        let hit = Self {
            n1: index,
            n2: 1.0,
            cos_i,
            sin_i: incidence_cross(k_hat, outward).length(),
            cos_t: through.map(|(_, cos_t)| cos_t),
        };
        (hit, through.map(|(dir, _)| dir))
    }
}

/// The mirror image of the direction `k_hat` in a surface with the unit normal `normal`.
pub(super) fn mirrored(k_hat: Vec3, normal: Vec3) -> Vec3 {
    (k_hat - 2.0 * k_hat.dot(normal) * normal).normalize()
}

/// `stokes` in the frame of the plane of incidence of this hit, and the normal of that plane.
///
/// The composition of `rotate_stokes_to_plane_of_incidence` for one vector: `prev_plane_normal`
/// is what the previous hit returned, `None` before the first one.
pub(super) fn to_plane_of_incidence(
    stokes: StokesVector,
    k_hat: Vec3,
    normal: Vec3,
    prev_plane_normal: Option<Vec3>,
) -> (StokesVector, Vec3) {
    let s_cross = incidence_cross(k_hat, normal);
    let plane_normal = incidence_s_axis(normal, s_cross, s_cross.length());
    let rotated = prev_plane_normal
        .filter(|previous| previous.length_squared() > 1e-6)
        .map_or(stokes, |previous| {
            let psi = signed_frame_rotation_psi(previous, plane_normal, k_hat);
            stokes.apply_matrix(&MuellerMatrix::frame_rotation(psi))
        });
    (rotated, plane_normal)
}

/// The reflected light of `stokes`, which is in the frame of the hit's plane of incidence.
pub(super) fn reflected(stokes: StokesVector, hit: InterfaceHit) -> StokesVector {
    let matrix = hit.cos_t.map_or_else(
        || MuellerMatrix::tir_retardation(tir_phase_delta(hit.n1, hit.cos_i, hit.sin_i)),
        |cos_t| {
            let (r_s, r_p) = reflection_amplitudes(None, hit.n1, hit.n2, hit.cos_i, cos_t);
            MuellerMatrix::fresnel_reflection(r_s, r_p)
        },
    );
    stokes.apply_matrix(&matrix)
}

/// The transmitted light of `stokes`, which is in the frame of the hit's plane of incidence;
/// no light where the hit reflects totally.
pub(super) fn transmitted(stokes: StokesVector, hit: InterfaceHit) -> StokesVector {
    hit.cos_t.map_or_else(
        || stokes.scale(0.0),
        |cos_t| {
            let amplitudes = fresnel_amplitudes(None, hit.n1, hit.n2, hit.cos_i, cos_t);
            stokes.apply_matrix(&MuellerMatrix::fresnel_transmission(
                hit.n1,
                hit.n2,
                hit.cos_i,
                cos_t,
                amplitudes.t_s,
                amplitudes.t_p,
            ))
        },
    )
}

#[cfg(test)]
mod tests;
