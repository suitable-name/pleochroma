//! Helpers the transport tests share: oblique camera rays, per-sample seeds and bit views.
//!
//! Declared in `transport/mod.rs` as `test_support`, so the sibling test files import from it
//! instead of each keeping a copy.

use super::super::{camera::Ray, sampling::hash_u32};
use glam::Vec3;

/// A uniform `[-0.5, 0.5]` draw for sample `i` and `salt`.
fn centred(i: u32, salt: u32) -> f32 {
    (hash_u32(i ^ salt) as f32) / 4_294_967_295.0 - 0.5
}

/// An oblique camera ray from above that mostly meets the stone, varied per `i`.
pub(super) fn ray_for(i: u32) -> Ray {
    Ray {
        origin: Vec3::new(centred(i, 0x1111) * 1.4, 2.5, centred(i, 0x2222) * 1.4),
        dir: Vec3::new(centred(i, 0x3333) * 0.8, -1.0, centred(i, 0x4444) * 0.8).normalize(),
    }
}

/// The seed and hero draw of sample `i` of the sequence starting at `base`: `seed = base + i`,
/// `hero = hash_u32(seed) / u32::MAX`.
pub(super) fn seeded(base: u32, i: u32) -> (u32, f32) {
    let seed = base + i;
    (seed, (hash_u32(seed) as f32) / 4_294_967_295.0)
}

/// The bit pattern of a radiance, for bit-for-bit comparisons.
pub(super) fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}
