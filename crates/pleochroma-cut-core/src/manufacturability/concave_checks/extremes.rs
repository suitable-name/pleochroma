//! The extents of the flat stone that a concave tool takes away, for the hull-vertex check.

use crate::manufacturability::tool_cull::Plane;
use glam::DVec3;
use pleochroma::geometry::stone_metrics::SolidMesh;

/// Which extremes of the flat stone's bounding box (`lo` and `hi`) the carved stone no longer
/// reaches: `[axis][0]` is the low side and `[axis][1]` the high side, each `true` when the
/// carved mesh's extent on that side falls short of the flat stone's by more than `eps`.
///
/// A tool that removes a vertex of an extreme does not shrink the stone when another vertex or
/// a face still sets that extreme, so the extents, not the vertices, decide.
pub(super) fn shrunk_extremes(
    lo: DVec3,
    hi: DVec3,
    carved: &SolidMesh,
    eps: f64,
) -> [[bool; 2]; 3] {
    let mut carved_lo = DVec3::splat(f64::INFINITY);
    let mut carved_hi = DVec3::splat(f64::NEG_INFINITY);
    for (_, ring) in &carved.rings {
        for &vertex in ring {
            carved_lo = carved_lo.min(vertex);
            carved_hi = carved_hi.max(vertex);
        }
    }
    std::array::from_fn(|axis| {
        [
            carved_lo[axis] > lo[axis] + eps,
            carved_hi[axis] < hi[axis] - eps,
        ]
    })
}

/// The same answer as [`shrunk_extremes`], for a tool whose carved stone cannot be built (it is
/// unbounded or degenerate), read from the flat stone's own corners.
///
/// A corner is removed when it lies strictly inside the tool's `polytope`. A side of the
/// bounding box `(lo, hi)` counts as lost when no corner that is not removed stands on it
/// (within `eps`).
pub(super) fn flat_extremes_lost(
    vertices: &[DVec3],
    polytope: &[Plane],
    (lo, hi): (DVec3, DVec3),
    eps: f64,
) -> [[bool; 2]; 3] {
    let kept: Vec<DVec3> = vertices
        .iter()
        .copied()
        .filter(|&v| !polytope.iter().all(|&(n, m)| n.dot(v) - m < -eps))
        .collect();
    std::array::from_fn(|axis| {
        [
            !kept.iter().any(|v| (v[axis] - lo[axis]).abs() <= eps),
            !kept.iter().any(|v| (v[axis] - hi[axis]).abs() <= eps),
        ]
    })
}

/// Whether the vertex `v` sets an extent of the stone `(lo, hi)` that the carved stone lost.
///
/// `lost` says which sides lost their extreme: from the carved mesh ([`shrunk_extremes`]), or,
/// when the carved stone is unbounded or degenerate and no other warning of this check says so
/// (the carve is silently skipped), from the flat stone's surviving corners
/// ([`flat_extremes_lost`]). N16: the former rule took every removed extreme vertex to shrink
/// the stone, a false positive of the hull-vertex check.
pub(super) fn sets_extent(
    v: DVec3,
    (lo, hi): (DVec3, DVec3),
    eps: f64,
    lost: [[bool; 2]; 3],
) -> bool {
    (0..3).any(|axis| {
        let (low_side, high_side) = lost[axis].into();
        (low_side && (v[axis] - lo[axis]).abs() <= eps)
            || (high_side && (v[axis] - hi[axis]).abs() <= eps)
    })
}
