//! The zone-resolved tint of a zoned material, shared by the Ray-Traced engine and the
//! stone shadow.
//!
//! A zoned material absorbs along an interior segment by the sum over its zones of each zone's
//! coefficient times the length of the segment inside that zone, exactly as the path tracer reads
//! it (`optics::raytracer::zoned`): the same zone kernels split the segment into fractions, the
//! segment is scaled by `absorption_path_scale`, and the base zone comes first.
//!
//! Each zone gets its own [`BinnedAbsorption`], built like the unzoned material's (same
//! illuminant bins, one mode layout for every zone, so the bins add). A branch carries a
//! [`ZonePath`], the per-zone length and axis-weighted length it has travelled, and
//! [`ZonedTint::transmission`] turns it into the RGB transmission of the whole path.
//!
//! The GPU Ray-Traced kernel has no zone tables: a zoned material that has this tint is declined
//! there (`WhittedGpuRenderer::prepare`) and renders on the CPU.

use glam::Vec3;

use super::tint::{ABSORPTION_BINS, BinnedAbsorption, bin_weights, optic_axis};
use crate::{
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{AbsorptionUnit, GemMaterial},
        raytracer::{
            EnvironmentSource,
            zoned::{PreparedZoneKernels, ZONE_SLOTS},
        },
        zoning::MAX_ZONES,
    },
    simd::exp_f32x8,
};

/// The zone kernels and the path scale of `material`, or `None` when the tracer uses no zones for
/// it. The one place the conditions live: [`ZonedTint::new`] and [`renders_zones`] both read it.
fn usable_zone_kernels(material: &GemMaterial) -> Option<(PreparedZoneKernels, f32)> {
    let zoning = material.zoning.as_ref()?;
    let path_scale = material.absorption_path_scale;
    if material.absorption_unit != AbsorptionUnit::PerMm || path_scale.is_nan() || path_scale <= 0.0
    {
        return None;
    }
    let kernels = PreparedZoneKernels::new(zoning).ok()?;
    Some((kernels, path_scale))
}

/// Whether the Ray-Traced engine renders `material` by zone: exactly when [`ZonedTint::new`]
/// gives a tint. The GPU Ray-Traced kernel declines such a material.
#[must_use]
pub fn renders_zones(material: &GemMaterial) -> bool {
    usable_zone_kernels(material).is_some()
}

/// What a branch has travelled inside a zoned stone: per zone slot (the base zone first), the
/// model units of path and the axis-weighted share of them (see [`BinnedAbsorption::axial`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZonePath {
    /// Model units travelled inside each zone.
    pub length: [f32; ZONE_SLOTS],
    /// `cos^2` of each segment's angle to the optic axis times its length inside each zone.
    pub axial: [f32; ZONE_SLOTS],
}

impl ZonePath {
    /// Nothing travelled.
    pub const EMPTY: Self = Self {
        length: [0.0; ZONE_SLOTS],
        axial: [0.0; ZONE_SLOTS],
    };

    /// This path continued by `segment`.
    pub fn add(&mut self, segment: &Self) {
        for (total, part) in self.length.iter_mut().zip(&segment.length) {
            *total += part;
        }
        for (total, part) in self.axial.iter_mut().zip(&segment.axial) {
            *total += part;
        }
    }
}

/// The per-zone binned absorption of a zoned material, with the kernels that split a segment over
/// the zones.
pub struct ZonedTint {
    kernels: PreparedZoneKernels,
    /// The base zone first, then the shaped zones in order.
    zones: Vec<BinnedAbsorption>,
    /// Each bin's share of the illuminant's linear-sRGB white (the zones' own weights stay empty
    /// when a zone has no absorption, so the sum is read from here).
    weights: [Vec3; ABSORPTION_BINS],
    /// Absorption modes of every zone (`1`, `2` or `3`).
    modes: u8,
    /// Unit optic axis `axial` is measured along (the unzoned material's).
    axis: Vec3,
    /// Stone millimetres per model unit, the factor the kernels' input needs.
    path_scale: f32,
}

