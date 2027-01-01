//! Inclusions of a mesh rough, in the registry: adding and removing them, listing them, and
//! reading a saved rough back with them.
//!
//! An inclusion is a closed shell inside the rough (see the mesh module's `inclusion`
//! module). The base that names the rough carries a registry id, and the id hashes which
//! shells are inclusions, so adding one gives a new base and the old one stays valid: an
//! undo step that names it still resolves. Everything here works on the base, so an app adds
//! an inclusion from a file (parsed to points and triangles in millimetres) with
//! [`add_inclusion_points`], or from a mesh it already has with [`add_inclusion_mesh`], with
//! no file path anywhere.
//!
//! A convex rough imported from a mesh file has no mesh of its own (it plans as its hull).
//! Adding an inclusion to it first builds the mesh of its hull, which is exactly the rough,
//! and the inclusion then makes it a mesh rough; removing the last inclusion gives the plain
//! hull back, under the id of the plain hull.
//!
//! An edit that leaves at least one inclusion registers a recipe, not a mesh of its own (see
//! the registry notes in the parent module): the rough's own mesh without inclusions, shared
//! by every edit of the rough, and the inclusion bodies. The combined mesh is made by
//! [`RoughMesh::with_inclusions`] on exactly those two, here at the edit and again when an
//! evicted id is asked for, so both are the same bits.

use std::sync::Arc;

use glam::DVec3;
use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;

use super::{
    Entry, HullError, HullShape, Parts, Recipe, SourceFrame, edited_recipe, hull_base, hull_faces,
    hull_outline, lineage::inherit_scan, lookup, register_planes_from, registry, shape_id,
    tolerance_of,
};
use crate::rough_plan::shape::{
    RoughBase,
    mesh::{MeshError, RoughMesh},
};

#[cfg(test)]
mod tests;

/// Points (mm) and triangles (0-based indices into them) of one closed mesh.
pub type MeshParts = (Vec<DVec3>, Vec<[u32; 3]>);

/// The most inclusions a rough may have.
pub const MAX_INCLUSIONS: usize = 64;

/// One inclusion of a mesh rough, as the planner window lists it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct InclusionInfo {
    /// Its volume in mm^3, with its margin.
    pub volume_mm3: f64,
    /// The centre of its bounding box in the rough frame, in mm.
    pub centre_mm: DVec3,
    /// The extents of its bounding box, in mm.
    pub extents_mm: DVec3,
}

/// The inclusions of hull `id`, in the order they were added; empty for a rough without a
/// mesh, without inclusions, or an id that is not registered.
#[must_use]
pub fn inclusion_list(id: u64) -> Vec<InclusionInfo> {
    // An edited rough lists its bodies from its recipe: the combined mesh is not built.
    if let Some(recipe) = edited_recipe(id) {
        return recipe
            .bodies
            .iter()
            .map(|body| InclusionInfo::of(body.as_ref()))
            .collect();
    }
    let Some(shape) = lookup(id) else {
        return Vec::new();
    };
    let Some(mesh) = shape.mesh.as_deref() else {
        return Vec::new();
    };
    mesh.inclusions().iter().map(InclusionInfo::of).collect()
}

impl InclusionInfo {
    /// The listing of the inclusion `body`.
    pub(in crate::rough_plan) fn of(body: &RoughMesh) -> Self {
        let (lo, hi) = body.bounds();
        Self {
            volume_mm3: body.volume(),
            centre_mm: (lo + hi) * 0.5,
            extents_mm: hi - lo,
        }
    }
}

/// The registered shape of `base` and its extents.
fn hull_of(base: &RoughBase) -> Result<(Arc<HullShape>, DVec3), HullError> {
    let RoughBase::Hull {
        id,
        x_mm,
        y_mm,
        z_mm,
    } = *base
    else {
        return Err(HullError::NotHull);
    };
    let shape = lookup(id).ok_or(HullError::NotHull)?;
    Ok((shape, DVec3::new(x_mm, y_mm, z_mm)))
}

