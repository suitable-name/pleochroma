//! A rough given as a point cloud (an imported mesh), modelled by its convex hull.
//!
//! The hull is registered once under a content id and a [`RoughBase::Hull`] carries that
//! id, which keeps the base `Copy` like the parametric ones. An id is a hash of the hull's
//! own planes, so importing the same mesh twice gives the same base.
//!
//! A non-convex mesh (see [`import_mesh`]) is registered under the same id scheme, with the
//! mesh stored beside the hull: the hull still bounds the planner's grid and region, so
//! `RoughBase` stays `Copy` and a convex input registers exactly as [`import_hull`] does.
//!
//! # What the registry keeps
//!
//! A base is a plain number, so the registry cannot tell which ids are still held (an undo
//! step, a saved plan or a job in flight may name one). It therefore never drops an id:
//!
//! - A hull registered by import or load (a root) stays: one per distinct file read.
//! - A scaled copy (for example each weight tried by Fit to weight) is stored as a recipe:
//!   the root's id and the total factor. It is built again from the root when asked for and
//!   no one holds a built one. Only the [`BUILT_SCALED_CAP`] most recently built copies are
//!   kept, which bounds the memory of repeated fitting on a large scan while every id stays
//!   valid. A cap on the shapes themselves would break an undo step that names an evicted id.
//! - A mesh rough that an edit of its inclusions made (an add or a remove that leaves at
//!   least one inclusion) is stored as a recipe too, because an undo step may still name the
//!   one before it: the outline (a few planes and corners), the rough's own mesh without
//!   inclusions, ONE copy shared by every edit of that rough (and by the import root when its
//!   mesh has no inclusions), and the inclusion bodies as they are held. An edit therefore
//!   costs its bodies and a recipe, and at most [`BUILT_EDITED_CAP`] built combined meshes are
//!   alive at any time, whatever the number of edits. The combined mesh is built again from
//!   the recipe when an evicted id is asked for. The cap is a list of its own, so the edits of
//!   an editor and the weights of Fit to weight do not evict each other. A scaled copy of an
//!   edited rough names the edited id as its root.
//!
//! Every recipe fixes its copy exactly: a scaled copy is the root scaled once by the total
//! factor, and an edited mesh is `RoughMesh::with_inclusions(outer, bodies)`, the very
//! function the edit itself registered the result of. So a rebuilt copy is bit-for-bit the
//! copy it replaces, and a plan never depends on whether a copy was cached.
//!
//! # Smooth scans
//!
//! A convex outline with more than [`MAX_HULL_PLANES`] distinct planes (a smooth scan has about
//! one per hull triangle) is not refused by [`import_mesh`]: it is replaced by a simplified
//! OUTER outline (see [`simplify`]) of at most [`OUTLINE_PLANES`] supporting planes, which
//! contains every point. The mesh is always kept beside it, as the authority on where the
//! material is: the outline only bounds the grid and seeds the LP, and pieces inside it but
//! outside the true hull are air by the mesh. An outline made this way is never registered
//! without its mesh. It is built from the mesh's own welded vertices, so the hull of a scan is
//! computed once.
//!
//! [`RoughBase::Hull`]: super::RoughBase::Hull

#[cfg(test)]
mod adopt_tests;
mod design_hull;
mod exact;
mod faces;
mod grow;
mod import;
mod inclusion;
mod lineage;
mod outline;
mod presence;
mod quick;
mod simplify;
mod types;

pub(crate) use faces::Face;
#[cfg(test)]
use faces::distinct_planes;
use faces::{first_tetrahedron, hull_faces, tolerance_of};
pub use import::import_mesh;
pub use lineage::{ScanLineage, scan_lineage, scan_of};
pub(in crate::rough_plan) use outline::convex_planes;
pub use presence::has_mesh;
#[cfg(test)]
pub(crate) use outline::hull_triangles;
use outline::{Outline, hull_outline, hull_planes, outline_of};
pub(in crate::rough_plan) use simplify::simplified_outer_planes;
pub use types::{HullError, SourceFrame};

