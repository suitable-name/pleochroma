//! A bicolor diamond for the tests of the remote batch lanes.
//!
//! A zoned material serialises without its zones, so a request that does not send them ahead
//! makes the worker measure the base material. The tests of each lane check that a fake server
//! which applies the zones it was sent measures the client's zoning, and agrees with the local
//! measurement of the same stone.

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::GemMaterial,
    zoning::{Zone, ZoneAbsorption, ZoneShape, ZonedAbsorption},
};

/// A diamond whose base absorbs red and whose +X half space absorbs blue.
pub(super) fn zoned_diamond() -> GemMaterial {
    let band = |center: f32| {
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            center, 60.0, 1.0,
        )]))
    };
    let mut zoned = ZonedAbsorption::new(band(640.0));
    zoned.zones.push(Zone {
        shape: ZoneShape::HalfSpace {
            normal: glam::DVec3::X,
            offset: 0.0,
        },
        absorption: band(450.0),
    });
    GemMaterial::diamond().with_zoning(zoned)
}

/// [`zoned_diamond`] without its zones: what a worker measures when the zones never arrive.
pub(super) fn unzoned_base() -> GemMaterial {
    let mut base = zoned_diamond();
    base.zoning = None;
    base
}