/// The mesh of a convex rough: the triangles of the convex hull of its corners.
///
/// The outer mesh of a block, cylinder or pebble with inclusions is made the same way (see
/// the `inclusions` module of the shape module).
pub(in crate::rough_plan) fn convex_outer_mesh(corners: &[DVec3]) -> Result<RoughMesh, HullError> {
    let faces = hull_faces(corners, tolerance_of(corners)).ok_or(HullError::Flat)?;
    let too_complex = || HullError::TooComplex(faces.len());
    let tris = faces
        .iter()
        .map(|face| {
            let [a, b, c] = face.v;
            Some([
                u32::try_from(a).ok()?,
                u32::try_from(b).ok()?,
                u32::try_from(c).ok()?,
            ])
        })
        .collect::<Option<Vec<[u32; 3]>>>()
        .ok_or_else(too_complex)?;
    RoughMesh::new(corners, &tris).map_err(HullError::OuterUnusable)
}

/// What an edit starts from: the outline and the mesh a base holds.
struct Start {
    /// The outline, which an edit does not change.
    parts: Parts,
    /// The mesh side.
    held: Held,
}

/// The mesh a [`Start`] holds.
enum Held {
    /// A convex rough without a mesh: its mesh is the hull of its corners.
    Convex,
    /// The rough's own mesh, without inclusions.
    Plain(Arc<RoughMesh>),
    /// A mesh with inclusions of a root (a rough read back with them), not made by an edit.
    Loaded(Arc<RoughMesh>),
    /// The recipe of an edit.
    Edited(Arc<Recipe>),
}

impl Start {
    /// How many inclusions the rough holds.
    fn inclusion_count(&self) -> usize {
        match &self.held {
            Held::Convex | Held::Plain(_) => 0,
            Held::Loaded(mesh) => mesh.inclusion_count(),
            Held::Edited(recipe) => recipe.bodies.len(),
        }
    }

    /// The rough's own mesh without any inclusion, and the inclusions it already holds
    /// (grown, as they were added): what a new inclusion is checked and combined against.
    ///
    /// An edited rough hands out the mesh and the bodies its recipe shares; a loaded one is
    /// split once.
    fn outer_and_bodies(&self) -> Result<(Arc<RoughMesh>, Vec<Arc<RoughMesh>>), HullError> {
        match &self.held {
            Held::Convex => Ok((
                Arc::new(convex_outer_mesh(&self.parts.vertices)?),
                Vec::new(),
            )),
            Held::Plain(mesh) => Ok((Arc::clone(mesh), Vec::new())),
            Held::Loaded(mesh) => {
                let outer = RoughMesh::new(mesh.outer_vertices(), mesh.outer_triangles())
                    .map_err(HullError::OuterUnusable)?;
                let bodies: Vec<Arc<RoughMesh>> =
                    mesh.inclusions().iter().cloned().map(Arc::new).collect();
                Ok((Arc::new(outer), bodies))
            }
            Held::Edited(recipe) => Ok((Arc::clone(&recipe.outer), recipe.bodies.clone())),
        }
    }
}

/// What an edit of `base` starts from, and its extents. An edited rough is read from its
/// recipe, without building its mesh.
fn start_of(base: &RoughBase) -> Result<(Start, DVec3), HullError> {
    if let RoughBase::Hull {
        id,
        x_mm,
        y_mm,
        z_mm,
    } = *base
        && let Some(recipe) = edited_recipe(id)
    {
        let start = Start {
            parts: recipe.parts.clone(),
            held: Held::Edited(recipe),
        };
        return Ok((start, DVec3::new(x_mm, y_mm, z_mm)));
    }
    let (shape, extents) = hull_of(base)?;
    let held = match &shape.mesh {
        None => Held::Convex,
        Some(mesh) if mesh.inclusion_count() == 0 => Held::Plain(Arc::clone(mesh)),
        Some(mesh) => Held::Loaded(Arc::clone(mesh)),
    };
    let start = Start {
        parts: Parts::of(&shape),
        held,
    };
    Ok((start, extents))
}

/// The bodies of `bodies` as meshes, for [`combine_inclusions`] and the build function.
fn meshes_of(bodies: &[Arc<RoughMesh>]) -> Vec<RoughMesh> {
    bodies.iter().map(|body| (**body).clone()).collect()
}

/// The outline `parts` with `mesh` beside it, registered as a root under the id that hashes
/// both; `None` registers the plain hull. `extents` are the bounding box's.
fn register_root(parts: &Parts, extents: DVec3, mesh: Option<Arc<RoughMesh>>) -> RoughBase {
    let shape = parts.shape(mesh);
    let id = shape_id(&shape, extents);
    registry()
        .entries
        .entry(id)
        .or_insert_with(|| Entry::Root(Arc::new(shape)));
    hull_base(id, extents)
}

