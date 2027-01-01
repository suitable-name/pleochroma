//! The outline of a point cloud: the planes of its convex hull, or a simplified outer outline
//! when the hull has too many planes.

use glam::DVec3;

use super::{
    Face, HullError, MAX_HULL_PLANES, OUTLINE_PLANES, QUICK_HULL_POINTS,
    faces::{distinct_planes, distinct_planes_up_to},
    hull_faces, quick, simplified_outer_planes, tolerance_of,
};

/// The triangles of the convex hull of `points` and the tolerance they were built with.
pub fn hull_triangles(points: &[DVec3]) -> Result<(Vec<Face>, f64), HullError> {
    if points.iter().any(|p| !p.is_finite()) {
        return Err(HullError::NotFinite);
    }
    let eps = tolerance_of(points);
    let faces = hull_faces(points, eps).ok_or(HullError::Flat)?;
    Ok((faces, eps))
}

/// The distinct planes of the convex hull of `points`.
///
/// The hull is built the way an outline's is (see [`outline_of`]), so a large cloud on a curved
/// surface is refused as soon as its quickhull has too many planes, without the quadratic
/// exact hull and the merge of every face.
pub(super) fn hull_planes(points: &[DVec3]) -> Result<Vec<(DVec3, f64)>, HullError> {
    let outline = outline_of(points, false)?;
    match outline.simplified_from {
        Some(faces) => Err(HullError::TooComplex(faces)),
        None => Ok(outline.planes),
    }
}

/// The outline an imported mesh's points get.
pub(super) struct Outline {
    /// Outward halfspaces `n . p <= d`: the exact hull's when it has at most
    /// [`MAX_HULL_PLANES`], else a simplified outer outline of at most [`OUTLINE_PLANES`]
    /// supporting planes (empty when the outline was asked not to be built, see
    /// [`outline_of`]).
    pub(super) planes: Vec<(DVec3, f64)>,
    /// The triangular faces of the exact hull when `planes` is the simplified outline.
    pub(super) simplified_from: Option<usize>,
}

/// The outline of `points`: [`hull_planes`] when the hull is simple enough (bit for bit the
/// same planes), else the simplified outer outline.
pub(super) fn hull_outline(points: &[DVec3]) -> Result<Outline, HullError> {
    outline_of(points, true)
}

/// The outline of `points`. When the hull has too many planes the outline is simplified only
/// if `simplify` is set; otherwise `planes` is empty and `simplified_from` alone says that the
/// hull is too complex, which is all a caller that refuses such a hull needs.
///
/// Above [`QUICK_HULL_POINTS`] points the hull of a scan is first built by the fast
/// quickhull; only when its planes are too many (so the outline is simplified anyway, and no
/// bit of an exact outline depends on it) is that hull used. A hull with few planes is always
/// rebuilt by the exact algorithm, so every exact outline comes from [`hull_triangles`].
pub(super) fn outline_of(points: &[DVec3], simplify: bool) -> Result<Outline, HullError> {
    let too_complex = |faces: &[Face], eps: f64| Outline {
        planes: if simplify {
            simplified_outer_planes(points, faces, OUTLINE_PLANES, eps)
        } else {
            Vec::new()
        },
        simplified_from: Some(faces.len()),
    };
    if points.len() > QUICK_HULL_POINTS {
        let eps = quick::tolerance(points)?;
        let fast = quick::quick_hull_faces(points, eps).ok_or(HullError::Flat)?;
        if distinct_planes_up_to(&fast, eps, MAX_HULL_PLANES).is_none() {
            return Ok(too_complex(&fast, eps));
        }
    }
    let (faces, eps) = hull_triangles(points)?;
    if let Some(planes) = distinct_planes_up_to(&faces, eps, MAX_HULL_PLANES) {
        return Ok(Outline {
            planes,
            simplified_from: None,
        });
    }
    Ok(too_complex(&faces, eps))
}

/// The distinct outward planes `n . p <= d` of the convex hull of `points`; `None` when
/// they are empty, not finite or flat. For a stone's outline, whose planes a mesh check
/// needs (see the fit's `StoneGuard`).
pub(in crate::rough_plan) fn convex_planes(points: &[DVec3]) -> Option<Vec<(DVec3, f64)>> {
    if points.is_empty() || points.iter().any(|p| !p.is_finite()) {
        return None;
    }
    let eps = tolerance_of(points);
    let faces = hull_faces(points, eps)?;
    Some(distinct_planes(&faces, eps))
}
