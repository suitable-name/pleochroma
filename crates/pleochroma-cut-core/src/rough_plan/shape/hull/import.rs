//! The rough of an imported triangle mesh: its outline, and whether the mesh is kept beside it.

use std::sync::Arc;

use glam::DVec3;
use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;

use super::{HullError, Outline, hull_outline, outline_of, register_planes, tolerance_of};
use crate::rough_plan::shape::{
    RoughBase,
    mesh::{MeshError, RoughMesh},
};

/// The rough of a triangle mesh: `points` and triangles `tris` indexing them (mm).
///
/// A closed mesh that is genuinely smaller than its own convex hull (volume under `1 - 1e-6`
/// of it) is KEPT beside that hull, so a notch or hollow is respected by the planner. The hull
/// and the frame (bounding box, origin) are those of the mesh's own welded, referenced
/// vertices, which is all a saved plan stores: a stray or unreferenced `v` line does not
/// change the rough. A convex mesh is not kept and gives the plain hull of those vertices;
/// when every point of `points` lies in that hull it is the base [`import_hull`] returns for
/// ALL of `points` (same id), so convex roughs plan on the plain hull.
///
/// A mesh that cannot be used (open, inconsistently wound, too many triangles, ...) is not an
/// error: the rough falls back to the hull and the second value is a note saying why, for the
/// app to show. No faces at all is a plain point cloud and gives no note.
///
/// A convex outline with more than [`MAX_HULL_PLANES`] planes (a smooth scan) is replaced by a
/// simplified outer outline of at most [`OUTLINE_PLANES`] planes, built from the mesh's own
/// welded vertices, and the mesh is ALWAYS kept, even a convex one, because the outline holds
/// air and only the mesh knows where the material is. No note is returned for that (a saved
/// plan must reload without one): ask [`outline_note`] for the base.
///
/// # Errors
///
/// Returns [`HullError`] when [`import_hull`] does for `points` for any reason but the plane
/// count (fewer than four points included), and [`HullError::TooComplex`] or
/// [`HullError::ScanUnusable`] when the outline is too complex and no usable mesh stands in for
/// it.
///
/// [`import_hull`]: super::import_hull
/// [`outline_note`]: super::outline_note
/// [`MAX_HULL_PLANES`]: super::MAX_HULL_PLANES
/// [`OUTLINE_PLANES`]: super::OUTLINE_PLANES
pub fn import_mesh(
    points: &[DVec3],
    tris: &[[u32; 3]],
) -> Result<(RoughBase, Option<String>), HullError> {
    // The same validation the hull of `points` does first, so a bad point is reported before
    // anything else, as `import_hull` does.
    if points.iter().any(|p| !p.is_finite()) {
        return Err(HullError::NotFinite);
    }
    // The mesh comes first: its own welded vertices are what a saved plan stores and what the
    // outline is built from, so the hull is computed once and, for a smooth scan, never for
    // the raw points.
    let mesh = match RoughMesh::new(points, tris) {
        Ok(mesh) => mesh,
        Err(err) => return import_without_mesh(points, err),
    };
    let own = hull_outline(mesh.vertices())?;
    let mesh = Arc::new(mesh);
    if let Some(faces) = own.simplified_from {
        // A simplified outline holds air, so the mesh stays even if it is convex.
        let base = register_planes(&own.planes, Some(mesh), Some(faces))?;
        return Ok((base, None));
    }
    import_exact(points, mesh, own).map(|base| (base, None))
}

/// Whether some point of `points` lies outside the hull `planes` by more than the hull's
/// tolerance: a point that no face of the mesh uses.
fn has_stray(points: &[DVec3], planes: &[(DVec3, f64)]) -> bool {
    let slack = 10.0 * tolerance_of(points);
    points
        .iter()
        .any(|&p| planes.iter().any(|&(n, d)| n.dot(p) - d > slack))
}

/// The base of a usable mesh whose own vertices have an exact outline `own`: the mesh beside
/// it when the mesh is genuinely smaller than that hull, else the plain hull of the mesh's own
/// vertices (a point outside it is a stray vertex, which is not part of the rough; the hull of
/// all of `points` is used when none is, as [`import_hull`](super::import_hull) gives).
fn import_exact(
    points: &[DVec3],
    mesh: Arc<RoughMesh>,
    own: Outline,
) -> Result<RoughBase, HullError> {
    if measure_solid_with_vertices(&own.planes)
        .is_some_and(|(metrics, _)| mesh.volume() < metrics.volume * (1.0 - 1e-6))
    {
        return register_planes(&own.planes, Some(mesh), None);
    }
    // A convex mesh. When the points are the mesh's own vertices their hull is `own`; so it is
    // when a point lies outside `own` (a stray vertex is no part of the rough, and the hull of
    // all the points would add material that does not exist). Otherwise every point is inside
    // `own` and the hull of all of them is built again, in the order of the file.
    if mesh.vertices() == points || has_stray(points, &own.planes) {
        return register_planes(&own.planes, None, None);
    }
    let all = outline_of(points, false)?;
    // Points whose hull is too complex cannot stand in for the mesh's exact one.
    let planes = if all.simplified_from.is_none() {
        all.planes
    } else {
        own.planes
    };
    register_planes(&planes, None, None)
}

/// The import of a rough whose mesh `err` cannot be used: the hull of all of `points`, with a
/// note saying why, or none for a plain point cloud (no faces at all). A hull that is too
/// complex for a plain outline is refused, since a simplified outline alone would plan stones
/// into air; the refusal does not build the simplified outline it would throw away.
fn import_without_mesh(
    points: &[DVec3],
    err: MeshError,
) -> Result<(RoughBase, Option<String>), HullError> {
    let outline = outline_of(points, false)?;
    if let Some(faces) = outline.simplified_from {
        return Err(match err {
            MeshError::NoFaces => HullError::TooComplex(faces),
            reason => HullError::ScanUnusable { faces, reason },
        });
    }
    let base = register_planes(&outline.planes, None, None)?;
    let note = match err {
        MeshError::NoFaces => None,
        err => Some(format!(
            "The mesh could not be used as it is ({err}); its convex outline is used instead."
        )),
    };
    Ok((base, note))
}
