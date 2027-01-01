//! Helpers the transport tests share: oblique camera rays, per-sample seeds and bit views.
//!
//! Declared in `transport/mod.rs` as `test_support`, so the sibling test files import from it
//! instead of each keeping a copy.

use super::super::{camera::Ray, sampling::hash_u32};
use glam::Vec3;

/// A uniform `[-0.5, 0.5]` draw for sample `i` and `salt`.
fn centred(i: u32, salt: u32) -> f32 {
    crate::optics::raytracer::unit_from_u32(hash_u32(i ^ salt)) - 0.5
}

/// An oblique camera ray from above that mostly meets the stone, varied per `i`.
pub(super) fn ray_for(i: u32) -> Ray {
    Ray {
        origin: Vec3::new(centred(i, 0x1111) * 1.4, 2.5, centred(i, 0x2222) * 1.4),
        dir: Vec3::new(centred(i, 0x3333) * 0.8, -1.0, centred(i, 0x4444) * 0.8).normalize(),
    }
}

/// The seed and hero draw of sample `i` of the sequence starting at `base`: `seed = base + i`,
/// `hero = unit_from_u32(hash_u32(seed))`.
pub(super) fn seeded(base: u32, i: u32) -> (u32, f32) {
    let seed = base + i;
    (
        seed,
        crate::optics::raytracer::unit_from_u32(hash_u32(seed)),
    )
}

/// The `x` with `hash_u32(x) == target`: the hash is a bijection, undone step by step.
fn hash_preimage(target: u32) -> u32 {
    fn inverse(a: u32) -> u32 {
        let mut inv = a;
        for _ in 0..5 {
            inv = inv.wrapping_mul(2u32.wrapping_sub(a.wrapping_mul(inv)));
        }
        inv
    }
    let mut x = target;
    x ^= x >> 16;
    x = x.wrapping_mul(inverse(0xc2b2_ae35));
    x ^= x >> 13;
    x ^= x >> 26;
    x.wrapping_mul(inverse(0x85eb_ca6b))
}

/// The shared hero draw of the transport
/// tests is `unit_from_u32` of the hash, so the largest hash gives a draw below `1.0`; the bare
/// quotient `hash / (2^32 - 1)` rounds that hash to exactly `1.0`.
#[test]
fn the_shared_test_draw_is_below_one_for_the_largest_hash() {
    let seed = hash_preimage(u32::MAX);
    assert_eq!(hash_u32(seed), u32::MAX, "the preimage inverts the hash");
    let (got_seed, draw) = seeded(seed, 0);
    assert_eq!(got_seed, seed);
    assert!(draw < 1.0, "the largest hash gave {draw}");
    assert_eq!(
        draw.to_bits(),
        crate::optics::raytracer::unit_from_u32(hash_u32(seed)).to_bits()
    );
}

/// The bit pattern of a radiance, for bit-for-bit comparisons.
pub(super) fn bits(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}