pub use design_hull::{
    DesignOutline, OutlineExtents, convex_corners, design_outline, outline_extents,
};
pub use inclusion::{
    InclusionInfo, MAX_INCLUSIONS, MeshParts, add_inclusion_mesh, add_inclusion_meshes,
    add_inclusion_points, import_mesh_with_inclusions, inclusion_list, remove_inclusion,
};
pub(in crate::rough_plan) use inclusion::{combine_inclusions, convex_outer_mesh};

use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

use glam::DVec3;
use pleochroma::geometry::stone_metrics::measure_solid_with_vertices;

use super::{RoughBase, mesh::RoughMesh};

/// The most distinct planes a hull may have.
///
/// The fit works through every plane of the rough for every candidate placement, so a
/// finely tessellated scan must be simplified first (a pebble's fine region has 162).
pub const MAX_HULL_PLANES: usize = 400;

/// The budget of a simplified outer outline: 6 axis planes and at most 58 clusters.
///
/// The outline only bounds the grid and seeds the LP; the mesh kept beside it decides where
/// the material is. Every outline plane that a piece box crosses becomes an LP row of that
/// piece, and the dense simplex cost grows quickly with the row count, so a few dozen planes
/// keep a piece solve cheap. The convex pebble uses 162 planes in its fine region and 42 in
/// its coarse one (`shape/base.rs`); this budget is a little richer than the coarse one.
/// [`MAX_HULL_PLANES`] is the count above which an outline is simplified, and the cap of an
/// exact hull.
pub const OUTLINE_PLANES: usize = 64;

/// The welded vertex count above which an outline is first built with the fast quickhull
/// (see `quick`); below it the exact incremental hull is used.
const QUICK_HULL_POINTS: usize = 4096;

/// The planes and corners of a registered hull, in the rough frame (bounding box at the
/// origin), and the mesh inside it when the rough is not convex.
#[derive(Debug)]
struct HullShape {
    /// Outward halfspaces `n . p <= m`.
    planes: Vec<(DVec3, f64)>,
    /// The corners of the polytope.
    vertices: Vec<DVec3>,
    /// The non-convex solid, in the same frame; `None` for a convex rough.
    mesh: Option<Arc<RoughMesh>>,
    /// The triangular faces of the exact convex hull when `planes` is a simplified outer
    /// outline of it (always with a mesh); `None` for an exact outline.
    outline_faces: Option<usize>,
    /// Where the coordinates of the imported file went.
    source: SourceFrame,
}

/// The outline of a registered hull: everything of a [`HullShape`] but its mesh.
#[derive(Clone)]
struct Parts {
    /// Outward halfspaces `n . p <= m`.
    planes: Vec<(DVec3, f64)>,
    /// The corners of the polytope.
    vertices: Vec<DVec3>,
    /// See [`HullShape::outline_faces`].
    outline_faces: Option<usize>,
    /// See [`HullShape::source`].
    source: SourceFrame,
}

impl Parts {
    /// The outline of `shape`.
    fn of(shape: &HullShape) -> Self {
        Self {
            planes: shape.planes.clone(),
            vertices: shape.vertices.clone(),
            outline_faces: shape.outline_faces,
            source: shape.source,
        }
    }

    /// The shape of this outline with `mesh` beside it.
    fn shape(&self, mesh: Option<Arc<RoughMesh>>) -> HullShape {
        HullShape {
            planes: self.planes.clone(),
            vertices: self.vertices.clone(),
            mesh,
            outline_faces: self.outline_faces,
            source: self.source,
        }
    }
}

/// The recipe of a mesh rough made by an edit of its inclusions: at least one inclusion.
struct Recipe {
    /// The outline, which the edit did not change.
    parts: Parts,
    /// The rough's own mesh without inclusions, shared by every edit of the rough.
    outer: Arc<RoughMesh>,
    /// The inclusions as they are held (already grown), in the order they were added.
    bodies: Vec<Arc<RoughMesh>>,
}