/// The outline `parts` with the inclusions `bodies` inside the mesh `outer`, registered as a
/// recipe under the id of `combined`, the mesh that [`RoughMesh::with_inclusions`] made of
/// them. `extents` are the bounding box's.
fn register_edited(
    parts: Parts,
    extents: DVec3,
    outer: Arc<RoughMesh>,
    bodies: Vec<Arc<RoughMesh>>,
    combined: RoughMesh,
) -> RoughBase {
    let shape = Arc::new(parts.shape(Some(Arc::new(combined))));
    let id = shape_id(&shape, extents);
    let recipe = Arc::new(Recipe {
        parts,
        outer,
        bodies,
    });
    registry().register_edited(id, recipe, shape);
    hull_base(id, extents)
}

/// `base` with no inclusion added: the rough as it is, as a base of its own mesh.
fn register_unchanged(
    start: &Start,
    extents: DVec3,
    base: &RoughBase,
) -> Result<RoughBase, HullError> {
    let mesh = match &start.held {
        // The recipe's shape has the id the base names.
        Held::Edited(_) => return Ok(*base),
        Held::Convex => Arc::new(convex_outer_mesh(&start.parts.vertices)?),
        Held::Plain(mesh) | Held::Loaded(mesh) => Arc::clone(mesh),
    };
    Ok(register_root(&start.parts, extents, Some(mesh)))
}

/// The rough `base` (an imported mesh, convex or not) with `inclusions` added inside it, each
/// grown by `margin_mm` first (see [`RoughMesh::grown`]), as a new base. `base` itself is
/// unchanged.
///
/// Each inclusion is a closed solid wound outward, in the rough's frame in mm (the frame of
/// [`RoughBase`]'s bounding box at the origin). It must lie wholly in the material and must
/// not cross the surface or another inclusion.
///
/// # Errors
///
/// [`HullError::NotHull`] for a base that is not an imported mesh,
/// [`HullError::Inclusion`] for an inclusion that does not fit (it reaches the surface, lies
/// outside, crosses or wraps another), [`HullError::InclusionTooClose`] for one that fits only
/// without its margin, [`HullError::BadMargin`] for a margin that is negative or not a number,
/// and [`HullError::OuterUnusable`] when the rough's own mesh cannot be built.
pub fn add_inclusion_meshes(
    base: &RoughBase,
    inclusions: &[RoughMesh],
    margin_mm: f64,
) -> Result<RoughBase, HullError> {
    let (start, extents) = start_of(base)?;
    if start.inclusion_count() + inclusions.len() > MAX_INCLUSIONS {
        return Err(HullError::TooManyInclusions);
    }
    if inclusions.is_empty() {
        return register_unchanged(&start, extents, base).map(|new| inherit_scan(new, base));
    }
    let (outer, existing) = start.outer_and_bodies()?;
    let held = meshes_of(&existing);
    let combined = combine_inclusions(&outer, &held, inclusions, margin_mm)?;
    // The combined mesh holds the existing bodies and then the grown new ones, in order: the
    // recipe keeps the existing `Arc`s and wraps the new bodies.
    let mut bodies = existing;
    bodies.extend(
        combined
            .inclusions()
            .iter()
            .skip(held.len())
            .map(|body| Arc::new(body.clone())),
    );
    let edited = register_edited(start.parts, extents, outer, bodies, combined);
    Ok(inherit_scan(edited, base))
}

/// The mesh `outer` (without inclusions) with the inclusions `existing` (already grown) and
/// then `bodies`, each grown by `margin_mm` first (see [`RoughMesh::grown`]), inside it, in one
/// build, so every new body is checked against the surface and against every other body,
/// those of `existing` included: one that crosses or wraps an existing inclusion is refused.
///
/// With a margin the bodies are first built as given, so a body that reaches the surface or
/// another inclusion is said so and not blamed on the margin; [`HullError::InclusionTooClose`]
/// is for a body that fits only without its margin.
///
/// # Errors
///
/// [`HullError::BadMargin`] for a margin that is negative or not a number,
/// [`HullError::Inclusion`] for a body that does not fit, [`HullError::InclusionTooClose`] for
/// one that fits only without its margin.
pub(in crate::rough_plan) fn combine_inclusions(
    outer: &RoughMesh,
    existing: &[RoughMesh],
    bodies: &[RoughMesh],
    margin_mm: f64,
) -> Result<RoughMesh, HullError> {
    if !(margin_mm.is_finite() && margin_mm >= 0.0) {
        return Err(HullError::BadMargin);
    }
    let after_existing = |added: &[RoughMesh]| -> Vec<RoughMesh> {
        let mut all = existing.to_vec();
        all.extend_from_slice(added);
        all
    };
    let padded = margin_mm > 0.0;
    if padded {
        RoughMesh::with_inclusions(outer, &after_existing(bodies)).map_err(HullError::Inclusion)?;
    }
    let grown = bodies
        .iter()
        .map(|body| body.grown(margin_mm).map_err(HullError::Inclusion))
        .collect::<Result<Vec<_>, _>>()?;
    RoughMesh::with_inclusions(outer, &after_existing(&grown)).map_err(|error| match error {
        MeshError::InclusionOutside(_)
        | MeshError::InclusionReachesSurface(_)
        | MeshError::InclusionsOverlap
            if padded =>
        {
            HullError::InclusionTooClose
        }
        other => HullError::Inclusion(other),
    })
}

