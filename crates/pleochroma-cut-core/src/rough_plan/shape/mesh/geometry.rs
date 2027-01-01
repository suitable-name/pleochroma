//! The geometric predicates of a [`RoughMesh`](super::RoughMesh): the bounding-volume
//! hierarchy, the ray, box and triangle tests, and polygon clipping.
//!
//! Plain functions over points and triangles; none of them knows the mesh it serves.

use glam::DVec3;

use super::{BvhNode, LEAF_SIZE, STACK};

/// A mesh element count or index as the `u32` the mesh stores. A mesh with more than
/// `u32::MAX` triangles or vertices cannot be represented at all, so overflow is a bug.
pub(super) fn index_u32(index: usize) -> u32 {
    u32::try_from(index).expect("mesh element indices fit u32")
}

/// `x` truncated toward zero as an `i64`, saturating at the ends of the range, with NaN as `0`:
/// the result of `x as i64`, made from the bits of `x` so that no cast is involved.
pub(super) fn saturating_i64(x: f64) -> i64 {
    if x.is_nan() {
        return 0;
    }
    let bits = x.to_bits();
    let negative = bits >> 63 == 1;
    let field = u16::try_from((bits >> 52) & 0x7ff).unwrap_or(0x7ff);
    let exponent = i64::from(field) - 1023;
    if exponent < 0 {
        return 0;
    }
    if exponent >= 63 {
        return if negative { i64::MIN } else { i64::MAX };
    }
    let mantissa = (bits & ((1_u64 << 52) - 1)) | (1_u64 << 52);
    let magnitude = if exponent <= 52 {
        mantissa >> (52 - exponent)
    } else {
        mantissa << (exponent - 52)
    };
    let value = i64::try_from(magnitude).unwrap_or(i64::MAX);
    if negative { -value } else { value }
}

/// The minimum and maximum corner of `points`.
pub(super) fn bounds_of(points: impl Iterator<Item = DVec3>) -> (DVec3, DVec3) {
    points.fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    )
}