impl Recipe {
    /// The shape this recipe stands for.
    ///
    /// The combined mesh is made by [`RoughMesh::with_inclusions`], the one build function: an
    /// edit registers the result of the same call on the same arguments, so this is
    /// bit-for-bit the shape the edit registered. `None` when the build refuses, which it
    /// does not for the arguments of a registered edit.
    fn build(&self) -> Option<HullShape> {
        let bodies: Vec<RoughMesh> = self.bodies.iter().map(|body| (**body).clone()).collect();
        let mesh = RoughMesh::with_inclusions(&self.outer, &bodies).ok()?;
        Some(self.parts.shape(Some(Arc::new(mesh))))
    }
}

/// How many built scaled copies the registry keeps alive besides the ones in use.
pub(super) const BUILT_SCALED_CAP: usize = 4;

/// How many built edited meshes the registry keeps alive besides the ones in use.
///
/// An editor works on the newest edit and steps back through a few older ones; every older id
/// is built again from its recipe when asked for. It is a list of its own so that Fit to
/// weight, which builds a scaled copy per weight, cannot push the edited rough out.
pub(super) const BUILT_EDITED_CAP: usize = 4;

/// Marks the id of a scaled copy, so it cannot equal the content id of a registered hull.
const SCALED_ID_TAG: u64 = 0x5ca1_ed5c_a1ed_5ca1;

/// Hashed into the id of a mesh that has inclusions, between its triangles and the first
/// triangle of each inclusion (see [`shape_id`]).
const INCLUSION_MARK: f64 = -7.77e300;

/// Hashed into the id of a rough whose source frame is not the identity, before the frame's
/// numbers (see [`shape_id`]).
const FRAME_MARK: f64 = -3.33e300;

/// One id of the registry.
enum Entry {
    /// A hull registered by import or load, kept for the session.
    Root(Arc<HullShape>),
    /// A root scaled once by a factor: a recipe, built again on demand.
    Scaled(Scaled),
    /// A mesh rough made by an edit of its inclusions: a recipe, built again on demand.
    Edited(Edited),
}

/// The recipe of an edited mesh rough and, while someone holds it, the built shape.
struct Edited {
    /// What the shape is built from.
    recipe: Arc<Recipe>,
    /// The built shape, while the registry's recent list or a caller holds it.
    built: Weak<HullShape>,
}

/// The recipe of a scaled copy and, while someone holds it, the copy.
struct Scaled {
    /// The id of the root hull, an [`Entry::Root`].
    root: u64,
    /// The factor that takes the root to this copy (the product of every scaling since).
    factor: f64,
    /// The bounding-box extents of the copy, so the base needs no rebuild to be made.
    extents: DVec3,
    /// The built copy, while the registry's recent list or a caller holds it.
    built: Weak<HullShape>,
}

/// Every hull registered so far, by id, and the scaled and edited copies built most recently.
struct Registry {
    /// Hulls made from another hull by an inclusion edit, with the scan they came from (see
    /// `lineage`).
    derived: BTreeMap<u64, ScanLineage>,
    entries: BTreeMap<u64, Entry>,
    /// The latest built scaled copies, oldest first, which keeps them alive.
    recent: VecDeque<(u64, Arc<HullShape>)>,
    /// The latest built edited meshes, oldest first, which keeps them alive.
    recent_edited: VecDeque<(u64, Arc<HullShape>)>,
}

impl Registry {
    /// Keeps `shape`, the built copy of scaled or edited hull `id`, among the most recent ones
    /// of its kind.
    fn keep(&mut self, id: u64, shape: &Arc<HullShape>) {
        let (list, cap) = if matches!(self.entries.get(&id), Some(Entry::Edited(_))) {
            (&mut self.recent_edited, BUILT_EDITED_CAP)
        } else {
            (&mut self.recent, BUILT_SCALED_CAP)
        };
        list.retain(|(kept, _)| *kept != id);
        list.push_back((id, Arc::clone(shape)));
        while list.len() > cap {
            list.pop_front();
        }
    }

