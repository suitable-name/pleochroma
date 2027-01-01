//! The solver calls of one polished hit of a ray from inside.

use glam::Vec3;

use super::{super::interface::to_plane_of_incidence, CrystalRay, HitAnswers, channels::DARK};
use crate::optics::raytracer::{
    HitRecord,
    refraction::boundary::{
        BoundaryChannels, BoundaryCrystal, BoundaryIncident, solve_crystal_boundary_checked,
    },
};

/// Asks the solver what the surface at `hit` does with `ray`.
///
/// The ray's vectors are first rotated into the plane of incidence of the hit. A coherent ray
/// is one solve, as the first mode without a field. A single-mode ray is one solve for its host
/// (its mode, its field, its vector) and, where the guest has light, one for the guest: the
/// other mode along the host's wave direction, without a field, because with the host's field
/// the solver would take the host's wave again at a degeneracy.
pub(in crate::color::metrics::ledger) fn solve_hit(
    ray: &CrystalRay,
    hit: &HitRecord,
    crystal: BoundaryCrystal,
) -> HitAnswers {
    let k = ray.k();
    let from = match *ray {
        CrystalRay::Coherent { plane_normal, .. } | CrystalRay::Mode { plane_normal, .. } => {
            plane_normal
        }
    };
    let (host, second, carried_e, guest) = match *ray {
        CrystalRay::Coherent { stokes, .. } => (stokes, false, None, DARK),
        CrystalRay::Mode {
            second,
            carried_e,
            host,
            guest,
            ..
        } => (host, second, carried_e, guest),
    };
    let (host_in, plane_normal) = to_plane_of_incidence(host, k, hit.normal, Some(from));
    let (guest_in, _) = to_plane_of_incidence(guest, k, hit.normal, Some(from));
    let solve = |second_mode: bool, carried_e: Option<Vec3>| -> Option<BoundaryChannels> {
        let incident = BoundaryIncident {
            direction: k,
            // The solver takes the normal that faces the side the light comes from.
            normal: -hit.normal,
            s_axis: plane_normal,
            inside: true,
            second_mode,
            carried_e,
        };
        solve_crystal_boundary_checked(incident, crystal).ok()
    };
    HitAnswers {
        plane_normal,
        host_in,
        guest_in,
        host: solve(second, carried_e),
        guest: (guest_in.intensity() > 0.0)
            .then(|| solve(!second, None))
            .flatten(),
    }
}
