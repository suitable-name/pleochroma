//! Closed triangle shells for [`ZoneShape::MeshShell`](super::ZoneShape::MeshShell): the
//! validity check and the segment-line intersection (f64, sharp edges).
//!
//! Containment is by crossing parity along the whole line through the segment: with a closed
//! shell the line is outside before its first crossing, so it is inside between crossings 1
//! and 2, 3 and 4, and so on. There is no acceleration structure: the shell has at most
//! [`MAX_MESH_TRIANGLES`](super::MAX_MESH_TRIANGLES) triangles and every query tests all of them
//! (Moller-Trumbore). At that size a BVH would cost more in set-up and branching than it saves.

use super::{MAX_MESH_TRIANGLES, MeshProblem};
use std::collections::BTreeMap;

/// Crossings closer than this in the segment parameter are one crossing (a line through a
/// shared edge or vertex hits several triangles).
const MERGE_T: f64 = 1e-12;
/// Barycentric slack so that a line through a shared edge hits at least one of its triangles.
const BARY_EPS: f64 = 1e-12;

/// A copy of a shell's geometry, as held by a [`ZoneKernel`](super::ZoneKernel).
#[derive(Debug, Clone)]
pub(super) struct MeshData {
    vertices: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    /// The corners of the box that holds every vertex, widened by [`BOX_MARGIN`] of its size.
    box_lo: [f64; 3],
    box_hi: [f64; 3],
}

/// The share of the box size by which the bounding box is widened, so that the barycentric slack
/// of the triangle test can never put a crossing outside it.
const BOX_MARGIN: f64 = 1e-6;

impl MeshData {
    pub(super) fn new(vertices: Vec<[f64; 3]>, triangles: Vec<[u32; 3]>) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for vertex in &vertices {
            lo = std::array::from_fn(|axis| lo[axis].min(vertex[axis]));
            hi = std::array::from_fn(|axis| hi[axis].max(vertex[axis]));
        }
        let margin: [f64; 3] =
            std::array::from_fn(|axis| BOX_MARGIN * (hi[axis] - lo[axis]).abs().max(1e-9));
        Self {
            vertices,
            triangles,
            box_lo: std::array::from_fn(|axis| lo[axis] - margin[axis]),
            box_hi: std::array::from_fn(|axis| hi[axis] + margin[axis]),
        }
    }

    /// Whether the line `p0 + t dv` (all `t`) misses the bounding box, so that it cannot cross
    /// the shell. False when the box or the line is not finite.
    fn line_misses_box(&self, p0: [f64; 3], dv: [f64; 3]) -> bool {
        let mut t_near = f64::NEG_INFINITY;
        let mut t_far = f64::INFINITY;
        for (((&lo, &hi), &p), &d) in self.box_lo.iter().zip(&self.box_hi).zip(&p0).zip(&dv) {
            if !(lo.is_finite() && hi.is_finite() && p.is_finite() && d.is_finite()) {
                return false;
            }
            if d == 0.0 {
                if p < lo || p > hi {
                    return true;
                }
            } else {
                let a = (lo - p) / d;
                let b = (hi - p) / d;
                t_near = t_near.max(a.min(b));
                t_far = t_far.min(a.max(b));
            }
        }
        t_near > t_far
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[1].mul_add(b[1], a[0] * b[0]))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[2].mul_add(-b[1], a[1] * b[2]),
        a[0].mul_add(-b[2], a[2] * b[0]),
        a[1].mul_add(-b[0], a[0] * b[1]),
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Checks that the shell is a closed, consistently wound, non-degenerate triangle mesh.
pub(super) fn check(vertices: &[[f64; 3]], triangles: &[[u32; 3]]) -> Result<(), MeshProblem> {
    if triangles.len() < 4 {
        return Err(MeshProblem::TooFewTriangles);
    }
    if triangles.len() > MAX_MESH_TRIANGLES {
        return Err(MeshProblem::TooManyTriangles);
    }
    if vertices.iter().any(|v| !v.iter().all(|c| c.is_finite())) {
        return Err(MeshProblem::NotFinite);
    }
    let n = vertices.len();
    let mut volume6 = 0.0;
    let mut edges: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    for tri in triangles {
        if tri.iter().any(|&i| (i as usize) >= n) {
            return Err(MeshProblem::IndexOutOfRange);
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[0] == tri[2] {
            return Err(MeshProblem::DegenerateTriangle);
        }
        let v0 = vertices[tri[0] as usize];
        let v1 = vertices[tri[1] as usize];
        let v2 = vertices[tri[2] as usize];
        let e1 = sub(v1, v0);
        let e2 = sub(v2, v0);
        let area2 = norm(cross(e1, e2));
        if area2 <= 1e-12 * norm(e1) * norm(e2) || area2 == 0.0 {
            return Err(MeshProblem::DegenerateTriangle);
        }
        volume6 += dot(v0, cross(v1, v2));
        for (a, b) in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            *edges.entry((a, b)).or_insert(0) += 1;
        }
    }
    if edges.values().any(|&count| count > 1) {
        return Err(MeshProblem::InconsistentWinding);
    }
    if edges.keys().any(|&(a, b)| !edges.contains_key(&(b, a))) {
        return Err(MeshProblem::NotClosed);
    }
    if volume6 == 0.0 {
        return Err(MeshProblem::ZeroVolume);
    }
    Ok(())
}