impl ZonedTint {
    /// The zone-resolved tint of `material`, or `None` when it has no zones the tracer would use
    /// (no zoning, a unit other than per millimetre, a zoning that fails its own validation, or no
    /// absorption scale): the tint is then the unzoned one, as the tracer treats it.
    #[must_use]
    pub fn new(material: &GemMaterial, environment: EnvironmentSource<'_>) -> Option<Self> {
        let (kernels, path_scale) = usable_zone_kernels(material)?;
        let zoning = material.zoning.as_ref()?;
        let tensors: Vec<&AbsorptionTensor> = std::iter::once(&zoning.base.tensor)
            .chain(
                zoning
                    .zones
                    .iter()
                    .take(MAX_ZONES)
                    .map(|zone| &zone.absorption.tensor),
            )
            .collect();
        // The spectral tracers read a `beta_ray` set on a biaxial host only (as `tint` does).
        let biaxial = material.biaxial_delta_beta_alpha.is_some()
            && tensors.iter().any(|tensor| tensor.beta_ray.is_some());
        let pleochroic = tensors.iter().any(|tensor| tensor.pleochroic());
        let axis = optic_axis(material);
        let zones = tensors
            .iter()
            .map(|tensor| {
                let ordinary: &[AbsorptionBand] = &tensor.o_ray;
                let extraordinary: &[AbsorptionBand] = &tensor.e_ray;
                let beta = tensor.beta_ray.as_deref().unwrap_or(ordinary);
                let modes: Vec<&[AbsorptionBand]> = if biaxial {
                    vec![ordinary, beta, extraordinary]
                } else if pleochroic {
                    vec![ordinary, extraordinary]
                } else {
                    vec![ordinary]
                };
                BinnedAbsorption::new(
                    &modes,
                    (pleochroic && !biaxial).then_some(axis),
                    path_scale,
                    environment,
                )
            })
            .collect();
        Some(Self {
            kernels,
            zones,
            weights: bin_weights(environment),
            modes: if biaxial {
                3
            } else if pleochroic {
                2
            } else {
                1
            },
            axis,
            path_scale,
        })
    }

    /// The binned absorption of each zone, the base zone first.
    #[must_use]
    pub fn zones(&self) -> &[BinnedAbsorption] {
        &self.zones
    }

    /// Absorption modes of every zone.
    #[must_use]
    pub fn modes(&self) -> usize {
        usize::from(self.modes)
    }

    /// The part of the interior segment `from..to` (model units) of unit direction `dir` and
    /// `length` model units that lies in each zone.
    #[must_use]
    pub fn segment(&self, from: Vec3, to: Vec3, dir: Vec3, length: f32) -> ZonePath {
        let shares = self
            .kernels
            .fractions(from * self.path_scale, to * self.path_scale);
        let cosine = dir.dot(self.axis);
        let cosine_squared = cosine * cosine;
        let lengths: [f32; ZONE_SLOTS] = shares.map(|share| length * share);
        ZonePath {
            length: lengths,
            axial: lengths.map(|zone_length| cosine_squared * zone_length),
        }
    }

    /// The optical depth of `bin` in absorption `mode` over `path`: the sum over the zones the
    /// path touches of `term(p, q, length, axial)`, the zone's own depth.
    #[must_use]
    pub fn depth(
        &self,
        mode: usize,
        bin: usize,
        path: &ZonePath,
        term: impl Fn(f32, f32, f32, f32) -> f32,
    ) -> f32 {
        let mut depth = 0.0_f32;
        for ((zone, &length), &axial) in self.zones.iter().zip(&path.length).zip(&path.axial) {
            if length > 0.0 {
                depth += term(zone.p[mode][bin], zone.q[mode][bin], length, axial);
            }
        }
        depth
    }

    /// The RGB transmission of `path`, averaged over the modes: the zoned twin of
    /// [`BinnedAbsorption::transmission`], with the same fused depth `p * length + q * axial`
    /// summed over the zones, so a path inside one zone transmits exactly what that zone's own
    /// binned absorption does.
    #[must_use]
    pub fn transmission(&self, path: &ZonePath) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for mode in 0..self.modes() {
            for first in (0..ABSORPTION_BINS).step_by(8) {
                let exponents: [f32; 8] = std::array::from_fn(|lane| {
                    -self.depth(mode, first + lane, path, |p, q, length, axial| {
                        p.mul_add(length, q * axial)
                    })
                });
                for (lane, transmitted) in exp_f32x8(exponents).into_iter().enumerate() {
                    sum = self.weights[first + lane].mul_add(Vec3::splat(transmitted), sum);
                }
            }
        }
        sum * (1.0 / f32::from(self.modes))
    }
}

#[cfg(test)]
mod tests;
