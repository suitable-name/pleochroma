//! The stone the rays of a pose are traced against, and the refraction of a ray into it and
//! out of it at a facet.

use glam::Vec3;

use super::zone_path::ZoneTrace;
use crate::{
    color::principal_axes::PrincipalFrame,
    geometry::tool::PreparedTools,
    optics::raytracer::{FacetFinish, HitRecord, Ray, intersect_stone::intersect_stone_soa},
    simd::PlanesSoA32,
};

/// The plane arena built once per evaluation, plus the tools subtracted from it (empty for a
/// planar stone).
///
/// Every ray intersects through [`intersect_stone_soa`], which equals the plain polyhedron
/// intersector when `tools` is empty.
///
/// `finishes` is the per-facet finish list, indexed like [`HitRecord::facet_idx`] (a missing
/// entry is polished). It is EMPTY unless some facet is frosted -- `PreparedEval` drops an
/// all-polished list -- so a stone without frosting takes exactly the polished code path.
#[derive(Clone, Copy)]
pub(super) struct StoneArena<'a> {
    pub(super) plane_soa: &'a PlanesSoA32,
    pub(super) tools: &'a PreparedTools,
    pub(super) finishes: &'a [FacetFinish],
    /// The principal frame of a pleochroic material, `None` otherwise: when present every
    /// interior segment also feeds the path of its leaf per principal axis.
    /// `PreparedEval::stone` always leaves it `None`; only a trace that keeps those paths
    /// asks for the frame (`PreparedEval::stone_with_principal`).
    pub(super) principal: Option<PrincipalFrame>,
    /// The zone kernel of a stone whose material has applicable color zones, `None` otherwise:
    /// when present every interior segment also feeds the path of its leaf per zone. Like
    /// `principal`, only a trace that keeps the paths asks for it.
    pub(super) zones: Option<&'a ZoneTrace>,
}

impl StoneArena<'_> {
    /// First surface `ray` meets; see [`intersect_stone_soa`].
    pub(super) fn intersect(&self, ray: Ray) -> Option<HitRecord> {
        intersect_stone_soa(ray, self.plane_soa, self.plane_soa.len(), self.tools)
    }

    /// Whether facet `facet_idx` is frosted. Always `false` for a stone without frosting.
    pub(super) fn is_frosted(&self, facet_idx: usize) -> bool {
        self.finishes.get(facet_idx) == Some(&FacetFinish::Frosted)
    }
}

/// Snell refraction of the unit direction `incoming` (travelling into the stone) through the
/// entry facet with outward normal `n_entry` and incidence cosine `cos_i`, into a medium of
/// index `index`: the refracted unit direction and its cosine from the inward normal, or
/// `None` when there is no real solution. The one expression every entry refraction of a
/// singly refracting stone uses.
pub(super) fn refract_into(
    incoming: Vec3,
    n_entry: Vec3,
    cos_i: f32,
    index: f32,
) -> Option<(Vec3, f32)> {
    let cos_i_sq = cos_i * cos_i;
    let sin2_t = (1.0 / (index * index)) * (1.0 - cos_i_sq);
    if sin2_t > 1.0 {
        return None;
    }
    let cos_t = (1.0 - sin2_t).sqrt();
    let scaled_cos_i = (1.0 / index) * cos_i;
    let dir = ((1.0 / index) * incoming + (scaled_cos_i - cos_t) * n_entry).normalize();
    Some((dir, cos_t))
}

/// The refraction of an interior ray out of the stone at a facet with outward normal `n_out`,
/// when total internal reflection fails: the exit direction and its cosine from the normal.
/// `index` is the ray's index, `dir` its wave normal and `cos_theta` its incidence cosine.
pub(super) fn refract_out(
    index: f32,
    dir: Vec3,
    n_out: Vec3,
    cos_theta: f32,
) -> Option<(Vec3, f32)> {
    let cos_theta_sq = cos_theta * cos_theta;
    let sin_theta = (1.0 - cos_theta_sq).max(0.0).sqrt();
    let sin_crit = 1.0 / index;
    if sin_theta < sin_crit {
        let sin2_out = (index * index) * (1.0 - cos_theta_sq);
        if sin2_out <= 1.0 {
            let cos_out = (1.0 - sin2_out).sqrt();
            let index_cos_theta = index * cos_theta;
            let out_dir = (index * dir + (cos_out - index_cos_theta) * n_out).normalize();
            return Some((out_dir, cos_out));
        }
    }
    None
}