#[cfg(test)]
thread_local! {
    /// How many times this thread built a BVH: tests count builds with it.
    pub(super) static BVH_BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The BVH over `tris`: a median split on the longest axis of the centroids, ties by
/// triangle index.
pub(super) fn build_bvh(verts: &[DVec3], tris: &[[u32; 3]]) -> (Vec<BvhNode>, Vec<u32>) {
    #[cfg(test)]
    BVH_BUILDS.with(|count| count.set(count.get() + 1));
    let boxes: Vec<(DVec3, DVec3)> = tris
        .iter()
        .map(|tri| bounds_of(tri.iter().map(|&v| verts[v as usize])))
        .collect();
    let centroids: Vec<DVec3> = boxes.iter().map(|&(lo, hi)| (lo + hi) * 0.5).collect();
    let mut order: Vec<u32> = (0..index_u32(tris.len())).collect();
    let mut nodes = vec![BvhNode::EMPTY];
    let mut work = vec![(0_usize, 0_usize, tris.len())];
    while let Some((slot, start, end)) = work.pop() {
        let (min, max) = order[start..end].iter().fold(
            (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
            |(lo, hi), &t| (lo.min(boxes[t as usize].0), hi.max(boxes[t as usize].1)),
        );
        if end - start <= LEAF_SIZE {
            nodes[slot] = BvhNode {
                min,
                max,
                first: index_u32(start),
                count: index_u32(end - start),
            };
            continue;
        }
        let (c_lo, c_hi) = bounds_of(order[start..end].iter().map(|&t| centroids[t as usize]));
        let spread = c_hi - c_lo;
        let axis = if spread.x >= spread.y && spread.x >= spread.z {
            0
        } else if spread.y >= spread.z {
            1
        } else {
            2
        };
        order[start..end].sort_by(|&a, &b| {
            centroids[a as usize][axis]
                .total_cmp(&centroids[b as usize][axis])
                .then(a.cmp(&b))
        });
        let mid = start + (end - start) / 2;
        let left = nodes.len();
        nodes.push(BvhNode::EMPTY);
        nodes.push(BvhNode::EMPTY);
        nodes[slot] = BvhNode {
            min,
            max,
            first: index_u32(left),
            count: 0,
        };
        work.push((left + 1, mid, end));
        work.push((left, start, mid));
    }
    (nodes, order)
}

/// Visits the triangles of every leaf under a node `enter` accepts; `visit` returns `false` to
/// stop. This is the one traversal of a BVH, for the BVH of a mesh and for one not yet part of
/// a mesh (the self-intersection check and the shell orientation).
pub(super) fn walk(
    bvh: &[BvhNode],
    order: &[u32],
    mut enter: impl FnMut(&BvhNode) -> bool,
    mut visit: impl FnMut(u32) -> bool,
) {
    walk_with(
        bvh,
        order,
        (),
        |node, ()| enter(node).then_some(()),
        |t, ()| visit(t),
    );
}

/// [`walk`] with a state that goes down the tree: `enter` gets a node and the state of its
/// parent (`root` for the root) and returns the node's own, or `None` to skip the node; `visit`
/// gets the state of the leaf it is in. The left child is visited first.
pub(super) fn walk_with<S: Copy>(
    bvh: &[BvhNode],
    order: &[u32],
    root: S,
    mut enter: impl FnMut(&BvhNode, S) -> Option<S>,
    mut visit: impl FnMut(u32, S) -> bool,
) {
    let mut stack = [(0_u32, root); STACK];
    let mut top = 1;
    // Entries pushed while the fixed stack is full. Once it holds any, every later push
    // goes there too and it is popped first, so the visiting order is the one of an
    // unbounded stack; it never allocates for a balanced tree.
    let mut spill: Vec<(u32, S)> = Vec::new();
    loop {
        let (index, parent) = if let Some(entry) = spill.pop() {
            entry
        } else if top > 0 {
            top -= 1;
            stack[top]
        } else {
            break;
        };
        let node = &bvh[index as usize];
        let Some(state) = enter(node, parent) else {
            continue;
        };
        if node.count > 0 {
            for &t in &order[node.first as usize..(node.first + node.count) as usize] {
                if !visit(t, state) {
                    return;
                }
            }
        } else {
            // The left child is popped first.
            for entry in [(node.first + 1, state), (node.first, state)] {
                if spill.is_empty() && top < STACK {
                    stack[top] = entry;
                    top += 1;
                } else {
                    spill.push(entry);
                }
            }
        }
    }
}

/// The `t` at which the line `origin + t dir` enters and leaves the box (the largest entry
/// and the smallest exit over the three slabs); `inv` is `1 / dir`. The line misses the box
/// when the exit is before the entry.
///
/// A direction with a zero component gives an infinite `inv` there: the slab then holds the
/// whole line when the origin lies in it (on its boundary plane too) and none of it otherwise.
/// A plain product would be `0 * inf = NaN` for an origin on the plane.
pub(super) fn ray_box_interval(origin: DVec3, inv: DVec3, min: DVec3, max: DVec3) -> (f64, f64) {
    if inv.is_finite() {
        let t1 = (min - origin) * inv;
        let t2 = (max - origin) * inv;
        return (t1.min(t2).max_element(), t1.max(t2).min_element());
    }
    let (mut enter, mut exit) = (f64::NEG_INFINITY, f64::INFINITY);
    for axis in 0..3 {
        let (near, far) = if inv[axis].is_infinite() {
            if origin[axis] >= min[axis] && origin[axis] <= max[axis] {
                (f64::NEG_INFINITY, f64::INFINITY)
            } else {
                (f64::INFINITY, f64::NEG_INFINITY)
            }
        } else {
            let a = (min[axis] - origin[axis]) * inv[axis];
            let b = (max[axis] - origin[axis]) * inv[axis];
            (a.min(b), a.max(b))
        };
        enter = enter.max(near);
        exit = exit.min(far);
    }
    (enter, exit)
}

/// Whether the ray `origin + t dir`, `t >= 0`, meets the box; `inv` is `1 / dir`.
pub(super) fn ray_meets_box(origin: DVec3, inv: DVec3, min: DVec3, max: DVec3) -> bool {
    let (t_enter, t_exit) = ray_box_interval(origin, inv, min, max);
    t_exit >= t_enter.max(0.0)
}

/// The `t` at which the line `origin + t dir` meets the triangle (Moller-Trumbore, both
/// sides), or `None` when it misses. `t` may be negative; the caller filters.
pub(super) fn ray_triangle_distance(
    origin: DVec3,
    dir: DVec3,
    [first, second, third]: [DVec3; 3],
) -> Option<f64> {
    let (edge1, edge2) = (second - first, third - first);
    let pvec = dir.cross(edge2);
    let det = edge1.dot(pvec);
    if det.abs() <= 1e-18 * edge1.length() * edge2.length() * dir.length() {
        return None;
    }
    let inv = 1.0 / det;
    let tvec = origin - first;
    let along_u = tvec.dot(pvec) * inv;
    if !(0.0..=1.0).contains(&along_u) {
        return None;
    }
    let qvec = tvec.cross(edge1);
    let along_v = dir.dot(qvec) * inv;
    if along_v < 0.0 || along_u + along_v > 1.0 {
        return None;
    }
    Some(edge2.dot(qvec) * inv)
}

/// Whether the ray `origin + t dir`, `t > 0`, meets the triangle (both sides). A hit exactly
/// on an edge may count for both triangles of it; the callers vote over three rays instead of
/// trusting one.
pub(super) fn ray_meets_triangle(origin: DVec3, dir: DVec3, tri: [DVec3; 3]) -> bool {
    ray_triangle_distance(origin, dir, tri).is_some_and(|t| t > 0.0)
}

/// Whether the triangle meets the closed box with the given centre and half extents
/// (Akenine-Moller: the box's three axes, the triangle's plane and the nine cross
/// products of edges and axes).
pub(super) fn triangle_meets_box(centre: DVec3, half: DVec3, tri: [DVec3; 3]) -> bool {
    let v = tri.map(|p| p - centre);
    for axis in 0..3 {
        let lo = v[0][axis].min(v[1][axis]).min(v[2][axis]);
        let hi = v[0][axis].max(v[1][axis]).max(v[2][axis]);
        if lo > half[axis] || hi < -half[axis] {
            return false;
        }
    }
    let edges = [v[1] - v[0], v[2] - v[1], v[0] - v[2]];
    let normal = edges[0].cross(edges[1]);
    if normal.dot(v[0]).abs() > half.dot(normal.abs()) {
        return false;
    }
    for edge in edges {
        for axis in [DVec3::X, DVec3::Y, DVec3::Z] {
            let sep = axis.cross(edge);
            if sep == DVec3::ZERO {
                continue;
            }
            let p = v.map(|q| sep.dot(q));
            let lo = p[0].min(p[1]).min(p[2]);
            let hi = p[0].max(p[1]).max(p[2]);
            let reach = half.dot(sep.abs());
            if lo > reach || hi < -reach {
                return false;
            }
        }
    }
    true
}

/// Writes into `out` the part of the polygon `poly` with `n . p <= limit`
/// (Sutherland-Hodgman). For a non-convex polygon the result may carry zero-width bridges
/// along the clipping line, which change neither its area nor its fan volume.
pub(super) fn clip_halfspace(poly: &[DVec3], n: DVec3, limit: f64, out: &mut Vec<DVec3>) {
    out.clear();
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (sa, sb) = (n.dot(a) - limit, n.dot(b) - limit);
        if sa <= 0.0 {
            out.push(a);
        }
        if (sa <= 0.0) != (sb <= 0.0) {
            out.push(a + (b - a) * (sa / (sa - sb)));
        }
    }
}

/// Half the sum of `a x b` over the edges of the closed polygon: its area times its
/// normal.
pub(super) fn area_vector(poly: &[DVec3]) -> DVec3 {
    let mut sum = DVec3::ZERO;
    for (i, &a) in poly.iter().enumerate() {
        sum += a.cross(poly[(i + 1) % poly.len()]);
    }
    sum * 0.5
}
