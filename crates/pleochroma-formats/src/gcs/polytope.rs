//! A small deterministic half-space intersection for convex polytopes: the faces
//! of `∩ {n_k·x <= d_k}`, one polygon per half-space, for the `.gcs` writer's
//! vertex lists.
//!
//! Each face starts as a large square on its plane and is clipped by every other
//! half-space in input order (Sutherland-Hodgman). No hashing, no sorting by
//! floating-point keys: the output depends only on the input order.

use super::write::WriteObserver;

/// Points within this signed distance outside a half-space count as inside, for a
/// solid of reach 1 (see [`polytope_faces`]: the tolerance scales with the reach).
const CLIP_EPS: f64 = 1e-10;

/// Consecutive polygon points closer than this are merged, for a solid of reach 1.
pub(super) const MERGE_EPS: f64 = 1e-9;

/// The clipping is repeated at the solid's own size while that size is under this fraction of
/// the one the tolerances came from.
const SETTLED_FRACTION: f64 = 0.25;

/// The most clipping passes. Each one that does not settle shrinks the size by many orders of
/// magnitude; a solid still unsettled after them is too small to resolve and reads as empty.
const MAX_SIZE_PASSES: usize = 8;

/// One half-space `normal·x <= offset` with a unit `normal`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HalfSpace {
    pub(super) normal: [f64; 3],
    pub(super) offset: f64,
}

/// Why no bounded polytope came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PolytopeError {
    /// Some face reaches the starting square's edge: the half-spaces do not
    /// enclose a bounded solid.
    Unbounded,
    /// Every face clipped away: the half-spaces have an empty intersection.
    Empty,
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[2].mul_add(b[2], a[0].mul_add(b[0], a[1] * b[1]))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1].mul_add(b[2], -(a[2] * b[1])),
        a[2].mul_add(b[0], -(a[0] * b[2])),
        a[0].mul_add(b[1], -(a[1] * b[0])),
    ]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    a.map(|c| c * s)
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot(d, d).sqrt()
}

/// A square of half-size `half` centred on the plane's foot point, counter-clockwise
/// seen from outside (along `-normal`).
fn start_square(plane: HalfSpace, half: f64) -> Vec<[f64; 3]> {
    let n = plane.normal;
    // The axis least aligned with `n` gives a well-conditioned tangent.
    let axis = if n[0].abs() <= n[1].abs() && n[0].abs() <= n[2].abs() {
        [1.0, 0.0, 0.0]
    } else if n[1].abs() <= n[2].abs() {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let u = cross(n, axis);
    let u = scale(u, dot(u, u).sqrt().recip());
    let v = cross(n, u);
    // `recip()` above is safe: the writer passes unit normals, and the least-aligned axis
    // gives `|n x axis| >= sqrt(2/3)`, so `u` is never near zero.
    let centre = scale(n, plane.offset);
    [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)]
        .iter()
        .map(|&(a, b)| add(centre, add(scale(u, a * half), scale(v, b * half))))
        .collect()
}

/// Clips `polygon` to the half-space `clip` (Sutherland-Hodgman), counting a point up to
/// `eps` outside as inside.
fn clip_polygon(polygon: &[[f64; 3]], clip: HalfSpace, eps: f64) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(polygon.len() + 1);
    for (k, &current) in polygon.iter().enumerate() {
        let previous = polygon[(k + polygon.len() - 1) % polygon.len()];
        let d_cur = dot(clip.normal, current) - clip.offset;
        let d_prev = dot(clip.normal, previous) - clip.offset;
        let (cur_in, prev_in) = (d_cur <= eps, d_prev <= eps);
        if cur_in != prev_in {
            let t = d_prev / (d_prev - d_cur);
            out.push(add(
                previous,
                scale(
                    [
                        current[0] - previous[0],
                        current[1] - previous[1],
                        current[2] - previous[2],
                    ],
                    t,
                ),
            ));
        }
        if cur_in {
            out.push(current);
        }
    }
    out
}

/// Drops consecutive (and first/last) points closer than `eps`, and anything with fewer
/// than three points left.
fn merge_close_points(polygon: Vec<[f64; 3]>, eps: f64) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> = Vec::with_capacity(polygon.len());
    for p in polygon {
        if out.last().is_none_or(|&q| distance(p, q) > eps) {
            out.push(p);
        }
    }
    while out.len() > 1 && distance(out[0], out[out.len() - 1]) <= eps {
        out.pop();
    }
    if out.len() < 3 { Vec::new() } else { out }
}