    /// The built copy of scaled or edited hull `id` that someone already holds, or else
    /// `fresh`, which becomes its built copy. Two threads that built it at once share one copy.
    fn adopt(&mut self, id: u64, fresh: Arc<HullShape>) -> Arc<HullShape> {
        let built = match self.entries.get_mut(&id) {
            Some(Entry::Scaled(copy)) => &mut copy.built,
            Some(Entry::Edited(edit)) => &mut edit.built,
            _ => return fresh,
        };
        if let Some(live) = built.upgrade() {
            return live;
        }
        *built = Arc::downgrade(&fresh);
        fresh
    }

    /// Registers `shape`, the built result of `recipe`, under its content id `id`, unless the
    /// id is registered already (the same content has one id, whichever way it was made).
    fn register_edited(&mut self, id: u64, recipe: Arc<Recipe>, shape: Arc<HullShape>) {
        if self.entries.contains_key(&id) {
            let shape = self.adopt(id, shape);
            if matches!(self.entries.get(&id), Some(Entry::Edited(_))) {
                self.keep(id, &shape);
            }
            return;
        }
        let built = Arc::downgrade(&shape);
        self.entries
            .insert(id, Entry::Edited(Edited { recipe, built }));
        self.keep(id, &shape);
    }
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    derived: BTreeMap::new(),
    entries: BTreeMap::new(),
    recent: VecDeque::new(),
    recent_edited: VecDeque::new(),
});

/// The registry, whatever happened to a thread that held it before.
fn registry() -> MutexGuard<'static, Registry> {
    REGISTRY.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How many built scaled copies the registry is holding (at most [`BUILT_SCALED_CAP`]).
#[cfg(test)]
pub(super) fn built_scaled_copies() -> usize {
    registry().recent.len()
}

/// How many built edited meshes the registry is holding (at most [`BUILT_EDITED_CAP`]).
#[cfg(test)]
pub(super) fn built_edited_copies() -> usize {
    registry().recent_edited.len()
}

/// Whether the registry's recent list holds a built edited mesh of hull `id` right now.
#[cfg(test)]
pub(super) fn is_edited_built(id: u64) -> bool {
    registry().recent_edited.iter().any(|(kept, _)| *kept == id)
}

/// The content id of the shape that `base` resolves to, computed again from that shape (an
/// evicted one is built again first); `None` for a base that does not resolve.
#[cfg(test)]
pub(super) fn recomputed_id(base: &RoughBase) -> Option<u64> {
    let RoughBase::Hull {
        id,
        x_mm,
        y_mm,
        z_mm,
    } = *base
    else {
        return None;
    };
    let shape = lookup(id)?;
    Some(shape_id(&shape, DVec3::new(x_mm, y_mm, z_mm)))
}

/// The rough's own mesh (without inclusions) that the recipe of edited hull `id` shares;
/// `None` when `id` is not an edited hull.
#[cfg(test)]
pub(super) fn edited_outer(id: u64) -> Option<Arc<RoughMesh>> {
    edited_recipe(id).map(|recipe| Arc::clone(&recipe.outer))
}

/// The bytes the registry holds in the arrays of meshes right now: every root's mesh, every
/// edited rough's shared outer mesh and bodies, and every built copy alive in the recent
/// lists, each mesh counted once however many entries share it. The outlines (a few
/// kilobytes each) are not counted.
#[cfg(test)]
pub(super) fn held_bytes() -> usize {
    let reg = registry();
    let mut seen = std::collections::BTreeSet::new();
    let mut total = 0;
    let mut count = |mesh: &Arc<RoughMesh>| {
        if seen.insert(Arc::as_ptr(mesh).addr()) {
            total += mesh.array_bytes();
        }
    };
    for entry in reg.entries.values() {
        match entry {
            Entry::Root(shape) => shape.mesh.iter().for_each(&mut count),
            Entry::Scaled(_) => {}
            Entry::Edited(edit) => {
                count(&edit.recipe.outer);
                edit.recipe.bodies.iter().for_each(&mut count);
            }
        }
    }
    for (_, shape) in reg.recent.iter().chain(&reg.recent_edited) {
        shape.mesh.iter().for_each(&mut count);
    }
    drop(reg);
    total
}