/// [`add_inclusion_meshes`] for one inclusion. This is the entry point for anything that
/// finds an inclusion by other means than a file (for example, locating it from photos).
///
/// # Errors
///
/// As [`add_inclusion_meshes`].
pub fn add_inclusion_mesh(
    base: &RoughBase,
    inclusion: &RoughMesh,
    margin_mm: f64,
) -> Result<RoughBase, HullError> {
    add_inclusion_meshes(base, std::slice::from_ref(inclusion), margin_mm)
}

/// [`add_inclusion_mesh`] for an inclusion given as points (mm, in the rough's frame) and
/// triangles indexing them: a closed mesh, in any winding.
///
/// # Errors
///
/// [`HullError::Inclusion`] when the points and triangles are not a usable closed mesh (see
/// [`RoughMesh::new`]), else as [`add_inclusion_meshes`].
pub fn add_inclusion_points(
    base: &RoughBase,
    points: &[DVec3],
    tris: &[[u32; 3]],
    margin_mm: f64,
) -> Result<RoughBase, HullError> {
    let body = RoughMesh::new(points, tris).map_err(HullError::Inclusion)?;
    add_inclusion_mesh(base, &body, margin_mm)
}

/// The rough `base` without its inclusion number `index`, as a new base.
///
/// `index` is 0-based, in the order added. Removing the last inclusion of a rough that was
/// convex before gives back the plain hull, with the id it had.
///
/// # Errors
///
/// [`HullError::NotHull`] for a base that is not an imported mesh, [`HullError::NoInclusion`]
/// when it has no inclusion `index`.
pub fn remove_inclusion(base: &RoughBase, index: usize) -> Result<RoughBase, HullError> {
    let (start, extents) = start_of(base)?;
    let (outer, mut bodies) = match &start.held {
        Held::Convex | Held::Plain(_) => return Err(HullError::NoInclusion),
        // The outer mesh is cut from the loaded one exactly as `RoughMesh::without_inclusion`
        // does it, so the rest below is that function's result bit for bit.
        Held::Loaded(mesh) => {
            if index >= mesh.inclusion_count() {
                return Err(HullError::NoInclusion);
            }
            let outer = mesh.outer_only().ok_or(HullError::NoInclusion)?;
            let bodies: Vec<Arc<RoughMesh>> =
                mesh.inclusions().iter().cloned().map(Arc::new).collect();
            (Arc::new(outer), bodies)
        }
        // The recipe's outer mesh was built by `RoughMesh::new` or as the hull of the corners,
        // and `without_inclusion` rebuilds the very same arrays from the combined mesh's own
        // outer vertices and triangles (the combined mesh copies them from `outer`, and the
        // tree and the planes depend on them alone), so removing through the recipe gives
        // what `without_inclusion` gave.
        Held::Edited(recipe) => (Arc::clone(&recipe.outer), recipe.bodies.clone()),
    };
    if index >= bodies.len() {
        return Err(HullError::NoInclusion);
    }
    bodies.remove(index);
    if bodies.is_empty() {
        // The rough's own mesh again, shared with the recipe; the plain hull when it is the
        // hull of the corners.
        let convex_again = start.parts.outline_faces.is_none()
            && measure_solid_with_vertices(&start.parts.planes)
                .is_some_and(|(metrics, _)| outer.volume() >= metrics.volume * (1.0 - 1e-6));
        let mesh = (!convex_again).then_some(outer);
        return Ok(inherit_scan(
            register_root(&start.parts, extents, mesh),
            base,
        ));
    }
    // The one build function, on the bodies that remain.
    let combined = RoughMesh::with_inclusions(&outer, &meshes_of(&bodies))
        .map_err(|_| HullError::NoInclusion)?;
    let edited = register_edited(start.parts, extents, outer, bodies, combined);
    Ok(inherit_scan(edited, base))
}

