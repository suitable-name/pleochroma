//! The path of a ray through the color zones of a zoned stone, for the face-up tone and the
//! region lightness.
//!
//! A zoned material ([`GemMaterial::zoning`]) replaces the homogeneous absorption of the base
//! tensor by one tensor per zone, and the transport integrates `sum_z alpha_z * len_z` along every
//! interior segment (`optics::raytracer::zoned`). The tone does the same on the metrics trace:
//! [`ZoneTrace`] splits every interior segment over the zone slots with the transport's own kernel
//! (priority, softness and frame included) and over the principal axes with the weights the
//! per-axis path uses, and [`zoned_transmittance`] evaluates each zone's tensor on that path.
//!
//! The segment end points are multiplied by `absorption_path_scale` (zoned materials are per
//! millimetre, so this gives stone millimetres, the unit the kernel works in) and the kernel's
//! lengths are used as fractions of the segment, exactly as the transport does, so a segment
//! inside one zone keeps its whole length and rounding can neither create nor lose path.
//!
//! A stone without applicable zoning has no [`ZoneTrace`]; its traces and tone are untouched.

use glam::Vec3;

use super::{
    ledger::LeafPaths,
    tone::{PrincipalRay, axis_depth},
};
use crate::{
    color::principal_axes::principal_alphas,
    optics::{
        absorption::{AbsorptionTensor, body_transmittance},
        materials::GemMaterial,
        raytracer::zoned::{PreparedZoneKernels, ZONE_SLOTS, zoned_path_scale},
        zoning::ZonedAbsorption,
    },
};

/// A ray's path in model units per zone slot (the base zone first) and per principal axis.
pub(super) type ZonePath = [[f32; 3]; ZONE_SLOTS];

/// No path in any zone: what a trace of a stone without zones reports.
pub(super) const NO_ZONE_PATH: ZonePath = [[0.0; 3]; ZONE_SLOTS];

/// The zone kernel of one prepared stone and the scale that takes model units to stone
/// millimetres.
pub(super) struct ZoneTrace {
    kernels: PreparedZoneKernels,
    scale: f32,
}

impl ZoneTrace {
    /// The zone trace of `material`, or `None` when its zoning does not apply: no zoning, an
    /// absorption that is not per millimetre (or has no usable scale), or an invalid zoning
    /// (the transport treats those as unzoned too).
    pub(super) fn new(material: &GemMaterial) -> Option<Self> {
        let zoned = material.zoning.as_ref()?;
        let scale = zoned_path_scale(material)?;
        let kernels = PreparedZoneKernels::new(zoned).ok()?;
        Some(Self { kernels, scale })
    }

    /// Adds the segment from `origin` along `dir`, `length` model units long, to `path`: each
    /// zone's share of the segment (the kernel's fractions) times the principal `weights`.
    pub(super) fn add_segment(
        &self,
        path: &mut ZonePath,
        origin: Vec3,
        dir: Vec3,
        length: f32,
        weights: [f32; 3],
    ) {
        let from = origin * self.scale;
        let to = (origin + dir * length) * self.scale;
        let fractions = self.kernels.fractions(from, to);
        for (zone, fraction) in path.iter_mut().zip(fractions) {
            let share = length * fraction;
            for (slot, weight) in zone.iter_mut().zip(weights) {
                *slot = share.mul_add(weight, *slot);
            }
        }
    }
}

/// One straight interior segment: where it starts, its travel direction and its length.
pub(super) struct Segment {
    pub(super) origin: Vec3,
    pub(super) dir: Vec3,
    pub(super) length: f32,
}

/// Adds one interior segment to a ray's path per principal axis and, for a zoned stone, per
/// color zone.
///
/// `weights` says how the segment splits over the principal axes; `None` without a principal
/// frame: the axis path then stays as it is and every zone is read along its ordinary axis.
pub(super) fn add_segment_paths(
    weights: Option<[f32; 3]>,
    zones: Option<&ZoneTrace>,
    segment: &Segment,
    paths: &mut LeafPaths,
) {
    if let Some(weights) = weights {
        for (slot, weight) in paths.principal.iter_mut().zip(weights) {
            let share = segment.length * weight;
            *slot += share;
        }
    }
    if let Some(zones) = zones {
        // The zones' tensors share the material's principal frame; without one every zone is
        // read along its ordinary axis only.
        zones.add_segment(
            &mut paths.zones,
            segment.origin,
            segment.dir,
            segment.length,
            weights.unwrap_or([1.0, 0.0, 0.0]),
        );
    }
}

/// Whether any tensor of `material`'s zoning (the base zone or a shaped zone) is pleochroic: then
/// the tone needs the principal split of the path even when the material's own tensor is not.
pub(super) fn zones_are_pleochroic(material: &GemMaterial) -> bool {
    material.zoning.as_ref().is_some_and(|zoned| {
        (0..=zoned.zones.len())
            .any(|slot| zone_tensor(zoned, slot).is_some_and(AbsorptionTensor::pleochroic))
    })
}

/// The absorption tensor of zone slot `slot` (0 the base zone, then the shaped zones in order).
fn zone_tensor(zoned: &ZonedAbsorption, slot: usize) -> Option<&AbsorptionTensor> {
    if slot == 0 {
        Some(&zoned.base.tensor)
    } else {
        zoned.zone_absorption(slot).map(|zone| &zone.tensor)
    }
}

/// The mean transmittance spectrum of a zoned stone's returned rays at `lambda_nm`:
/// `sum_i w_i exp(-s sum_z sum_p alpha_{z,p}(lambda) D_izp) / sum_i w_i`, with `s` the absorption
/// path scale (`scale`), `alpha_{z,p}` the principal coefficients of zone `z`'s tensor and
/// `D_izp` ray `i`'s path in zone `z` along principal axis `p` (`paths[i]`, parallel to `rays`).
/// Zero when the rays carry no weight.
pub(super) fn zoned_transmittance(
    rays: &[PrincipalRay],
    paths: &[ZonePath],
    zoned: &ZonedAbsorption,
    scale: f64,
    lambda_nm: f64,
) -> f64 {
    let alphas: [[f64; 3]; ZONE_SLOTS] = std::array::from_fn(|slot| {
        zone_tensor(zoned, slot).map_or([0.0; 3], |tensor| principal_alphas(tensor, lambda_nm))
    });
    let (sum, weight_sum) =
        rays.iter()
            .zip(paths)
            .fold((0.0f64, 0.0f64), |(sum, weights), (ray, path)| {
                let w = f64::from(ray.weight);
                let mut depth = 0.0f64;
                for (zone_alphas, zone_path) in alphas.iter().zip(path) {
                    for (alpha, length) in zone_alphas.iter().zip(zone_path) {
                        depth += axis_depth(*alpha, *length);
                    }
                }
                (
                    w.mul_add(body_transmittance(depth, scale), sum),
                    weights + w,
                )
            });
    if weight_sum > 0.0 {
        sum / weight_sum
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