/// Every half-space's square clipped by all the others, with tolerances for a solid of `size`.
fn clipped_faces(
    planes: &[HalfSpace],
    size: f64,
    observer: &mut impl WriteObserver,
) -> Vec<Vec<[f64; 3]>> {
    let (half, clip_eps) = (1e3 * size, CLIP_EPS * size);
    planes
        .iter()
        .enumerate()
        .map(|(k, &plane)| {
            let mut polygon = start_square(plane, half);
            for (j, &other) in planes.iter().enumerate() {
                if polygon.is_empty() {
                    break;
                }
                if j != k {
                    observer.clip();
                    polygon = clip_polygon(&polygon, other, clip_eps);
                }
            }
            polygon
        })
        .collect()
}

/// The largest coordinate magnitude of any polygon point, `0` without points.
fn farthest(faces: &[Vec<[f64; 3]>]) -> f64 {
    faces
        .iter()
        .flatten()
        .flatten()
        .copied()
        .map(f64::abs)
        .fold(0.0_f64, f64::max)
}

/// The faces of `∩ {n_k·x <= d_k}`: one polygon per half-space, in input order,
/// counter-clockwise about its outward normal. A half-space that does not touch the
/// polytope (a redundant plane) gets an empty polygon.
///
/// The starting square and both tolerances scale with the solid's size: first the largest
/// `|offset|` (at least 1), then, when the solid turns out much smaller than that, its own
/// largest coordinate. So a solid far from unit size is clipped and merged at its own
/// resolution, also when a redundant plane lies far outside it.
///
/// # Errors
///
/// [`PolytopeError::Unbounded`] when the half-spaces do not enclose a bounded
/// solid, [`PolytopeError::Empty`] when they have an empty intersection.
///
/// `Unbounded` means a face point lies beyond `0.5·half = 500·size`: a bounded solid with
/// a vertex farther out (nearly parallel planes) is reported `Unbounded` as well.
pub(super) fn polytope_faces(
    planes: &[HalfSpace],
    observer: &mut impl WriteObserver,
) -> Result<Vec<Vec<[f64; 3]>>, PolytopeError> {
    let mut size = planes
        .iter()
        .map(|p| p.offset.abs())
        .fold(1.0_f64, f64::max);
    let mut clipped = clipped_faces(planes, size, observer);
    for _ in 1..MAX_SIZE_PASSES {
        let reach = farthest(&clipped);
        if reach <= 0.0 || reach >= SETTLED_FRACTION * size {
            break;
        }
        size = reach;
        clipped = clipped_faces(planes, size, observer);
    }
    let (half, merge_eps) = (1e3 * size, MERGE_EPS * size);
    // Judged before merging: an open solid never settles, so its tolerance is coarse enough
    // to merge a narrow face away, and the set would read as empty.
    if farthest(&clipped) > 0.5 * half {
        return Err(PolytopeError::Unbounded);
    }
    let faces: Vec<_> = clipped
        .into_iter()
        .map(|polygon| merge_close_points(polygon, merge_eps))
        .collect();
    if faces.iter().all(Vec::is_empty) {
        return Err(PolytopeError::Empty);
    }
    Ok(faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn half_space(n: [f64; 3], d: f64) -> HalfSpace {
        let len = dot(n, n).sqrt();
        HalfSpace {
            normal: scale(n, len.recip()),
            offset: d,
        }
    }

    /// Counter-clockwise about `normal`: the polygon's area vector points along it.
    fn is_ccw(polygon: &[[f64; 3]], normal: [f64; 3]) -> bool {
        let mut area = [0.0; 3];
        for k in 0..polygon.len() {
            area = add(area, cross(polygon[k], polygon[(k + 1) % polygon.len()]));
        }
        dot(area, normal) > 0.0
    }

    #[test]
    fn cube_faces_are_unit_squares() {
        let planes: Vec<HalfSpace> = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ]
        .iter()
        .map(|&n| half_space(n, 1.0))
        .collect();
        let faces = polytope_faces(&planes, &mut ()).expect("a cube is bounded");
        assert_eq!(faces.len(), 6);
        for (face, plane) in faces.iter().zip(&planes) {
            assert_eq!(face.len(), 4);
            assert!(is_ccw(face, plane.normal));
            for p in face {
                assert!((dot(plane.normal, *p) - 1.0).abs() < 1e-9);
                assert!(p.iter().all(|c| (c.abs() - 1.0).abs() < 1e-9));
            }
        }
    }

    /// A cube far below or above unit size has the six quadrilaterals of
    /// the unit cube. Fails when the size is floored at 1 or the merge tolerance is
    /// absolute: the faces of the `1e-10` cube collapse. A redundant plane far outside the
    /// small cube must not bring the collapse back.
    #[test]
    fn a_cube_of_any_size_has_the_faces_of_the_unit_cube() {
        let normals = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        for (d, redundant) in [(1.0, false), (1e-10, false), (1e5, false), (1e-10, true)] {
            let mut planes: Vec<HalfSpace> = normals.iter().map(|&n| half_space(n, d)).collect();
            if redundant {
                planes.push(half_space([1.0, 1.0, 1.0], 1.0));
            }
            let faces = polytope_faces(&planes, &mut ()).expect("a cube is bounded");
            assert_eq!(faces.len(), planes.len());
            assert!(faces[6..].iter().all(Vec::is_empty), "half extent {d}");
            for (face, plane) in faces.iter().take(6).zip(&planes) {
                assert_eq!(face.len(), 4, "half extent {d}: {face:?}");
                assert!(is_ccw(face, plane.normal), "half extent {d}");
                for p in face {
                    assert!((dot(plane.normal, *p) / d - 1.0).abs() < 1e-9);
                    assert!(p.iter().all(|c| (c.abs() / d - 1.0).abs() < 1e-9), "{p:?}");
                }
            }
        }
    }

    #[test]
    fn octahedron_faces_are_triangles_on_the_axes() {
        let mut planes = Vec::new();
        for sx in [1.0, -1.0] {
            for sy in [1.0, -1.0] {
                for sz in [1.0, -1.0] {
                    planes.push(half_space([sx, sy, sz], 3.0_f64.sqrt().recip()));
                }
            }
        }
        let faces = polytope_faces(&planes, &mut ()).expect("an octahedron is bounded");
        for (face, plane) in faces.iter().zip(&planes) {
            assert_eq!(face.len(), 3, "{face:?}");
            assert!(is_ccw(face, plane.normal));
            for p in face {
                let mut sorted = p.map(f64::abs);
                sorted.sort_by(f64::total_cmp);
                assert!(sorted[0] < 1e-9 && sorted[1] < 1e-9);
                assert!((sorted[2] - 1.0).abs() < 1e-9);
            }
        }
    }

    /// The clip and merge tolerances scale with the solid's reach, so an octahedron
    /// a million times larger than the unit one still has triangular faces (an absolute
    /// `1e-10` is below the float resolution there and leaves rounding-size slivers).
    #[test]
    fn tolerances_scale_with_the_reach_of_the_solid() {
        for reach in [1e3, 1e6, 1e8] {
            let mut planes = Vec::new();
            for sx in [1.0, -1.0] {
                for sy in [1.0, -1.0] {
                    for sz in [1.0, -1.0] {
                        planes.push(half_space([sx, sy, sz], reach * 3.0_f64.sqrt().recip()));
                    }
                }
            }
            let faces = polytope_faces(&planes, &mut ()).expect("an octahedron is bounded");
            for (face, plane) in faces.iter().zip(&planes) {
                assert_eq!(face.len(), 3, "reach {reach}: {face:?}");
                assert!(is_ccw(face, plane.normal), "reach {reach}");
            }
        }
    }

    #[test]
    fn open_and_empty_sets_are_errors() {
        let open = [
            half_space([1.0, 0.0, 0.0], 1.0),
            half_space([0.0, 1.0, 0.0], 1.0),
        ];
        assert_eq!(
            polytope_faces(&open, &mut ()),
            Err(PolytopeError::Unbounded)
        );
        let empty = [
            half_space([1.0, 0.0, 0.0], -1.0),
            half_space([-1.0, 0.0, 0.0], -1.0),
        ];
        assert_eq!(polytope_faces(&empty, &mut ()), Err(PolytopeError::Empty));
    }

    /// An open prism narrower than the merge tolerance of its starting size is open, not
    /// empty. Fails when the reach is judged on the merged faces, which are all gone here.
    #[test]
    fn a_narrow_open_prism_is_unbounded() {
        let sides = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
        ]
        .map(|n| half_space(n, 1e-10));
        assert_eq!(
            polytope_faces(&sides, &mut ()),
            Err(PolytopeError::Unbounded)
        );
    }

    /// A plane that does not touch the solid keeps its slot as an empty face.
    #[test]
    fn a_redundant_plane_gets_an_empty_face() {
        let mut planes: Vec<HalfSpace> = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ]
        .iter()
        .map(|&n| half_space(n, 1.0))
        .collect();
        planes.push(half_space([1.0, 1.0, 1.0], 5.0));
        let faces = polytope_faces(&planes, &mut ()).expect("bounded");
        assert_eq!(faces.len(), planes.len(), "every plane keeps its slot");
        assert_eq!(faces[6].len(), 0);
        assert!(faces[..6].iter().all(|face| face.len() == 4));
    }
}