/// The rough of the mesh `points`/`tris` with `inclusions` inside it, as a saved plan reads it
/// back.
///
/// Each inclusion is points and triangles, already grown by whatever margin it was saved
/// with. The outline and the frame are those of the rough's own mesh, as in
/// [`import_mesh`](super::import_mesh). `source` is the [`SourceFrame`] the plan stored for
/// the rough's file, if it did, so that more inclusions can be added in that file's
/// coordinates.
///
/// # Errors
///
/// [`HullError::OuterUnusable`] when the rough's own mesh cannot be used,
/// [`HullError::Inclusion`] when an inclusion cannot, or does not fit, and the errors of
/// [`import_hull`](super::import_hull) for its outline.
pub fn import_mesh_with_inclusions(
    points: &[DVec3],
    tris: &[[u32; 3]],
    inclusions: &[MeshParts],
    source: Option<SourceFrame>,
) -> Result<RoughBase, HullError> {
    if inclusions.len() > MAX_INCLUSIONS {
        return Err(HullError::TooManyInclusions);
    }
    let outer = RoughMesh::new(points, tris).map_err(HullError::OuterUnusable)?;
    let bodies = inclusions
        .iter()
        .map(|(p, t)| RoughMesh::new(p, t).map_err(HullError::Inclusion))
        .collect::<Result<Vec<_>, _>>()?;
    let combined = RoughMesh::with_inclusions(&outer, &bodies).map_err(HullError::Inclusion)?;
    let outline = hull_outline(outer.vertices())?;
    register_planes_from(
        &outline.planes,
        Some(Arc::new(combined)),
        outline.simplified_from,
        source.unwrap_or(SourceFrame::IDENTITY),
    )
}

#[cfg(test)]
mod mesh_id_tests {
    use super::*;
    use crate::rough_plan::shape::mesh_fixture::{CUBE_OBJ, parse_obj};

    #[test]
    fn the_id_tells_an_inclusion_from_a_cavity_of_the_same_shape() {
        let (corners, tris) = parse_obj(CUBE_OBJ);
        let base = super::super::import_hull(&corners).expect("a cube");
        let (shape, extents) = hull_of(&base).expect("registered");
        let outer = convex_outer_mesh(&shape.vertices).expect("the cube's mesh");
        let (mut inner, _) = parse_obj(CUBE_OBJ);
        for p in &mut inner {
            *p = *p * 0.2 + DVec3::splat(8.0);
        }
        let body = RoughMesh::new(&inner, &tris).expect("a closed cube");
        let with = RoughMesh::with_inclusions(&outer, &[body]).expect("it fits");
        // The same vertices and triangles as a plain mesh: a cube with a hollow in it. Building
        // a mesh numbers its vertices by first use in its triangles, and an inclusion's
        // triangles are wound the other way, so the rebuilt mesh holds the same points in
        // another order: the points are compared as a set, and the ids on exactly the content
        // of `with` below.
        let hollow = RoughMesh::new(with.vertices(), with.triangles()).expect("a hollow cube");
        let points = |mesh: &RoughMesh| {
            let mut bits: Vec<[u64; 3]> = mesh
                .vertices()
                .iter()
                // `+ 0.0` makes a negative zero a zero, which compares equal.
                .map(|p| [p.x, p.y, p.z].map(|c| (c + 0.0).to_bits()))
                .collect();
            bits.sort_unstable();
            bits
        };
        assert_eq!(points(&hollow), points(&with));
        assert_eq!(hollow.triangles().len(), with.triangles().len());
        assert_eq!(hollow.inclusion_count(), 0);
        assert_eq!(with.inclusion_count(), 1);
        let id_of = |mesh: RoughMesh| {
            let shape = HullShape {
                planes: shape.planes.clone(),
                vertices: shape.vertices.clone(),
                mesh: Some(Arc::new(mesh)),
                outline_faces: None,
                source: SourceFrame::IDENTITY,
            };
            shape_id(&shape, extents)
        };
        // What the id of `with` would be if it did not know its inclusion: the very same
        // vertices and triangles, hashed without the marks.
        let without_marks = super::super::content_id(
            shape
                .planes
                .iter()
                .flat_map(|&(n, d)| [n.x, n.y, n.z, d])
                .chain(extents.to_array())
                .chain(with.vertices().iter().flat_map(DVec3::to_array))
                .chain(with.triangles().iter().flatten().map(|&i| f64::from(i))),
        );
        assert_ne!(id_of(with.clone()), without_marks);
        assert_ne!(id_of(with), id_of(hollow));
    }

