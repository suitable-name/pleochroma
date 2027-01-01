//! Zone-resolved absorption of the shadow photons.
//!
//! A zoned material absorbs along an interior segment by the sum over its zones of each zone's
//! coefficient times the length of the segment inside that zone, exactly as the path tracer reads
//! it (`optics::raytracer::zoned`). The photons of the stone shadow follow the same rule, so a
//! bicolor stone throws a shadow and caustic tinted by the zones its photons crossed, not by the
//! base zone alone.
//!
//! The zones, their binned absorption and the split of a segment over them are the Ray-Traced
//! engine's own (`renderer::whitted::zoned_tint::ZonedTint`); this module only averages the
//! optical depth over the shadow bands.

#[cfg(test)]
use super::TRAY_SHADOW_BANDS;
use crate::{
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
    renderer::whitted::zoned_tint::ZonedTint,
};
use glam::Vec3;

/// The per-zone binned absorption of a zoned material, with the kernels that split a segment
/// over the zones.
pub(super) struct ZonedAbsorptionMap {
    tint: ZonedTint,
}

impl ZonedAbsorptionMap {
    /// The zone-resolved absorption of `material`, or `None` when it has no zones the tracer
    /// would use (no zoning, a unit other than per millimetre, or a zoning that fails its own
    /// validation): the shadow then keeps the unzoned absorption, as the tracer does.
    pub(super) fn new(material: &GemMaterial, environment: EnvironmentSource<'_>) -> Option<Self> {
        ZonedTint::new(material, environment).map(|tint| Self { tint })
    }

    /// Transmittance of the traced band, with optical depth summed over intersected zones.
    pub(super) fn transmittance_at(
        &self,
        from: Vec3,
        to: Vec3,
        dir: Vec3,
        length: f32,
        band: usize,
    ) -> f32 {
        let path = self.tint.segment(from, to, dir, length);
        let modes = self.tint.modes();
        let mut sum = 0.0_f32;
        for mode in 0..modes {
            for bin in [2 * band, 2 * band + 1] {
                let depth = self
                    .tint
                    .depth(mode, bin, &path, |p, q, zone_length, axial| {
                        let along = p * zone_length;
                        let across = q * axial;
                        along + across
                    });
                sum += (-depth).exp();
            }
        }
        sum / (2 * modes) as f32
    }

    #[cfg(test)]
    pub(super) fn transmittance(
        &self,
        from: Vec3,
        to: Vec3,
        dir: Vec3,
        length: f32,
    ) -> [f32; TRAY_SHADOW_BANDS] {
        std::array::from_fn(|band| self.transmittance_at(from, to, dir, length, band))
    }
}