/// Whether `p` (zone frame) is inside the shell: the crossing parity of the line through `p`,
/// which is the crossing count of the ray from `p` to infinity (the line is outside before its
/// first crossing, so `p` is inside exactly when an odd number of crossings lie behind it).
///
/// The direction is fixed and skew to the axes so that an axis-aligned shell is not grazed along
/// an edge. A point exactly on the shell is not defined.
pub(super) fn contains_point(mesh: &MeshData, p: [f64; 3]) -> bool {
    let spans = line_spans(
        mesh,
        p,
        [0.577_350_269_189_625_8, 0.309_016_994_374_947_4, 0.754_7],
    );
    spans.first().is_some_and(|&(a, _)| a <= 0.0)
}

/// The sorted spans of `t` in `[0, 1]` where the segment `p0 + t dv` is inside the shell.
///
/// A triangle with a vertex index past the vertex list is skipped, so a shell that
/// [`check`] would refuse cannot panic here.
pub(super) fn line_spans(mesh: &MeshData, p0: [f64; 3], dv: [f64; 3]) -> Vec<(f64, f64)> {
    if mesh.line_misses_box(p0, dv) {
        return Vec::new();
    }
    let dv_len = norm(dv);
    // Every triangle crosses the line at most once, and a shell holds at most
    // `MAX_MESH_TRIANGLES` of them, so the crossings fit a fixed buffer.
    let mut hits = [0.0_f64; MAX_MESH_TRIANGLES];
    let mut hit_count = 0;
    for tri in &mesh.triangles {
        if hit_count == MAX_MESH_TRIANGLES {
            break;
        }
        let (Some(&v0), Some(&v1), Some(&v2)) = (
            mesh.vertices.get(tri[0] as usize),
            mesh.vertices.get(tri[1] as usize),
            mesh.vertices.get(tri[2] as usize),
        ) else {
            continue;
        };
        let e1 = sub(v1, v0);
        let e2 = sub(v2, v0);
        let pvec = cross(dv, e2);
        let det = dot(e1, pvec);
        if det.abs() <= 1e-14 * norm(e1) * norm(e2) * dv_len {
            continue; // parallel to the triangle plane
        }
        let inv = 1.0 / det;
        let tvec = sub(p0, v0);
        let u = dot(tvec, pvec) * inv;
        if !(-BARY_EPS..=1.0 + BARY_EPS).contains(&u) {
            continue;
        }
        let qvec = cross(tvec, e1);
        let v = dot(dv, qvec) * inv;
        if v < -BARY_EPS || u + v > 1.0 + BARY_EPS {
            continue;
        }
        hits[hit_count] = dot(e2, qvec) * inv;
        hit_count += 1;
    }
    let hits = &mut hits[..hit_count];
    hits.sort_by(f64::total_cmp);

    // Merge crossings that are the same hit seen through several triangles, in place.
    let mut crossing_count = 0;
    let mut read = 0;
    while read < hit_count {
        let t = hits[read];
        read += 1;
        if crossing_count > 0 && t - hits[crossing_count - 1] <= MERGE_T {
            continue;
        }
        hits[crossing_count] = t;
        crossing_count += 1;
    }
    let crossings = &hits[..crossing_count];

    let mut spans = Vec::new();
    let mut i = 0;
    while i < crossings.len() {
        let lo = crossings[i];
        // An odd leftover crossing leaves the line inside for good.
        let hi = crossings.get(i + 1).copied().unwrap_or(f64::INFINITY);
        let a = lo.max(0.0);
        let b = hi.min(1.0);
        if b > a {
            spans.push((a, b));
        }
        i += 2;
    }
    spans
}
