//! The path signature of the guide prepass: a hash of the facets the un-jittered centre ray
//! meets inside the stone (see the parent module's "Path signature" section). Plain `f32`
//! operations only, so `wasm32` and x86 hash the same signature for the same pixel.

use crate::{
    geometry::tool::PreparedTools,
    optics::raytracer::{HitRecord, Ray, intersect_stone::intersect_stone_soa},
    simd::PlanesSoA32,
};
use glam::Vec3;

/// Interior hits the path signature follows after the entry refraction.
pub const SIGNATURE_BOUNCES: usize = 3;
/// Set on the facet word of the interior hit the ray leaves the stone through.
///
/// Facet ids must stay below 0x7FFF: `0x7FFF | SIG_EXIT_BIT` would equal [`SIG_ESCAPE`].
pub(super) const SIG_EXIT_BIT: u32 = 0x8000;
/// Facet word of a ray that leaves the stone without meeting another facet.
const SIG_ESCAPE: u32 = 0xFFFF;
/// Offset along the new direction before the next interior intersection: the tracer's own
/// self-hit epsilon (`transport::bounce`).
const SIG_SELF_HIT_EPS: f32 = 1.0e-4;

/// One FNV-1a round over the four little-endian bytes of `word`.
#[inline]
pub(super) const fn fnv_mix(mut hash: u32, word: u32) -> u32 {
    let mut shift = 0;
    while shift < 32 {
        hash ^= (word >> shift) & 0xFF;
        hash = hash.wrapping_mul(0x0100_0193);
        shift += 8;
    }
    hash
}

/// Plain `x*x + y*y + z*z` dot product (no fused multiply-add).
///
/// Each product is rounded into its own binding first: a fused multiply-add rounds once
/// where wasm32 rounds twice, so x86 and wasm would hash different signatures for the
/// same pixel.
#[inline]
fn dot3(a: Vec3, b: Vec3) -> f32 {
    let px = a.x * b.x;
    let py = a.y * b.y;
    let pz = a.z * b.z;
    px + py + pz
}

/// Normalises `v` with plain operations, or returns it unchanged when it has no length.
#[inline]
fn unit(v: Vec3) -> Vec3 {
    let len = dot3(v, v).sqrt();
    if len > 0.0 { v / len } else { v }
}

/// The path signature of the centre ray whose first hit is `first`, or `0` when `n_d <= 1`.
///
/// Refracts into the stone at index `n_d` (Snell, ordinary ray), then follows up to
/// [`SIGNATURE_BOUNCES`] interior hits: total internal reflection continues the walk, the
/// first hit that transmits ends it with [`SIG_EXIT_BIT`] set, a ray that finds no further
/// facet ends it with [`SIG_ESCAPE`]. The facet words are folded with FNV-1a, so two pixels
/// share a signature exactly when their rays met the same facets in the same order. Plain
/// `f32` operations only (see the module docs). The Snell arithmetic rounds every product
/// into its own binding so it stays unfused: an FMA would change the refracted direction in
/// the last bit and so the facet hash on x86 vs wasm32.
pub(super) fn path_signature(
    ray: Ray,
    first: &HitRecord,
    soa: &PlanesSoA32,
    tools: &PreparedTools,
    n_d: f32,
) -> u32 {
    if n_d.is_nan() || n_d <= 1.0 {
        return 0;
    }
    let mut hash = fnv_mix(
        0x811c_9dc5,
        u32::try_from(first.facet_idx).expect("the facet index fits u32"),
    );

    // Entry refraction, air -> stone.
    let incident = unit(ray.dir);
    let cos_i = (-dot3(incident, first.normal)).max(0.0);
    let eta = 1.0 / n_d;
    let cos_entry_sq = cos_i * cos_i;
    let sin_i_sq = 1.0 - cos_entry_sq;
    let eta_sq = eta * eta;
    let eta_sin_sq = eta_sq * sin_i_sq;
    let k = 1.0 - eta_sin_sq;
    if k <= 0.0 {
        return fnv_mix(hash, SIG_ESCAPE).max(1);
    }
    let eta_cos = eta * cos_i;
    let k_root = k.sqrt();
    let mut dir = unit(incident * eta + first.normal * (eta_cos - k_root));
    let mut origin = ray.origin + ray.dir * first.t;

    for _ in 0..SIGNATURE_BOUNCES {
        let probe = Ray {
            origin: origin + dir * SIG_SELF_HIT_EPS,
            dir,
        };
        let Some(hit) = intersect_stone_soa(probe, soa, soa.len(), tools) else {
            hash = fnv_mix(hash, SIG_ESCAPE);
            break;
        };
        origin = probe.origin + dir * hit.t;
        debug_assert!(hit.facet_idx < 0x7FFF, "facet word is 15 bits");
        let facet = u32::try_from(hit.facet_idx & 0x7FFF).expect("masked to 15 bits");
        let cos_t = dot3(dir, hit.normal);
        let cos_hit_sq = cos_t * cos_t;
        let n_sq = n_d * n_d;
        let sin_sq = n_sq * (1.0 - cos_hit_sq);
        if sin_sq > 1.0 {
            // Total internal reflection: the walk continues along the mirrored direction.
            hash = fnv_mix(hash, facet);
            dir = unit(dir - hit.normal * (2.0 * cos_t));
        } else {
            hash = fnv_mix(hash, facet | SIG_EXIT_BIT);
            break;
        }
    }
    // `0` is reserved for "no signature".
    hash.max(1)
}
