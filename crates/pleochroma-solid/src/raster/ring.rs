//! Facet ring simplification and the edge flags that travel with it.
//!
//! One ring of a [`pleochroma::geometry::stone_metrics::SolidMesh`] holds far more points
//! than the facet has corners (a 103-tier design has 202 facets but 210 553 ring points).
//! [`simplify_ring`] collapses a ring to its true corners, and [`simplified_edge_flags`]
//! maps the mesh's per-segment visibility flags onto the corners that were kept.

use glam::DVec3;

/// Collapses one facet ring to its true corners.
///
/// Consecutive points closer than `1e-7` of the ring's extent are merged, then every point
/// collinear (within a `1e-6` sine tolerance) with its kept predecessor and successor is
/// dropped, unless the visibility flag changes there.
///
/// `visible[s]` is the flag of the ring segment `s -> s + 1` (cyclic), as in
/// `SolidMesh::edge_visible`; an empty slice (the planar path, where every segment is a
/// facet boundary) or a missing entry counts as visible. A concave stone's cut edge is
/// split into runs of hidden and visible segments by a vertex at each change; that vertex
/// is where the stroke starts or stops, so it is never dropped. Only a point between two
/// segments of equal flag can go, which is what keeps [`simplified_edge_flags`] exact.
///
/// One pass suffices since rings are ordered around the facet boundary; the result lands in
/// `out` (`dedup` is the intermediate buffer, both reused across facets). A convex facet
/// polygon stays convex under this.
pub fn simplify_ring(
    ring: &[DVec3],
    visible: &[bool],
    dedup: &mut Vec<DVec3>,
    out: &mut Vec<DVec3>,
) {
    simplify_ring_scratch(ring, visible, dedup, &mut Vec::new(), out);
}

/// [`simplify_ring`] with the index buffer `source` (the ring index of each deduplicated
/// point) also kept by the caller, so simplifying a mesh's rings allocates nothing per ring.
pub fn simplify_ring_scratch(
    ring: &[DVec3],
    visible: &[bool],
    dedup: &mut Vec<DVec3>,
    source: &mut Vec<usize>,
    out: &mut Vec<DVec3>,
) {
    const SIN_TOL: f64 = 1e-6;
    source.clear();
    dedup.clear();
    out.clear();
    let Some(&first) = ring.first() else {
        return;
    };
    let (mut lo, mut hi) = (first, first);
    for &p in ring {
        lo = lo.min(p);
        hi = hi.max(p);
    }
    let merge_eps = (hi - lo).length().max(1e-12) * 1e-7;

    // `source[k]` is the ring index of `dedup[k]`.
    for (index, &p) in ring.iter().enumerate() {
        if dedup
            .last()
            .is_some_and(|&last| (p - last).length() <= merge_eps)
        {
            continue;
        }
        dedup.push(p);
        source.push(index);
    }
    while dedup.len() > 1 && (dedup[0] - dedup[dedup.len() - 1]).length() <= merge_eps {
        dedup.pop();
        source.pop();
    }
    if dedup.len() < 3 {
        out.extend_from_slice(dedup);
        return;
    }

    let n = dedup.len();
    let mut prev = n - 1;
    for i in 0..n {
        let next = (i + 1) % n;
        let e1 = dedup[i] - dedup[prev];
        let e2 = dedup[next] - dedup[i];
        let collinear = e1.cross(e2).length() <= SIN_TOL * e1.length() * e2.length();
        let same_flag = visible.is_empty()
            || span_flag(ring, visible, source[prev], source[i])
                == span_flag(ring, visible, source[i], source[next]);
        if collinear && same_flag {
            continue;
        }
        out.push(dedup[i]);
        prev = i;
    }
}

/// The flag of the ring path from point `from` to point `to` (cyclic): that of the longest
/// segment it spans. A path of collinear segments of equal flag has that flag; a sub-merge
/// tolerance segment left over from a merged cluster of points never decides.
fn span_flag(ring: &[DVec3], visible: &[bool], from: usize, to: usize) -> bool {
    let n = ring.len();
    let mut best = (f64::NEG_INFINITY, true);
    let mut segment = from;
    loop {
        let length = (ring[(segment + 1) % n] - ring[segment]).length();
        if length > best.0 {
            best = (length, visible.get(segment).copied().unwrap_or(true));
        }
        segment = (segment + 1) % n;
        if segment == to {
            return best.1;
        }
    }
}

/// Maps `SolidMesh::edge_visible` flags of an unsimplified `ring` onto the corners
/// [`simplify_ring`] kept: simplified edge `i -> i + 1` takes the flag of the longest
/// original segment it spans.
///
/// [`simplify_ring`] only ever drops points (it copies the survivors) and never drops one
/// where the flag changes, so every segment a simplified edge spans has the same flag, and a
/// facet boundary stays drawn while a seam inside one facet stays hidden. Each kept corner
/// is found again by exact equality scanning forward through `ring`. If a corner cannot be
/// found (not reachable with `simplify_ring`'s own output) every edge is reported visible
/// rather than dropping a boundary. `visible[s]` is the flag of original segment `s -> s + 1`
/// (cyclic); a missing flag counts as visible.
#[must_use]
pub fn simplified_edge_flags(ring: &[DVec3], simplified: &[DVec3], visible: &[bool]) -> Vec<bool> {
    let all_visible = || vec![true; simplified.len()];
    let mut source = Vec::with_capacity(simplified.len());
    let mut cursor = 0;
    for corner in simplified {
        let Some(offset) = ring
            .get(cursor..)
            .and_then(|rest| rest.iter().position(|p| p == corner))
        else {
            return all_visible();
        };
        source.push(cursor + offset);
        cursor += offset + 1;
    }
    (0..source.len())
        .map(|i| span_flag(ring, visible, source[i], source[(i + 1) % source.len()]))
        .collect()
}