/// The start of an FNV-1a hash.
pub(in crate::rough_plan) const FNV_START: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a over the little-endian bytes of `words`, folded into `hash`.
pub(in crate::rough_plan) fn fnv_fold(hash: u64, words: impl IntoIterator<Item = u64>) -> u64 {
    words.into_iter().fold(hash, |hash, word| {
        word.to_le_bytes().iter().fold(hash, |h, &byte| {
            (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
    })
}

/// FNV-1a over the little-endian bytes of `words`.
fn fnv(words: impl IntoIterator<Item = u64>) -> u64 {
    fnv_fold(FNV_START, words)
}

/// FNV-1a over the bits of `values`.
fn content_id(values: impl IntoIterator<Item = f64>) -> u64 {
    fnv(values.into_iter().map(f64::to_bits))
}

/// The shape of the polytope `planes` (any frame), translated so its bounding box starts at
/// the origin, and the extents of that box. `mesh`, in the same frame as `planes`, is
/// translated with it, after it is scaled by `mesh_scale` when that is given (the scale and the
/// move are one build of the mesh). `source` is the frame the planes' own frame is in, which
/// the move is added to.
fn build_shape(
    planes: &[(DVec3, f64)],
    mesh: Option<Arc<RoughMesh>>,
    mesh_scale: Option<f64>,
    source: SourceFrame,
) -> Result<(HullShape, DVec3), HullError> {
    let (_, corners) = measure_solid_with_vertices(planes).ok_or(HullError::Flat)?;
    let lo = corners
        .iter()
        .fold(DVec3::splat(f64::INFINITY), |m, &v| m.min(v));
    let hi = corners
        .iter()
        .fold(DVec3::splat(f64::NEG_INFINITY), |m, &v| m.max(v));
    let planes: Vec<(DVec3, f64)> = planes.iter().map(|&(n, d)| (n, d - n.dot(lo))).collect();
    let vertices: Vec<DVec3> = corners.iter().map(|&v| v - lo).collect();
    let mesh = place_mesh(mesh, mesh_scale, lo)?;
    let shape = HullShape {
        planes,
        vertices,
        mesh,
        outline_faces: None,
        source: source.shifted(-lo),
    };
    Ok((shape, hi - lo))
}

/// The mesh `mesh` after the scale `scale` (when given) and the move by `-lo` that put its hull
/// at the origin. A mesh that is neither scaled nor moved is handed on as the very `Arc` it
/// came in, so it is not copied (a scan mesh holds many megabytes); every other case builds a
/// new mesh.
pub(super) fn place_mesh(
    mesh: Option<Arc<RoughMesh>>,
    scale: Option<f64>,
    lo: DVec3,
) -> Result<Option<Arc<RoughMesh>>, HullError> {
    let Some(m) = mesh else {
        return Ok(None);
    };
    let moved = match scale {
        // A hull that already starts at the origin needs no move, and a move would build the
        // mesh's planes and its tree again.
        None if lo == DVec3::ZERO => return Ok(Some(m)),
        None => m.translated(-lo),
        Some(factor) if lo == DVec3::ZERO => m.scaled(factor),
        Some(factor) => m.scaled_and_translated(factor, -lo),
    };
    Ok(Some(Arc::new(moved.ok_or(HullError::Mesh)?)))
}

/// The content id of `shape`, whose bounding box has `extents`: a hash of its planes, its
/// extents and, when it has one, its mesh, so two meshes with one hull are two roughs and
/// without a mesh the id is the hull's alone.
fn shape_id(shape: &HullShape, extents: DVec3) -> u64 {
    let mesh_values: Vec<f64> = shape.mesh.as_deref().map_or_else(Vec::new, |m| {
        let verts = m.vertices().iter().flat_map(DVec3::to_array);
        let tris = m.triangles().iter().flatten().map(|&i| f64::from(i));
        // Which shells are inclusions is part of the rough: an inclusion and a hollow of the
        // same shape have the same triangles and must not share an id. Without inclusions
        // nothing is added, so every other id is what it always was.
        let marks = (!m.inclusion_shells().is_empty()).then_some(INCLUSION_MARK);
        verts
            .chain(tris)
            .chain(marks)
            .chain(m.inclusion_shells().iter().map(|&i| f64::from(i)))
            .collect()
    });
    // Where the file's coordinates went is part of the rough: the same shape read from two
    // places in two files is two roughs, each with its own frame (the registry keeps the
    // first one registered under an id, so a shared id would hand the second import the
    // first one's frame, whichever happened to register first). A rough whose file
    // coordinates are its own adds nothing, so every such id is what it always was.
    let frame = (shape.source != SourceFrame::IDENTITY).then(|| {
        let SourceFrame { scale, offset } = shape.source;
        // `+ 0.0` turns a negative zero into a zero, which compares equal but hashes apart.
        [FRAME_MARK, scale, offset.x, offset.y, offset.z].map(|v| v + 0.0)
    });
    content_id(
        shape
            .planes
            .iter()
            .flat_map(|&(n, d)| [n.x, n.y, n.z, d])
            .chain(extents.to_array())
            .chain(mesh_values)
            .chain(frame.into_iter().flatten()),
    )
}

/// The base that names hull `id` with bounding box `extents`.
const fn hull_base(id: u64, extents: DVec3) -> RoughBase {
    RoughBase::Hull {
        id,
        x_mm: extents.x,
        y_mm: extents.y,
        z_mm: extents.z,
    }
}

/// Registers the polytope `planes` (any frame) and returns its base, translated so the
/// bounding box starts at the origin. `mesh`, in the same frame as `planes`, is translated
/// with it and joins the id, so two meshes with one hull are two roughs; without a mesh the
/// id is the hull's alone. `outline_faces` is `Some` when `planes` is a simplified outer
/// outline of a hull with that many faces (it needs a mesh).
fn register_planes(
    planes: &[(DVec3, f64)],
    mesh: Option<Arc<RoughMesh>>,
    outline_faces: Option<usize>,
) -> Result<RoughBase, HullError> {
    register_planes_from(planes, mesh, outline_faces, SourceFrame::IDENTITY)
}

/// [`register_planes`] for planes whose own frame is `source` away from the file's (a saved
/// rough, whose mesh is already in a moved frame).
fn register_planes_from(
    planes: &[(DVec3, f64)],
    mesh: Option<Arc<RoughMesh>>,
    outline_faces: Option<usize>,
    source: SourceFrame,
) -> Result<RoughBase, HullError> {
    let (mut shape, extents) = build_shape(planes, mesh, None, source)?;
    shape.outline_faces = outline_faces;
    let id = shape_id(&shape, extents);
    registry()
        .entries
        .entry(id)
        .or_insert_with(|| Entry::Root(Arc::new(shape)));
    Ok(hull_base(id, extents))
}

/// The convex hull of `points` (mm) as a rough base.
///
/// # Errors
///
/// Returns [`HullError`] when a coordinate is not finite, the points have no volume, or
/// the hull has more than [`MAX_HULL_PLANES`] planes.
pub fn import_hull(points: &[DVec3]) -> Result<RoughBase, HullError> {
    register_planes(&hull_planes(points)?, None, None)
}

/// What to tell the user about hull `id` when its outline was simplified.
///
/// That happens because the scan's convex hull has too many faces. `None` for an exact
/// outline or an id that is not a registered root (a scaled copy included).
///
/// It is not part of [`import_mesh`]'s note because reading a saved plan imports the same
/// mesh and must come back without one.
#[must_use]
pub fn outline_note(id: u64) -> Option<String> {
    let (faces, planes) = {
        let reg = registry();
        match reg.entries.get(&id)? {
            Entry::Root(shape) => (shape.outline_faces?, shape.planes.len()),
            Entry::Edited(edit) => (
                edit.recipe.parts.outline_faces?,
                edit.recipe.parts.planes.len(),
            ),
            Entry::Scaled(_) => return None,
        }
    };
    Some(format!(
        "The scan's outline had {faces} faces; a simplified outline of {planes} planes is used \
         for the grid, and the scan itself decides where the material is."
    ))
}

/// The shape of the root hull `id` (imported, loaded or edited, built again from its recipe
/// when an edited one is not alive); `None` for any other id.
fn root_shape(id: u64) -> Option<Arc<HullShape>> {
    {
        let reg = registry();
        match reg.entries.get(&id)? {
            Entry::Root(shape) => return Some(Arc::clone(shape)),
            Entry::Scaled(_) => return None,
            Entry::Edited(_) => {}
        }
    }
    lookup(id)
}

/// The recipe of edited hull `id`; `None` for any other id. Nothing is built.
fn edited_recipe(id: u64) -> Option<Arc<Recipe>> {
    let reg = registry();
    if let Entry::Edited(edit) = reg.entries.get(&id)? {
        Some(Arc::clone(&edit.recipe))
    } else {
        None
    }
}

/// `root` with every length multiplied by `factor`, and the extents of the result; the
/// copy a [`Scaled`] recipe stands for.
fn scaled_shape(root: &HullShape, factor: f64) -> Result<(HullShape, DVec3), HullError> {
    let planes: Vec<(DVec3, f64)> = root.planes.iter().map(|&(n, d)| (n, d * factor)).collect();
    let (mut shape, extents) = build_shape(
        &planes,
        root.mesh.clone(),
        Some(factor),
        root.source.scaled(factor),
    )?;
    shape.outline_faces = root.outline_faces;
    Ok((shape, extents))
}

/// How the coordinates of the file hull `id` came from map into its frame.
///
/// `None` when `id` is not registered. A rough read back from a saved plan has the frame the
/// plan stored, or the identity when it stored none.
#[must_use]
pub fn source_frame(id: u64) -> Option<SourceFrame> {
    if let Some(recipe) = edited_recipe(id) {
        return Some(recipe.parts.source);
    }
    lookup(id).map(|shape| shape.source)
}

/// What a copy that no one holds is built again from.
enum Missing {
    /// The root hull's id and the factor of a scaled copy.
    Scaled(u64, f64),
    /// The recipe of an edited mesh.
    Edited(Arc<Recipe>),
}

/// The shape of hull `id`, built again from its recipe when it is a scaled copy or an edited
/// mesh that no one holds. `None` when `id` is not registered (or its root cannot be scaled
/// any more).
fn lookup(id: u64) -> Option<Arc<HullShape>> {
    let missing = {
        let mut reg = registry();
        let held = match reg.entries.get(&id)? {
            Entry::Root(shape) => return Some(Arc::clone(shape)),
            Entry::Scaled(copy) => copy
                .built
                .upgrade()
                .ok_or(Missing::Scaled(copy.root, copy.factor)),
            Entry::Edited(edit) => edit
                .built
                .upgrade()
                .ok_or_else(|| Missing::Edited(Arc::clone(&edit.recipe))),
        };
        match held {
            Ok(shape) => {
                reg.keep(id, &shape);
                drop(reg);
                return Some(shape);
            }
            Err(missing) => missing,
        }
    };
    // The build takes a while for a big mesh: not under the lock.
    let shape = match missing {
        Missing::Scaled(root, factor) => {
            let root = root_shape(root)?;
            scaled_shape(&root, factor).ok()?.0
        }
        Missing::Edited(recipe) => recipe.build()?,
    };
    let mut reg = registry();
    let shape = reg.adopt(id, Arc::new(shape));
    reg.keep(id, &shape);
    drop(reg);
    Some(shape)
}

/// The non-convex mesh of hull `id`: `None` for a convex rough or an id that is not
/// registered.
#[must_use]
pub fn mesh(id: u64) -> Option<Arc<RoughMesh>> {
    lookup(id).and_then(|shape| shape.mesh.clone())
}

/// The mesh of hull `id` when the hull's planes are a simplified outer outline of it (a smooth
/// scan, see [`import_mesh`]). The corners of such an outline lie outside the rough, so only the
/// mesh's own vertices say where its surface is. `None` for an exact outline, with or without a
/// mesh, and for an id that is not registered.
pub(super) fn scan_surface(id: u64) -> Option<Arc<RoughMesh>> {
    lookup(id)
        .filter(|shape| shape.outline_faces.is_some())
        .and_then(|shape| shape.mesh.clone())
}

/// Whether hull `id` is registered, as a root, an edited mesh or a scaled copy.
///
/// Only the registry's table is read: an evicted scaled copy or edited mesh is NOT built again
/// and nothing is cloned, which is what a validity check wants. Every scaled copy names a root
/// or an edited mesh that is registered for good, so a registered id always resolves (see
/// [`lookup`]).
pub(super) fn is_registered(id: u64) -> bool {
    registry().entries.contains_key(&id)
}

/// Whether the registry holds a built copy of scaled hull `id` right now.
#[cfg(test)]
pub(super) fn is_built(id: u64) -> bool {
    registry().recent.iter().any(|(kept, _)| *kept == id)
}

/// The halfspaces of hull `id`, `None` when it is not registered.
pub(super) fn halfspaces(id: u64) -> Option<Vec<(DVec3, f64)>> {
    if let Some(recipe) = edited_recipe(id) {
        return Some(recipe.parts.planes.clone());
    }
    lookup(id).map(|shape| shape.planes.clone())
}

/// The corners of hull `id`, `None` when it is not registered.
pub(super) fn vertices(id: u64) -> Option<Vec<DVec3>> {
    if let Some(recipe) = edited_recipe(id) {
        return Some(recipe.parts.vertices.clone());
    }
    lookup(id).map(|shape| shape.vertices.clone())
}

/// The root hull that `id` is, or is a scaled copy of, and the factor that takes the root
/// to hull `id` scaled once more by `factor`. `None` when `id` is not registered.
fn lineage(id: u64, factor: f64) -> Option<(u64, f64)> {
    let reg = registry();
    match reg.entries.get(&id)? {
        Entry::Root(_) | Entry::Edited(_) => Some((id, factor)),
        Entry::Scaled(copy) => Some((copy.root, copy.factor * factor)),
    }
}

/// The extents of the scaled copy `id`, `None` when it is not registered as one.
fn scaled_extents(id: u64) -> Option<DVec3> {
    let reg = registry();
    if let Entry::Scaled(copy) = reg.entries.get(&id)? {
        Some(copy.extents)
    } else {
        None
    }
}

/// Hull `id` with every length multiplied by `factor`; `None` when `id` is not registered,
/// `factor` is not a usable scale, or the copy cannot be built (a mesh that would enclose no
/// volume).
///
/// The copy is registered as a recipe (the root and the total factor, see the module
/// documentation), so repeated scalings of a large mesh do not keep a mesh each. Its id follows
/// from the recipe alone: scaling by the same factor again names the same copy.
pub(super) fn scaled(id: u64, factor: f64) -> Option<RoughBase> {
    if !(factor.is_finite() && factor > 0.0) {
        return None;
    }
    let (root, total) = lineage(id, factor)?;
    if !(total.is_finite() && total > 0.0) {
        return None;
    }
    let copy_id = fnv([SCALED_ID_TAG, root, total.to_bits()]);
    if let Some(extents) = scaled_extents(copy_id) {
        return Some(hull_base(copy_id, extents));
    }
    let root_shape = root_shape(root)?;
    let (shape, extents) = scaled_shape(&root_shape, total).ok()?;
    let shape = Arc::new(shape);
    let mut reg = registry();
    reg.entries.entry(copy_id).or_insert_with(|| {
        Entry::Scaled(Scaled {
            root,
            factor: total,
            extents,
            built: Arc::downgrade(&shape),
        })
    });
    reg.keep(copy_id, &shape);
    drop(reg);
    Some(hull_base(copy_id, extents))
}
