// Adapted from pleochroma geometry/stone_metrics/{vertices,mod}.rs; MIT.
// Copyright (c) 2026 Niklas Gussek. Full license: LICENSE-MIT.
use glam::DVec3;
const VERTEX_DEDUP: f64 = 1e-6;
/// A vertex within this absolute distance of a plane counts as lying on its face.
pub(super) const EPS_FACE: f64 = 2e-5;
/// One deduplicated vertex of the solid.
pub(super) struct SolidVertex {
    pub(super) v: DVec3,
}

/// Accepted vertices in first-seen order, with an `x`-sorted index that
/// narrows the duplicate check.
///
/// `verts` keeps the push order of [`insert_if_new`](Self::insert_if_new),
/// which the divergence-theorem sum depends on. `by_x` is internal.
#[derive(Default)]
pub(super) struct VertexAccumulator {
    pub(super) verts: Vec<SolidVertex>,
    /// Indices into `verts`, kept sorted ascending by `verts[i].v.x`.
    by_x: Vec<usize>,
}

impl VertexAccumulator {
    /// Inserts `v` unless an accepted vertex lies within [`VERTEX_DEDUP`] of it
    /// on every axis.
    ///
    /// Same result as a linear scan: a vertex outside the `x` window fails the
    /// `x` check alone, so only the window is compared.
    pub(super) fn insert_if_new(&mut self, v: DVec3) {
        let verts = &self.verts;
        let lo = self
            .by_x
            .partition_point(|&i| verts[i].v.x < v.x - VERTEX_DEDUP);
        let hi = self
            .by_x
            .partition_point(|&i| verts[i].v.x <= v.x + VERTEX_DEDUP);
        for &i in &self.by_x[lo..hi] {
            if (self.verts[i].v - v).abs().max_element() < VERTEX_DEDUP {
                return;
            }
        }
        let idx = self.verts.len();
        self.verts.push(SolidVertex { v });
        let pos = self.by_x.partition_point(|&i| self.verts[i].v.x < v.x);
        self.by_x.insert(pos, idx);
    }
}

/// Drops duplicate planes so a repeated plane cannot double-count its face
/// area. The first occurrence wins.
///
/// Two planes are duplicates when their normals coincide under
/// [`normals_coincide`] (the `.asc` plane builder's rule) and their offsets
/// differ by at most a relative `1e-9` of the larger offset magnitude (`<=`, so
/// exact repeats at offset `0` still merge), as in the CPU twin
/// `pleochroma::geometry::stone_metrics` `vertices.rs`.
///
/// The threshold only separates exact repeats from everything else. It runs before
/// the offsets are normalised, and it is relative so that it does not grow past
/// [`EPS_FACE`] on a small design; planes that are merely close are merged
/// afterwards, at normalised scale, by [`merge_near_parallel`].
pub(super) fn dedup_planes(planes: &[(DVec3, f64)]) -> Vec<(DVec3, f64)> {
    let mut out: Vec<(DVec3, f64)> = Vec::with_capacity(planes.len());
    for &(n, m) in planes {
        let dup = out.iter().any(|&(n2, m2)| {
            normals_coincide(n, n2) && (m - m2).abs() <= 1e-9 * m.abs().max(m2.abs())
        });
        if !dup {
            out.push((n, m));
        }
    }
    out
}

/// Merges planes of normalised offsets whose normals coincide and whose offsets differ by
/// less than [`EPS_FACE`], keeping the smaller offset (the binding one) at the position of
/// the first. `origin[i]` is the caller's index of `planes[i]`; the merged plane takes the
/// index of the plane it was kept from.
///
/// A face collects every vertex within [`EPS_FACE`] of its plane, so two such planes would
/// own the same ring.
pub(super) fn merge_near_parallel(planes: &mut Vec<(DVec3, f64)>, origin: &mut Vec<usize>) {
    let mut kept: Vec<(DVec3, f64)> = Vec::with_capacity(planes.len());
    let mut kept_origin: Vec<usize> = Vec::with_capacity(planes.len());
    for (&(n, m), &o) in planes.iter().zip(origin.iter()) {
        let twin = kept
            .iter()
            .position(|&(n2, m2)| normals_coincide(n, n2) && (m - m2).abs() < EPS_FACE);
        if let Some(j) = twin {
            if m < kept[j].1 {
                kept[j] = (n, m);
                kept_origin[j] = o;
            }
        } else {
            kept.push((n, m));
            kept_origin.push(o);
        }
    }
    *planes = kept;
    *origin = kept_origin;
}

pub(super) fn dedup_origin_indices(
    original: &[(DVec3, f64)],
    deduped: &[(DVec3, f64)],
) -> Vec<usize> {
    let same = |a: (DVec3, f64), b: (DVec3, f64)| {
        a.0.x.to_bits() == b.0.x.to_bits()
            && a.0.y.to_bits() == b.0.y.to_bits()
            && a.0.z.to_bits() == b.0.z.to_bits()
            && a.1.to_bits() == b.1.to_bits()
    };
    let mut out = Vec::with_capacity(deduped.len());
    let mut cursor = 0usize;
    for &d in deduped {
        while cursor < original.len() && !same(original[cursor], d) {
            cursor += 1;
        }
        // `cursor == original.len()` would mean `deduped` holds a plane that
        // `dedup_planes` could not have produced. Clamp rather than panic.
        out.push(cursor.min(original.len().saturating_sub(1)));
        cursor += 1;
    }
    out
}

/// Power-of-two scale rounding shared by the solid normalization and the geometry arrangement
/// proof, whose scaling must stay bit-identical to the solid path (see `gpu_geometry::cuda`).
pub(crate) fn pow2_scale_norm(scale: f64) -> f64 {
    const MANTISSA: u64 = (1 << 52) - 1;
    /// 2^64, lifts a subnormal into the normal range.
    const SUBNORMAL_LIFT: f64 = 18_446_744_073_709_551_616.0;
    if !(scale.is_finite() && scale > 0.0) {
        return 1.0;
    }
    // `scale` is positive, so the sign bit is clear and `bits >> 52` is the biased exponent.
    let raw = scale.to_bits();
    let (bits, lift) = if raw >> 52 == 0 {
        ((scale * SUBNORMAL_LIFT).to_bits(), 64_i64)
    } else {
        (raw, 0_i64)
    };
    let biased = i64::from(u16::try_from(bits >> 52).unwrap_or(1023));
    let mantissa = f64::from_bits((bits & MANTISSA) | (1023_u64 << 52));
    let mut exponent = biased - 1023 - lift;
    if mantissa >= std::f64::consts::SQRT_2 {
        exponent += 1;
    }
    let biased_out = u64::try_from((exponent + 1023).clamp(1, 2046)).unwrap_or(1023);
    f64::from_bits(biased_out << 52)
}

fn normals_coincide(a: DVec3, b: DVec3) -> bool {
    let (a_hat, b_hat) = (a.normalize_or_zero(), b.normalize_or_zero());
    1.0 - a_hat.dot(b_hat) <= 2e-7
}
