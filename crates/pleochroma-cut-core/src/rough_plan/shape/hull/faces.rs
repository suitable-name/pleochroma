//! The triangles of a convex hull built point by point, the planes they bound, and the
//! tolerance both are built with.

use glam::DVec3;

use super::{exact, grow};

/// One triangle of the hull under construction, wound counter-clockwise seen from outside.
pub struct Face {
    /// The point indices.
    pub(super) v: [usize; 3],
    /// The outward unit normal.
    pub(super) n: DVec3,
    /// The plane offset: `n . p == d` on the face.
    pub(super) d: f64,
}

impl Face {
    /// The face through points `a`, `b`, `c` of `pts`.
    pub(super) fn new(pts: &[DVec3], a: usize, b: usize, c: usize) -> Self {
        let n = (pts[b] - pts[a]).cross(pts[c] - pts[a]).normalize_or_zero();
        Self {
            v: [a, b, c],
            n,
            d: n.dot(pts[a]),
        }
    }

    /// The directed edges, in winding order.
    pub(super) const fn edges(&self) -> [(usize, usize); 3] {
        [
            (self.v[0], self.v[1]),
            (self.v[1], self.v[2]),
            (self.v[2], self.v[0]),
        ]
    }
}

/// The index in `pts` that maximises `score`, the first on a tie.
fn argmax(pts: &[DVec3], score: impl Fn(DVec3) -> f64) -> usize {
    let mut best = 0;
    let mut best_score = f64::NEG_INFINITY;
    for (i, &p) in pts.iter().enumerate() {
        let s = score(p);
        if s > best_score {
            best_score = s;
            best = i;
        }
    }
    best
}

/// A tetrahedron of well-spread points of `pts`, as outward-wound faces with its point
/// indices, or `None` when the points are flat to within `eps`.
pub(super) fn first_tetrahedron(pts: &[DVec3], eps: f64) -> Option<([usize; 4], Vec<Face>)> {
    if pts.len() < 4 {
        return None;
    }
    let i0 = argmax(pts, |p| -p.x);
    let p0 = pts[i0];
    let i1 = argmax(pts, |p| p.distance_squared(p0));
    if pts[i1].distance(p0) <= eps {
        return None;
    }
    let dir = (pts[i1] - p0).normalize();
    let i2 = argmax(pts, |p| (p - p0).cross(dir).length_squared());
    let normal = (pts[i1] - p0).cross(pts[i2] - p0).normalize_or_zero();
    if normal == DVec3::ZERO || (pts[i2] - p0).cross(dir).length() <= eps {
        return None;
    }
    let i3 = argmax(pts, |p| (p - p0).dot(normal).abs());
    if (pts[i3] - p0).dot(normal).abs() <= eps {
        return None;
    }
    let ids = [i0, i1, i2, i3];
    let centre = ids.iter().map(|&i| pts[i]).sum::<DVec3>() / 4.0;
    let faces = [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]]
        .iter()
        .map(|&[a, b, c]| {
            let face = Face::new(pts, ids[a], ids[b], ids[c]);
            if face.n.dot(centre) - face.d > 0.0 {
                Face::new(pts, ids[a], ids[c], ids[b])
            } else {
                face
            }
        })
        .collect();
    Some((ids, faces))
}

/// The triangles of the convex hull of `pts`, outward wound; `None` when `pts` has no
/// volume. Points are added in index order, so the result is deterministic.
///
/// On clusters of nearly coincident, nearly coplanar points the float visibility test can
/// contradict itself and the face list starts doubling (see [`exact`]). A triangulated hull
/// of `n` points has at most `2n - 4` faces, so a list longer than that is never a hull: the
/// hull is then built again with exact visibility. So it is when the finished list is not a
/// closed surface that holds every point (see [`exact::float_hull_is_sound`]); a float
/// visibility test that contradicted itself can leave such a list well under the limit. Every
/// input the float test handles consistently keeps its faces bit for bit.
pub(super) fn hull_faces(pts: &[DVec3], eps: f64) -> Option<Vec<Face>> {
    let (seed, mut faces) = first_tetrahedron(pts, eps)?;
    let most_faces = 2 * pts.len();
    for (index, &p) in pts.iter().enumerate() {
        if faces.len() > most_faces {
            return exact::exact_hull_faces(pts, eps);
        }
        if seed.contains(&index) {
            continue;
        }
        let visible: Vec<bool> = faces.iter().map(|f| f.n.dot(p) - f.d > eps).collect();
        if !visible.contains(&true) {
            continue;
        }
        let (gone, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut faces)
            .into_iter()
            .zip(visible)
            .partition(|&(_, is_visible)| is_visible);
        let gone: Vec<Face> = gone.into_iter().map(|(f, _)| f).collect();
        faces = rest.into_iter().map(|(f, _)| f).collect();
        faces.extend(grow::cone_over(pts, &gone, index));
    }
    float_or_exact(pts, eps, faces)
}

/// The finished float hull `faces` of `pts` when it is sound (at most `2n` faces, a closed
/// surface that holds every point), else the exact hull of `pts`.
pub(super) fn float_or_exact(pts: &[DVec3], eps: f64, faces: Vec<Face>) -> Option<Vec<Face>> {
    if faces.len() > 2 * pts.len() || !exact::float_hull_is_sound(pts, &faces, eps) {
        return exact::exact_hull_faces(pts, eps);
    }
    Some(faces)
}

/// How many hull tolerances (1e-6 of the points' size) the offsets of two triangles may differ
/// by and still bound one plane.
///
/// The corners of a flat face of four or more vertices are not coplanar to better than the
/// digits a mesh file stores (six decimals in OBJ text, float32 in STL and PLY), so a smaller
/// tolerance would count one plane per triangle of such a face.
const PLANE_MERGE_EPS: f64 = 1000.0;

/// The distinct planes of `faces`: coplanar triangles collapse to one plane.
///
/// A merged plane takes the largest offset of its triangles, so the planes never cut into the
/// hull that the triangles bound.
pub(super) fn distinct_planes(faces: &[Face], eps: f64) -> Vec<(DVec3, f64)> {
    distinct_planes_up_to(faces, eps, usize::MAX).unwrap_or_default()
}

/// [`distinct_planes`], or `None` as soon as there are more than `cap` of them (a smooth
/// scan, whose count would otherwise cost a quadratic scan of every face).
pub(super) fn distinct_planes_up_to(
    faces: &[Face],
    eps: f64,
    cap: usize,
) -> Option<Vec<(DVec3, f64)>> {
    let mut planes: Vec<(DVec3, f64)> = Vec::new();
    // The offset of the first triangle of each plane: a triangle joins a plane by it, so the
    // offsets a plane has taken on cannot drift one tolerance at a time.
    let mut first_offsets: Vec<f64> = Vec::new();
    for face in faces {
        let known = planes.iter().zip(&first_offsets).position(|(&(n, _), &d)| {
            n.dot(face.n) > 1.0 - 1e-9 && (d - face.d).abs() <= PLANE_MERGE_EPS * eps
        });
        if let Some(at) = known {
            planes[at].1 = planes[at].1.max(face.d);
        } else {
            if planes.len() >= cap {
                return None;
            }
            planes.push((face.n, face.d));
            first_offsets.push(face.d);
        }
    }
    Some(planes)
}

/// The tolerance of the hull of `points`: `1e-9` of their largest extent, never below
/// `1e-21`.
pub(super) fn tolerance_of(points: &[DVec3]) -> f64 {
    let lo = points
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |m, &p| m.min(p));
    let hi = points
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |m, &p| m.max(p));
    1e-9 * (hi - lo).max_element().max(1e-12)
}