    /// `shape_id` hashes the vertices, triangles and inclusion marks, not the
    /// vertex-sharing flags, so a rebuild with `RoughMesh::new` of the outer vertices and
    /// triangles of a mesh with inclusions must give the very bits (and so the very id) of the
    /// rough's own mesh: the reload of a saved plan relies on it.
    #[test]
    fn the_outer_mesh_rebuilt_from_a_mesh_with_inclusions_has_the_id_of_the_outer_mesh() {
        let (corners, tris) = parse_obj(CUBE_OBJ);
        let base = super::super::import_hull(&corners).expect("a cube");
        let (shape, extents) = hull_of(&base).expect("registered");
        let outer = convex_outer_mesh(&shape.vertices).expect("the cube's mesh");
        let (mut inner, _) = parse_obj(CUBE_OBJ);
        for p in &mut inner {
            *p = *p * 0.2 + DVec3::splat(8.0);
        }
        let body = RoughMesh::new(&inner, &tris).expect("a closed cube");
        let with = RoughMesh::with_inclusions(&outer, &[body]).expect("it fits");
        let rebuilt = RoughMesh::new(with.outer_vertices(), with.outer_triangles())
            .expect("the outer mesh of a mesh with inclusions");
        let bits = |mesh: &RoughMesh| -> Vec<u64> {
            mesh.vertices()
                .iter()
                .flat_map(DVec3::to_array)
                .map(f64::to_bits)
                .collect()
        };
        assert_eq!(bits(&rebuilt), bits(&outer), "the vertices are bit-stable");
        assert_eq!(rebuilt.triangles(), outer.triangles());
        let id_of = |mesh: RoughMesh| {
            let shape = HullShape {
                planes: shape.planes.clone(),
                vertices: shape.vertices.clone(),
                mesh: Some(Arc::new(mesh)),
                outline_faces: None,
                source: SourceFrame::IDENTITY,
            };
            shape_id(&shape, extents)
        };
        assert_eq!(id_of(rebuilt), id_of(outer));
    }

    /// `convex_outer_mesh` has no `expect` in its production code: a corner
    /// index that does not fit a `u32` is the error `TooComplex`, and the cube's hull is a
    /// mesh of twelve triangles.
    #[test]
    fn convex_outer_mesh_builds_the_hull_mesh_and_refuses_flat_corners_without_expect() {
        let (corners, _) = parse_obj(CUBE_OBJ);
        let mesh = convex_outer_mesh(&corners).expect("the cube's mesh");
        assert!(mesh.triangles().len() >= 12, "a triangle per half face");
        let flat = [DVec3::ZERO, DVec3::X, DVec3::Y, DVec3::new(1.0, 1.0, 0.0)];
        assert!(matches!(convex_outer_mesh(&flat), Err(HullError::Flat)));
        let source = include_str!("inclusion.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("the file has a production part");
        assert!(
            !production.contains(".expect("),
            "production code of the inclusion module uses expect"
        );
    }

    #[test]
    fn a_mesh_without_inclusions_hashes_as_it_always_did() {
        // The marker is only hashed for inclusions: the id of a hull with a plain mesh must
        // not change, or every saved registration of one would.
        let (corners, tris) = parse_obj(CUBE_OBJ);
        let base = super::super::import_hull(&corners).expect("a cube");
        let (shape, extents) = hull_of(&base).expect("registered");
        let mesh = RoughMesh::new(&corners, &tris).expect("a closed cube");
        let plain = HullShape {
            planes: shape.planes.clone(),
            vertices: shape.vertices.clone(),
            mesh: Some(Arc::new(mesh.clone())),
            outline_faces: None,
            source: SourceFrame::IDENTITY,
        };
        let expected = super::super::content_id(
            plain
                .planes
                .iter()
                .flat_map(|&(n, d)| [n.x, n.y, n.z, d])
                .chain(extents.to_array())
                .chain(mesh.vertices().iter().flat_map(DVec3::to_array))
                .chain(mesh.triangles().iter().flatten().map(|&i| f64::from(i))),
        );
        assert_eq!(shape_id(&plain, extents), expected);
    }
}
